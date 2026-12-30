//! Minimal JNI 1.6 C ABI definitions for Android timer/audio/wake-lock bridge.
//! Compiled on Android and in host unit tests so all vtable slot offsets are verified offline.

#![allow(unsafe_code, non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_void};

pub type jboolean = u8;
pub type jbyte = i8;
pub type jchar = u16;
pub type jshort = i16;
pub type jint = i32;
pub type jlong = i64;
pub type jfloat = f32;
pub type jdouble = f64;
pub type jsize = jint;

pub const JNI_FALSE: jboolean = 0;
pub const JNI_TRUE: jboolean = 1;

pub const JNI_OK: jint = 0;
pub const JNI_EDETACHED: jint = -2;
pub const JNI_VERSION_1_6: jint = 0x0001_0006;

#[repr(C)]
pub struct _jobject {
    _private: [u8; 0],
}

#[repr(C)]
pub struct _jmethodID {
    _private: [u8; 0],
}

pub type jobject = *mut _jobject;
pub type jclass = jobject;
pub type jstring = jobject;
pub type jmethodID = *mut _jmethodID;

#[repr(C)]
#[derive(Copy, Clone)]
pub union jvalue {
    pub z: jboolean,
    pub b: jbyte,
    pub c: jchar,
    pub s: jshort,
    pub i: jint,
    pub j: jlong,
    pub f: jfloat,
    pub d: jdouble,
    pub l: jobject,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct JNINativeMethod {
    pub name: *mut c_char,
    pub signature: *mut c_char,
    pub fnPtr: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct JavaVMAttachArgs {
    pub version: jint,
    pub name: *mut c_char,
    pub group: jobject,
}

pub type JavaVM = *const JNIInvokeInterface_;
pub type JNIEnv = *const JNINativeInterface_;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct JNIInvokeInterface_ {
    pub reserved0: *mut c_void,
    pub reserved1: *mut c_void,
    pub reserved2: *mut c_void,
    pub DestroyJavaVM: Option<unsafe extern "system" fn(vm: *mut JavaVM) -> jint>,
    pub AttachCurrentThread: Option<
        unsafe extern "system" fn(
            vm: *mut JavaVM,
            penv: *mut *mut c_void,
            args: *mut c_void,
        ) -> jint,
    >,
    pub DetachCurrentThread: Option<unsafe extern "system" fn(vm: *mut JavaVM) -> jint>,
    pub GetEnv: Option<
        unsafe extern "system" fn(vm: *mut JavaVM, penv: *mut *mut c_void, version: jint) -> jint,
    >,
    pub AttachCurrentThreadAsDaemon: Option<
        unsafe extern "system" fn(
            vm: *mut JavaVM,
            penv: *mut *mut c_void,
            args: *mut c_void,
        ) -> jint,
    >,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct JNINativeInterface_ {
    pub _pad_000_005: [*const c_void; 6],
    // Slot 6
    pub FindClass: Option<unsafe extern "system" fn(env: *mut JNIEnv, name: *const c_char) -> jclass>,
    pub _pad_007_016: [*const c_void; 10],
    // Slot 17
    pub ExceptionClear: Option<unsafe extern "system" fn(env: *mut JNIEnv)>,
    pub _pad_018_020: [*const c_void; 3],
    // Slots 21..=23
    pub NewGlobalRef: Option<unsafe extern "system" fn(env: *mut JNIEnv, lobj: jobject) -> jobject>,
    pub DeleteGlobalRef: Option<unsafe extern "system" fn(env: *mut JNIEnv, gref: jobject)>,
    pub DeleteLocalRef: Option<unsafe extern "system" fn(env: *mut JNIEnv, obj: jobject)>,
    pub _pad_024_030: [*const c_void; 7],
    // Slot 31
    pub GetObjectClass: Option<unsafe extern "system" fn(env: *mut JNIEnv, obj: jobject) -> jclass>,
    pub _pad_032: *const c_void,
    // Slot 33
    pub GetMethodID: Option<
        unsafe extern "system" fn(
            env: *mut JNIEnv,
            clazz: jclass,
            name: *const c_char,
            sig: *const c_char,
        ) -> jmethodID,
    >,
    pub _pad_034_035: [*const c_void; 2],
    // Slot 36
    pub CallObjectMethodA: Option<
        unsafe extern "system" fn(
            env: *mut JNIEnv,
            obj: jobject,
            methodID: jmethodID,
            args: *const jvalue,
        ) -> jobject,
    >,
    pub _pad_037_112: [*const c_void; 76],
    // Slot 113
    pub GetStaticMethodID: Option<
        unsafe extern "system" fn(
            env: *mut JNIEnv,
            clazz: jclass,
            name: *const c_char,
            sig: *const c_char,
        ) -> jmethodID,
    >,
    pub _pad_114_142: [*const c_void; 29],
    // Slot 143
    pub CallStaticVoidMethodA: Option<
        unsafe extern "system" fn(
            env: *mut JNIEnv,
            cls: jclass,
            methodID: jmethodID,
            args: *const jvalue,
        ),
    >,
    pub _pad_144_162: [*const c_void; 19],
    // Slot 163
    pub NewString:
        Option<unsafe extern "system" fn(env: *mut JNIEnv, unicode: *const jchar, len: jsize) -> jstring>,
    pub _pad_164_214: [*const c_void; 51],
    // Slot 215
    pub RegisterNatives: Option<
        unsafe extern "system" fn(
            env: *mut JNIEnv,
            clazz: jclass,
            methods: *const JNINativeMethod,
            nMethods: jint,
        ) -> jint,
    >,
    pub _pad_216_227: [*const c_void; 12],
    // Slot 228
    pub ExceptionCheck: Option<unsafe extern "system" fn(env: *mut JNIEnv) -> jboolean>,
    pub _pad_229_232: [*const c_void; 4],
}

const _: () = assert!(
    std::mem::size_of::<JNIInvokeInterface_>() == 8 * std::mem::size_of::<*const c_void>()
);
const _: () = assert!(
    std::mem::size_of::<JNINativeInterface_>() == 233 * std::mem::size_of::<*const c_void>()
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn jni_vtable_offsets_match_jni_1_6_spec() {
        let p = size_of::<*const c_void>();
        assert_eq!(offset_of!(JNIInvokeInterface_, AttachCurrentThread), 4 * p);
        assert_eq!(offset_of!(JNIInvokeInterface_, DetachCurrentThread), 5 * p);
        assert_eq!(offset_of!(JNIInvokeInterface_, GetEnv), 6 * p);
        assert_eq!(
            offset_of!(JNIInvokeInterface_, AttachCurrentThreadAsDaemon),
            7 * p
        );

        let checks: &[(&str, usize, usize)] = &[
            ("FindClass", offset_of!(JNINativeInterface_, FindClass), 6),
            (
                "ExceptionClear",
                offset_of!(JNINativeInterface_, ExceptionClear),
                17,
            ),
            (
                "NewGlobalRef",
                offset_of!(JNINativeInterface_, NewGlobalRef),
                21,
            ),
            (
                "DeleteGlobalRef",
                offset_of!(JNINativeInterface_, DeleteGlobalRef),
                22,
            ),
            (
                "DeleteLocalRef",
                offset_of!(JNINativeInterface_, DeleteLocalRef),
                23,
            ),
            (
                "GetObjectClass",
                offset_of!(JNINativeInterface_, GetObjectClass),
                31,
            ),
            (
                "GetMethodID",
                offset_of!(JNINativeInterface_, GetMethodID),
                33,
            ),
            (
                "CallObjectMethodA",
                offset_of!(JNINativeInterface_, CallObjectMethodA),
                36,
            ),
            (
                "GetStaticMethodID",
                offset_of!(JNINativeInterface_, GetStaticMethodID),
                113,
            ),
            (
                "CallStaticVoidMethodA",
                offset_of!(JNINativeInterface_, CallStaticVoidMethodA),
                143,
            ),
            ("NewString", offset_of!(JNINativeInterface_, NewString), 163),
            (
                "RegisterNatives",
                offset_of!(JNINativeInterface_, RegisterNatives),
                215,
            ),
            (
                "ExceptionCheck",
                offset_of!(JNINativeInterface_, ExceptionCheck),
                228,
            ),
        ];
        for &(name, actual, slot) in checks {
            assert_eq!(actual, slot * p, "slot mismatch for {name}");
        }
    }
}
