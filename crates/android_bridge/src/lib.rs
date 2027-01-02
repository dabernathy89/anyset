//! Cross-platform platform bridge isolating Android JNI/NDK timer, audio/haptic alert,
//! and screen wake-lock calls so `anyset-app` stays `#![forbid(unsafe_code)]` and desktop /
//! headless tests compile with zero-cost stubs or recording mocks.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "android")]
mod android_jni;
#[cfg(any(target_os = "android", test))]
mod jni_abi;

static PROCESS_TIMER_ID: AtomicU64 = AtomicU64::new(1);

/// Allocates a strictly positive, process-wide unique timer ID so Activity / `State`
/// recreations inside the same Android process never collide with `TimerAlertPlayer`'s
/// `lastPlayedTimerId` deduplication state.
pub fn next_process_timer_id() -> u64 {
    let id = PROCESS_TIMER_ID.fetch_add(1, Ordering::Relaxed);
    if id == 0 {
        PROCESS_TIMER_ID.fetch_add(1, Ordering::Relaxed).max(1)
    } else {
        id
    }
}

/// Distinct workout timer categories driving notification styling and completion alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum TimerKind {
    /// Inter-set / inter-interval rest (Signal Teal; double-tone chime + two firm pulses).
    LongRest = 0,
    /// Intra-set myo-rep / cluster pause (Solar Yellow; crisp single pip + quick tap pulse).
    ShortPause = 1,
}

/// User preference for rest/pause completion alerts (persisted in SQLite `sync_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum RestAlertMode {
    #[default]
    SoundAndVibe = 0,
    VibeOnly = 1,
    Silent = 2,
}

impl RestAlertMode {
    pub const ALL: [Self; 3] = [Self::SoundAndVibe, Self::VibeOnly, Self::Silent];

    pub fn label(self) -> &'static str {
        match self {
            Self::SoundAndVibe => "Sound + Vibe",
            Self::VibeOnly => "Vibe Only",
            Self::Silent => "Silent",
        }
    }

    pub fn as_setting_str(self) -> &'static str {
        match self {
            Self::SoundAndVibe => "sound_vibe",
            Self::VibeOnly => "vibe_only",
            Self::Silent => "silent",
        }
    }

    pub fn from_setting_str(raw: &str) -> Self {
        match raw.trim() {
            "vibe_only" => Self::VibeOnly,
            "silent" => Self::Silent,
            _ => Self::SoundAndVibe,
        }
    }
}

/// Payload describing an active foreground countdown notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerNotificationSpec {
    pub timer_id: u64,
    pub kind: TimerKind,
    pub remaining_ms: u64,
    pub title: String,
    pub subtitle: String,
    pub alert_mode: RestAlertMode,
}

/// Actions dispatched back to Rust from Android notification quick-action buttons,
/// scoped to the `timer_id` that produced the notification so stale taps are dropped cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformTimerAction {
    AdjustRestSec { timer_id: u64, delta_sec: i32 },
    SkipRest { timer_id: u64 },
}

/// Returns the local timezone offset from UTC in seconds at `unix_sec`.
#[cfg(unix)]
pub fn system_local_utc_offset_sec(unix_sec: i64) -> i32 {
    let t = unix_sec as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let res = unsafe { libc::localtime_r(&t, &mut tm) };
    if res.is_null() {
        0
    } else {
        tm.tm_gmtoff as i32
    }
}

/// Returns the local timezone offset from UTC in seconds at `unix_sec`.
#[cfg(target_arch = "wasm32")]
pub fn system_local_utc_offset_sec(unix_sec: i64) -> i32 {
    let ms = (unix_sec as f64) * 1000.0;
    let date = js_sys::Date::new(&js_sys::wasm_bindgen::JsValue::from_f64(ms));
    let offset_min = date.get_timezone_offset();
    if offset_min.is_finite() {
        -(offset_min as i32) * 60
    } else {
        0
    }
}

/// Returns the local timezone offset from UTC in seconds at `unix_sec`.
#[cfg(not(any(unix, target_arch = "wasm32")))]
pub fn system_local_utc_offset_sec(_unix_sec: i64) -> i32 {
    0
}

/// Platform abstraction for background timer foreground service, completion alerts,
/// notification permission priming, and keep-screen-on window flags.
pub trait PlatformBridge: Send + Sync {
    /// Optionally requests runtime `POST_NOTIFICATIONS` permission on Android 13+ (one-time).
    fn request_notification_permission(&self) {}

    /// Starts (or replaces) the foreground timer service and ongoing notification.
    fn start_timer(&self, spec: &TimerNotificationSpec);

    /// Updates an active foreground timer notification (e.g., `-15s`/`+15s` or alert mode change).
    fn update_timer(&self, spec: &TimerNotificationSpec);

    /// Cancels the foreground timer service and removes the ongoing notification.
    fn cancel_timer(&self);

    /// Fires the completion audio chime and/or vibration pattern (deduplicated by `timer_id`).
    fn play_timer_alert(&self, timer_id: u64, kind: TimerKind, mode: RestAlertMode);

    /// Sets or clears Android `WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON`.
    fn set_keep_screen_on(&self, enabled: bool);

    /// Drains any pending quick actions tapped in the notification shade (`+15s`, `Skip`).
    fn drain_actions(&self) -> Vec<PlatformTimerAction>;

    /// Registers a wakeup callback invoked when an asynchronous platform action arrives.
    fn register_waker(&self, waker: Box<dyn Fn() + Send + Sync>);

    /// Returns the local timezone offset from UTC in seconds at `unix_sec`.
    /// Overridable in tests for deterministic finish-clock assertions.
    fn local_utc_offset_sec(&self, unix_sec: i64) -> i32 {
        system_local_utc_offset_sec(unix_sec)
    }
}

/// Initializes the Android JNI timer bridge with Rune's process-wide `JavaVM*` and
/// `Application` `Context`. Safe no-op on non-Android targets.
pub fn init_android_runtime(
    java_vm: Option<NonNull<c_void>>,
    app_context: Option<NonNull<c_void>>,
) {
    #[cfg(target_os = "android")]
    {
        android_jni::init(java_vm, app_context);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (java_vm, app_context);
    }
}

/// Returns the default platform bridge (`AndroidPlatformBridge` on Android, `NoopPlatformBridge`
/// on desktop/headless Linux/macOS/Windows).
pub fn default_platform_bridge() -> Box<dyn PlatformBridge> {
    #[cfg(target_os = "android")]
    {
        Box::new(android_jni::AndroidPlatformBridge)
    }
    #[cfg(not(target_os = "android"))]
    {
        Box::new(NoopPlatformBridge)
    }
}

/// Clean no-op implementation used on desktop targets.
#[derive(Debug, Default)]
pub struct NoopPlatformBridge;

impl PlatformBridge for NoopPlatformBridge {
    fn start_timer(&self, _spec: &TimerNotificationSpec) {}
    fn update_timer(&self, _spec: &TimerNotificationSpec) {}
    fn cancel_timer(&self) {}
    fn play_timer_alert(&self, _timer_id: u64, _kind: TimerKind, _mode: RestAlertMode) {}
    fn set_keep_screen_on(&self, _enabled: bool) {}
    fn drain_actions(&self) -> Vec<PlatformTimerAction> {
        Vec::new()
    }
    fn register_waker(&self, _waker: Box<dyn Fn() + Send + Sync>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_alert_mode_round_trips_setting_strings() {
        for mode in RestAlertMode::ALL {
            assert_eq!(RestAlertMode::from_setting_str(mode.as_setting_str()), mode);
        }
        assert_eq!(
            RestAlertMode::from_setting_str("unknown"),
            RestAlertMode::SoundAndVibe
        );
    }

    #[test]
    fn process_timer_ids_are_strictly_monotonic_and_nonzero() {
        let a = next_process_timer_id();
        let b = next_process_timer_id();
        let c = next_process_timer_id();
        assert!(a > 0);
        assert!(b > a);
        assert!(c > b);
    }
}
