//! Android JNI implementation of `PlatformBridge` calling `app.anyset.android.AnysetTimerBridge`.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, c_void};
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex, OnceLock};

use crate::jni_abi::{
    JNI_EDETACHED, JNI_FALSE, JNI_OK, JNI_TRUE, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM,
    JavaVMAttachArgs, jclass, jint, jlong, jmethodID, jobject, jsize, jstring, jvalue,
};
use crate::{PlatformBridge, PlatformTimerAction, RestAlertMode, TimerKind, TimerNotificationSpec};

const ACTION_CODE_ADD_15S: jint = 1;
const ACTION_CODE_SKIP: jint = 2;

struct AndroidBridgeHandle {
    vm: *mut JavaVM,
    app_context: jobject,
    bridge_class: jclass,
    request_notification_permission: jmethodID,
    start_timer: jmethodID,
    update_timer: jmethodID,
    cancel_timer: jmethodID,
    play_timer_alert: jmethodID,
    set_keep_screen_on: jmethodID,
    mark_native_ready: jmethodID,
}

// SAFETY: `JavaVM*`, JNI global refs (`app_context`, `bridge_class`), and `jmethodID`s are
// valid process-wide across threads when accessed through a thread-attached `JNIEnv*`.
unsafe impl Send for AndroidBridgeHandle {}
unsafe impl Sync for AndroidBridgeHandle {}

static BRIDGE: OnceLock<AndroidBridgeHandle> = OnceLock::new();
static PENDING_ACTIONS: Mutex<Vec<PlatformTimerAction>> = Mutex::new(Vec::new());
static WAKER: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

struct ThreadDetachGuard {
    vm: *mut JavaVM,
}

impl Drop for ThreadDetachGuard {
    fn drop(&mut self) {
        if !self.vm.is_null() {
            unsafe {
                if let Some(detach) = (**self.vm).DetachCurrentThread {
                    let _ = detach(self.vm);
                }
            }
        }
    }
}

thread_local! {
    static ATTACHED_GUARD: RefCell<Option<ThreadDetachGuard>> = const { RefCell::new(None) };
}

struct LocalRef {
    env: *mut JNIEnv,
    obj: jobject,
}

impl LocalRef {
    unsafe fn adopt(env: *mut JNIEnv, obj: jobject) -> Self {
        Self { env, obj }
    }

    fn obj(&self) -> jobject {
        self.obj
    }
}

impl Drop for LocalRef {
    fn drop(&mut self) {
        if !self.env.is_null() && !self.obj.is_null() {
            unsafe {
                if let Some(del) = (**self.env).DeleteLocalRef {
                    del(self.env, self.obj);
                }
            }
        }
    }
}

/// Owned global JNI ref that releases itself automatically unless `into_raw()` is called.
struct GlobalRefGuard {
    env: *mut JNIEnv,
    obj: jobject,
}

impl GlobalRefGuard {
    unsafe fn adopt(env: *mut JNIEnv, obj: jobject) -> Self {
        Self { env, obj }
    }

    fn obj(&self) -> jobject {
        self.obj
    }

    fn into_raw(mut self) -> jobject {
        let raw = self.obj;
        self.obj = ptr::null_mut();
        raw
    }
}

impl Drop for GlobalRefGuard {
    fn drop(&mut self) {
        if !self.env.is_null() && !self.obj.is_null() {
            unsafe {
                if let Some(del) = (**self.env).DeleteGlobalRef {
                    del(self.env, self.obj);
                }
            }
        }
    }
}

unsafe fn clear_exception(env: *mut JNIEnv) -> bool {
    unsafe {
        if let Some(check) = (**env).ExceptionCheck
            && check(env) != JNI_FALSE
        {
            if let Some(clear) = (**env).ExceptionClear {
                clear(env);
            }
            return true;
        }
        false
    }
}

/// Obtains a `JNIEnv*` for the current thread. If this native thread was not already attached
/// to ART, attaches it as a daemon and installs a thread-local `Drop` guard that calls
/// `DetachCurrentThread` on thread exit so ART never aborts on un-detached thread exit.
unsafe fn with_env<R>(vm: *mut JavaVM, f: impl FnOnce(*mut JNIEnv) -> R) -> Option<R> {
    if vm.is_null() {
        return None;
    }
    unsafe {
        let get_env = (**vm).GetEnv?;
        let mut raw_env: *mut c_void = ptr::null_mut();
        let status = get_env(vm, &mut raw_env, JNI_VERSION_1_6);
        if status == JNI_OK && !raw_env.is_null() {
            return Some(f(raw_env.cast::<JNIEnv>()));
        }
        if status == JNI_EDETACHED {
            let attach = (**vm).AttachCurrentThreadAsDaemon?;
            let mut args = JavaVMAttachArgs {
                version: JNI_VERSION_1_6,
                name: c"anyset-timer-jni".as_ptr().cast_mut(),
                group: ptr::null_mut(),
            };
            if attach(vm, &mut raw_env, (&mut args as *mut JavaVMAttachArgs).cast()) == JNI_OK
                && !raw_env.is_null()
            {
                let _ = ATTACHED_GUARD.try_with(|slot| {
                    let mut guard = slot.borrow_mut();
                    if guard.is_none() {
                        *guard = Some(ThreadDetachGuard { vm });
                    }
                });
                return Some(f(raw_env.cast::<JNIEnv>()));
            }
        }
        None
    }
}

unsafe fn new_jstring(env: *mut JNIEnv, text: &str) -> Option<LocalRef> {
    unsafe {
        let make = (**env).NewString?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let obj: jstring = make(env, utf16.as_ptr(), utf16.len() as jsize);
        let guard = LocalRef::adopt(env, obj);
        if clear_exception(env) || guard.obj().is_null() {
            return None;
        }
        Some(guard)
    }
}

unsafe fn static_method_id(
    env: *mut JNIEnv,
    cls: jclass,
    name: &CStr,
    sig: &CStr,
) -> Option<jmethodID> {
    unsafe {
        let get = (**env).GetStaticMethodID?;
        let id = get(env, cls, name.as_ptr(), sig.as_ptr());
        if clear_exception(env) || id.is_null() {
            return None;
        }
        Some(id)
    }
}

unsafe fn load_app_class(
    env: *mut JNIEnv,
    app_context: jobject,
    fqcn_dot: &str,
) -> Option<GlobalRefGuard> {
    unsafe {
        let get_obj_class = (**env).GetObjectClass?;
        let get_method = (**env).GetMethodID?;
        let call_obj = (**env).CallObjectMethodA?;
        let new_global = (**env).NewGlobalRef?;

        let ctx_cls = LocalRef::adopt(env, get_obj_class(env, app_context));
        if clear_exception(env) || ctx_cls.obj().is_null() {
            return None;
        }
        let get_cl = get_method(
            env,
            ctx_cls.obj(),
            c"getClassLoader".as_ptr(),
            c"()Ljava/lang/ClassLoader;".as_ptr(),
        );
        if clear_exception(env) || get_cl.is_null() {
            return None;
        }
        let cl = LocalRef::adopt(env, call_obj(env, app_context, get_cl, ptr::null()));
        if clear_exception(env) || cl.obj().is_null() {
            return None;
        }
        let cl_cls = LocalRef::adopt(env, get_obj_class(env, cl.obj()));
        if clear_exception(env) || cl_cls.obj().is_null() {
            return None;
        }
        let load_class = get_method(
            env,
            cl_cls.obj(),
            c"loadClass".as_ptr(),
            c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr(),
        );
        if clear_exception(env) || load_class.is_null() {
            return None;
        }
        let name = new_jstring(env, fqcn_dot)?;
        let arg = jvalue { l: name.obj() };
        let cls_local = LocalRef::adopt(env, call_obj(env, cl.obj(), load_class, &arg));
        if clear_exception(env) || cls_local.obj().is_null() {
            return None;
        }
        let global = new_global(env, cls_local.obj());
        if clear_exception(env) || global.is_null() {
            return None;
        }
        Some(GlobalRefGuard::adopt(env, global))
    }
}

unsafe extern "system" fn native_on_timer_action(
    _env: *mut JNIEnv,
    _cls: jclass,
    action_code: jint,
    timer_id: jlong,
) {
    let _ = std::panic::catch_unwind(|| {
        let tid = timer_id.max(0) as u64;
        let action = match action_code {
            ACTION_CODE_ADD_15S => PlatformTimerAction::AdjustRestSec {
                timer_id: tid,
                delta_sec: 15,
            },
            ACTION_CODE_SKIP => PlatformTimerAction::SkipRest { timer_id: tid },
            _ => return,
        };
        if let Ok(mut queue) = PENDING_ACTIONS.lock() {
            queue.push(action);
        }
        // Clone the Arc and drop the mutex BEFORE invoking the waker so a panic
        // inside the waker callback can never poison `WAKER`.
        let waker = WAKER.lock().ok().and_then(|guard| guard.clone());
        if let Some(w) = waker {
            w();
        }
    });
}

pub fn init(java_vm: Option<NonNull<c_void>>, app_context: Option<NonNull<c_void>>) {
    if BRIDGE.get().is_some() {
        return;
    }
    let (Some(vm_nn), Some(ctx_nn)) = (java_vm, app_context) else {
        return;
    };
    let vm = vm_nn.as_ptr().cast::<JavaVM>();
    let app_ctx = ctx_nn.as_ptr().cast::<crate::jni_abi::_jobject>();

    unsafe {
        let handle = with_env(vm, |env| {
            let bridge_cls_guard =
                load_app_class(env, app_ctx, "app.anyset.android.AnysetTimerBridge")?;
            let bridge_class = bridge_cls_guard.obj();

            let request_notification_permission = static_method_id(
                env,
                bridge_class,
                c"requestNotificationPermission",
                c"()V",
            )?;
            let start_timer = static_method_id(
                env,
                bridge_class,
                c"startTimer",
                c"(Landroid/content/Context;JIJLjava/lang/String;Ljava/lang/String;I)V",
            )?;
            let update_timer = static_method_id(
                env,
                bridge_class,
                c"updateTimer",
                c"(Landroid/content/Context;JIJLjava/lang/String;Ljava/lang/String;I)V",
            )?;
            let cancel_timer = static_method_id(
                env,
                bridge_class,
                c"cancelTimer",
                c"(Landroid/content/Context;)V",
            )?;
            let play_timer_alert = static_method_id(
                env,
                bridge_class,
                c"playTimerAlert",
                c"(Landroid/content/Context;JII)V",
            )?;
            let set_keep_screen_on = static_method_id(
                env,
                bridge_class,
                c"setKeepScreenOn",
                c"(Z)V",
            )?;
            let mark_native_ready = static_method_id(
                env,
                bridge_class,
                c"markNativeReady",
                c"()V",
            )?;

            // Fail init cleanly if `RegisterNatives` fails so Kotlin does not believe
            // native callbacks are ready when `nativeOnTimerAction` is unbound.
            let register = (**env).RegisterNatives?;
            let method = JNINativeMethod {
                name: c"nativeOnTimerAction".as_ptr().cast_mut(),
                signature: c"(IJ)V".as_ptr().cast_mut(),
                fnPtr: native_on_timer_action as *const () as *mut c_void,
            };
            let reg_status = register(env, bridge_class, &method, 1);
            if clear_exception(env) || reg_status != JNI_OK {
                return None;
            }

            Some(AndroidBridgeHandle {
                vm,
                app_context: app_ctx,
                bridge_class: bridge_cls_guard.into_raw(),
                request_notification_permission,
                start_timer,
                update_timer,
                cancel_timer,
                play_timer_alert,
                set_keep_screen_on,
                mark_native_ready,
            })
        })
        .flatten();

        if let Some(h) = handle {
            let ready_vm = h.vm;
            let ready_cls = h.bridge_class;
            let ready_method = h.mark_native_ready;
            if BRIDGE.set(h).is_ok() {
                let _ = with_env(ready_vm, |env| {
                    if let Some(call) = (**env).CallStaticVoidMethodA {
                        call(env, ready_cls, ready_method, ptr::null());
                        let _ = clear_exception(env);
                    }
                });
            } else {
                let _ = with_env(ready_vm, |env| {
                    if let Some(del) = (**env).DeleteGlobalRef {
                        del(env, ready_cls);
                    }
                });
            }
        }
    }
}

pub struct AndroidPlatformBridge;

impl AndroidPlatformBridge {
    fn invoke_timer_method(&self, is_update: bool, spec: &TimerNotificationSpec) {
        let Some(h) = BRIDGE.get() else {
            return;
        };
        unsafe {
            let _ = with_env(h.vm, |env| {
                let Some(call) = (**env).CallStaticVoidMethodA else {
                    return;
                };
                let Some(title) = new_jstring(env, &spec.title) else {
                    return;
                };
                let Some(subtitle) = new_jstring(env, &spec.subtitle) else {
                    return;
                };
                let args = [
                    jvalue { l: h.app_context },
                    jvalue { j: spec.timer_id as i64 },
                    jvalue { i: spec.kind as jint },
                    jvalue { j: spec.remaining_ms as i64 },
                    jvalue { l: title.obj() },
                    jvalue { l: subtitle.obj() },
                    jvalue { i: spec.alert_mode as jint },
                ];
                let method = if is_update { h.update_timer } else { h.start_timer };
                call(env, h.bridge_class, method, args.as_ptr());
                let _ = clear_exception(env);
            });
        }
    }
}

impl PlatformBridge for AndroidPlatformBridge {
    fn request_notification_permission(&self) {
        let Some(h) = BRIDGE.get() else {
            return;
        };
        unsafe {
            let _ = with_env(h.vm, |env| {
                let Some(call) = (**env).CallStaticVoidMethodA else {
                    return;
                };
                call(env, h.bridge_class, h.request_notification_permission, ptr::null());
                let _ = clear_exception(env);
            });
        }
    }

    fn start_timer(&self, spec: &TimerNotificationSpec) {
        self.invoke_timer_method(false, spec);
    }

    fn update_timer(&self, spec: &TimerNotificationSpec) {
        self.invoke_timer_method(true, spec);
    }

    fn cancel_timer(&self) {
        let Some(h) = BRIDGE.get() else {
            return;
        };
        unsafe {
            let _ = with_env(h.vm, |env| {
                let Some(call) = (**env).CallStaticVoidMethodA else {
                    return;
                };
                let args = [jvalue { l: h.app_context }];
                call(env, h.bridge_class, h.cancel_timer, args.as_ptr());
                let _ = clear_exception(env);
            });
        }
    }

    fn play_timer_alert(&self, timer_id: u64, kind: TimerKind, mode: RestAlertMode) {
        let Some(h) = BRIDGE.get() else {
            return;
        };
        unsafe {
            let _ = with_env(h.vm, |env| {
                let Some(call) = (**env).CallStaticVoidMethodA else {
                    return;
                };
                let args = [
                    jvalue { l: h.app_context },
                    jvalue { j: timer_id as i64 },
                    jvalue { i: kind as jint },
                    jvalue { i: mode as jint },
                ];
                call(env, h.bridge_class, h.play_timer_alert, args.as_ptr());
                let _ = clear_exception(env);
            });
        }
    }

    fn set_keep_screen_on(&self, enabled: bool) {
        let Some(h) = BRIDGE.get() else {
            return;
        };
        unsafe {
            let _ = with_env(h.vm, |env| {
                let Some(call) = (**env).CallStaticVoidMethodA else {
                    return;
                };
                let args = [jvalue {
                    z: if enabled { JNI_TRUE } else { JNI_FALSE },
                }];
                call(env, h.bridge_class, h.set_keep_screen_on, args.as_ptr());
                let _ = clear_exception(env);
            });
        }
    }

    fn drain_actions(&self) -> Vec<PlatformTimerAction> {
        match PENDING_ACTIONS.lock() {
            Ok(mut q) => std::mem::take(&mut *q),
            Err(_) => Vec::new(),
        }
    }

    fn register_waker(&self, waker: Box<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = WAKER.lock() {
            *guard = Some(Arc::from(waker));
        }
    }
}
