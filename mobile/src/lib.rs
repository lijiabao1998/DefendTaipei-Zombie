//! Android entry point. `#[bevy_main]` generates the `android_main` symbol that
//! GameActivity calls after `System.loadLibrary("defend_taipei_zombie_android")`.

use bevy::prelude::*;

#[bevy_main]
fn main() {
    defend_taipei_zombie::run();
}

/// These short callbacks run on Java-owned threads. No JNI references escape
/// the call, and a bad diagnostic never unwinds through the Android VM.
#[cfg(target_os = "android")]
mod device_bridge {
    use jni::{
        JNIEnv,
        objects::{JClass, JString},
        sys::{JNI_FALSE, JNI_TRUE, jboolean, jint, jlong},
    };

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativePublishDeviceSnapshot(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        value: JString<'_>,
    ) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Bound before materializing UTF-8 as well as in the shared parser.
            let len = env
                .call_method(&value, "length", "()I", &[])
                .and_then(|value| value.i());
            if !len.is_ok_and(|len| {
                len >= 0 && len as usize <= defend_taipei_zombie::device::DEVICE_JSON_LIMIT
            }) {
                return;
            }
            if let Ok(text) = env.get_string(&value) {
                let text: String = text.into();
                if let Err(reason) = defend_taipei_zombie::device::publish_android_snapshot(&text) {
                    eprintln!("DTDEVICE rejected reason={reason}");
                }
            }
        }));
        // A diagnostics allocation/read error must not crash the activity.
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeRequestedFrameRate(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jint {
        defend_taipei_zombie::device::requested_frame_rate_hint() as jint
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeTakeHapticRequest(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jint {
        defend_taipei_zombie::device::take_haptic_request() as jint
    }

    /// Linux tid of the thread that runs the Bevy main schedule. `0` until the
    /// first frame, which lets the Java pump retry instead of creating a
    /// Performance Hint session for the wrong thread.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeFrameThreadTid(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jint {
        defend_taipei_zombie::device::frame_thread_tid()
    }

    /// Most recent main-schedule work duration, consumed once. The Java side
    /// reports it to ADPF and never assumes this value is a frame interval.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeTakeFrameWorkNs(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jlong {
        defend_taipei_zombie::device::take_frame_work_ns() as jlong
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeClearHapticRequest(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) {
        defend_taipei_zombie::device::clear_haptic_request();
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeTakeReportShareRequest(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jboolean {
        if defend_taipei_zombie::device::take_report_share_request() {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_tw_lijiabao_defendtaipei_zombie_MainActivity_nativeReportShareResult(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        status: jint,
    ) {
        defend_taipei_zombie::device::publish_report_share_result(status.try_into().unwrap_or(5));
    }
}
