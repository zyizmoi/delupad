//! The battery and low-power state over JNI, for the gates of BRIEF 5.2 (src/delu_reader/env.rs):
//! `BatteryManager.isCharging()` and `PowerManager.isPowerSaveMode()`. Each is one cheap binder
//! call, and `env::power` caches the pair for 20 seconds. Anything that cannot be read is `None`.

use gpui_platform_android::{android_app, with_activity};
use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JValue},
};

/// `(on_battery, low_power)`: on battery means not charging and not full on a charger.
pub(crate) fn state() -> (Option<bool>, Option<bool>) {
    let Some(app) = android_app() else {
        return (None, None);
    };
    let read = with_activity(&app, |env, activity| {
        let battery = service(env, activity, "batterymanager")
            .and_then(|b| flag(env, &b, "isCharging"))
            .map(|charging| !charging);
        let saver = service(env, activity, "power").and_then(|p| flag(env, &p, "isPowerSaveMode"));
        Ok((battery.ok(), saver.ok()))
    });
    let state = read.unwrap_or_else(|e| {
        log::warn!("android: power state: {e:#}");
        (None, None)
    });
    // One line per change (the cache in env.rs keeps this to one read per 20 s).
    static LAST: std::sync::Mutex<Option<(Option<bool>, Option<bool>)>> =
        std::sync::Mutex::new(None);
    if let Ok(mut last) = LAST.lock()
        && *last != Some(state)
    {
        log::info!(
            "android: power: on_battery {:?}, low_power {:?}",
            state.0,
            state.1
        );
        *last = Some(state);
    }
    state
}

fn service<'l>(
    env: &mut Env<'l>,
    activity: &JObject<'l>,
    name: &str,
) -> anyhow::Result<JObject<'l>> {
    use anyhow::Context as _;
    let name = env.new_string(name).context("alloc service name")?;
    let obj = env
        .call_method(
            activity,
            jni_str!("getSystemService"),
            jni_sig!((name: "java.lang.String") -> "java.lang.Object"),
            &[JValue::Object(&name)],
        )
        .context("getSystemService")?
        .l()
        .context("service is not an object")?;
    anyhow::ensure!(!obj.is_null(), "service missing");
    Ok(obj)
}

fn flag<'l>(env: &mut Env<'l>, obj: &JObject<'l>, method: &str) -> anyhow::Result<bool> {
    use anyhow::Context as _;
    let m = if method == "isCharging" {
        jni_str!("isCharging")
    } else {
        jni_str!("isPowerSaveMode")
    };
    env.call_method(obj, m, jni_sig!(() -> bool), &[])
        .with_context(|| method.to_owned())?
        .z()
        .context("not a boolean")
}
