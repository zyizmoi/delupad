//! The battery and low-power state over JNI, for the gates of BRIEF 5.2 (src/delu_reader/env.rs):
//! the sticky battery broadcast's `plugged` field and `PowerManager.isPowerSaveMode()`. Each is one
//! cheap binder call, and `env::power` caches the pair for 20 seconds. Anything that cannot be read
//! is `None`.
//!
//! Not `BatteryManager.isCharging()`: that is false for a phone on a charger whose level is not
//! rising (a weak USB port, a charge held for the battery's health, a full battery).
//! developer.android.com/training/monitoring-device-state/battery-monitoring

use gpui_platform_android::{android_app, with_activity};
use jni::{
    Env, jni_sig, jni_str,
    objects::{JObject, JValue},
};

/// `(on_battery, low_power)`: on battery means plugged into nothing.
pub(crate) fn state() -> (Option<bool>, Option<bool>) {
    let Some(app) = android_app() else {
        return (None, None);
    };
    let read = with_activity(&app, |env, activity| {
        let battery = plugged(env, activity)
            .ok()
            .and_then(crate::delu_reader::env::on_battery_when_plugged);
        let saver = service(env, activity, "power").and_then(|p| power_saving(env, &p));
        Ok((battery, saver.ok()))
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

fn power_saving<'l>(env: &mut Env<'l>, power: &JObject<'l>) -> anyhow::Result<bool> {
    use anyhow::Context as _;
    env.call_method(
        power,
        jni_str!("isPowerSaveMode"),
        jni_sig!(() -> bool),
        &[],
    )
    .context("isPowerSaveMode")?
    .z()
    .context("not a boolean")
}

/// `EXTRA_PLUGGED` of the sticky `ACTION_BATTERY_CHANGED` broadcast, read with no receiver; -1
/// where the broadcast does not say.
fn plugged<'l>(env: &mut Env<'l>, activity: &JObject<'l>) -> anyhow::Result<i32> {
    use anyhow::Context as _;
    let action = env
        .new_string("android.intent.action.BATTERY_CHANGED")
        .context("alloc action")?;
    let filter = env
        .new_object(
            jni_str!("android/content/IntentFilter"),
            jni_sig!((action: "java.lang.String") -> void),
            &[JValue::Object(&action)],
        )
        .context("IntentFilter")?;
    let none = JObject::null();
    let intent = env
        .call_method(
            activity,
            jni_str!("registerReceiver"),
            jni_sig!((receiver: "android.content.BroadcastReceiver", filter: "android.content.IntentFilter") -> "android.content.Intent"),
            &[JValue::Object(&none), JValue::Object(&filter)],
        )
        .context("registerReceiver")?
        .l()
        .context("battery state is not an object")?;
    anyhow::ensure!(!intent.is_null(), "no battery state");
    let key = env.new_string("plugged").context("alloc extra name")?;
    env.call_method(
        &intent,
        jni_str!("getIntExtra"),
        jni_sig!((name: "java.lang.String", def: i32) -> i32),
        &[JValue::Object(&key), JValue::Int(-1)],
    )
    .context("getIntExtra plugged")?
    .i()
    .context("plugged is not an int")
}

/// The system's "Remove animations" switch: `Settings.Global.ANIMATOR_DURATION_SCALE` is 0
/// when the user turned animations off (paper-mode spec slice 5). Fed to
/// `motion::set_os_reduced` by the power refresh, so the app opens with Motion Off while
/// the switch is on. `None` where it cannot be read.
pub(crate) fn animations_off() -> Option<bool> {
    use anyhow::Context as _;
    let app = android_app()?;
    let read = with_activity(&app, |env, activity| {
        let resolver = env
            .call_method(
                activity,
                jni_str!("getContentResolver"),
                jni_sig!(() -> "android.content.ContentResolver"),
                &[],
            )
            .context("getContentResolver")?
            .l()
            .context("resolver is not an object")?;
        let key = env
            .new_string("animator_duration_scale")
            .context("alloc setting name")?;
        let global = env
            .find_class(jni_str!("android/provider/Settings$Global"))
            .context("Settings.Global")?;
        env.call_static_method(
            &global,
            jni_str!("getInt"),
            jni_sig!((resolver: "android.content.ContentResolver", name: "java.lang.String", def: i32) -> i32),
            &[JValue::Object(&resolver), JValue::Object(&key), JValue::Int(1)],
        )
        .context("getInt animator_duration_scale")?
        .i()
        .context("scale is not an int")
    });
    let off = match read {
        Ok(scale) => Some(crate::design::motion::os_reduced_for_scale(scale)),
        Err(e) => {
            log::warn!("android: animator duration scale: {e:#}");
            None
        }
    };
    // One line per change (the refresh throttle keeps this to one read per 20 s).
    static LAST: std::sync::Mutex<Option<Option<bool>>> = std::sync::Mutex::new(None);
    if let Ok(mut last) = LAST.lock()
        && *last != Some(off)
    {
        log::info!("android: animations off: {off:?}");
        *last = Some(off);
    }
    off
}
