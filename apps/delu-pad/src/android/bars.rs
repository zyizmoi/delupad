//! The system bars' icon lightness over JNI, for the look the app draws: the status and
//! navigation bars are transparent over the app's paper (styles.xml), so their icons must be
//! dark on a light page and light on a dark one. The theme's `windowLightStatusBar` alone
//! leaves dark icons on a dark page, invisible in the dark look (paper-mode spec §10 Q11).
//!
//! Every call is passed on. The system recreates the Activity while the process lives on (a
//! change of navigation mode does it), and the new window starts with the theme's dark icons:
//! a value remembered for the process would leave them unreadable on a dark page.

use gpui_platform_android::{android_app, with_activity};
use jni::{jni_sig, jni_str, objects::JValue};

/// Sets the system bar icons light (`true`) or dark (`false`) to match the page under them.
pub(crate) fn set_light_icons(light: bool) {
    let Some(app) = android_app() else {
        return;
    };
    let _ = with_activity(&app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("setSystemBarIconsLight"),
            jni_sig!((light: bool) -> void),
            &[JValue::Bool(light)],
        )?;
        Ok(())
    });
}
