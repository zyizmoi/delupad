//! What Android's accessibility settings ask of the app, over JNI. The tree itself is published by
//! GPUI's Android back end.

use gpui_platform_android::{android_app, with_activity};
use jni::{JValue, jni_sig, jni_str};

/// `AccessibilityManager.FLAG_CONTENT_CONTROLS`: what is shown has something to press.
const CONTENT_CONTROLS: i32 = 4;

/// How long, in seconds, to keep up a message with a button that would otherwise stay `secs`:
/// Android's answer from the "Time to take action" setting, and `secs` when the person set none
/// (or before Android 10, which has no such setting).
pub(crate) fn time_to_act(secs: f32) -> f32 {
    let Some(app) = android_app() else {
        return secs;
    };
    let ms = (secs * 1000.0) as i32;
    let asked = with_activity(&app, |env, activity| {
        let name = env.new_string("accessibility")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!((name: "java.lang.String") -> "java.lang.Object"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let asked = env
            .call_method(
                &manager,
                jni_str!("getRecommendedTimeoutMillis"),
                jni_sig!((original: jint, flags: jint) -> jint),
                &[JValue::Int(ms), JValue::Int(CONTENT_CONTROLS)],
            )
            .and_then(|value| value.i());
        if asked.is_err() {
            env.exception_clear();
        }
        Ok(asked?)
    });
    match asked {
        Ok(asked) => secs.max(asked as f32 / 1000.0),
        Err(error) => {
            log::warn!("android: time to take action: {error:#}");
            secs
        }
    }
}
