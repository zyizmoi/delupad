//! The system font size (delu 0182): `Configuration.fontScale`, which the Settings app sets
//! between 0.85 and 2.0 ("Font size" up to 200 %). GPUI reads it through
//! `Platform::text_scale_factor` and the app scales its text by it; the manifest handles
//! `fontScale` itself (`configChanges`), so a change arrives as `MainEvent::ConfigChanged` and
//! the activity is not recreated.
//!
//! The factor is linear. Android 14 draws larger sizes with a curve that grows them less
//! ("nonlinear font scaling"); the app keeps the plain factor on every version so a given
//! setting means the same everywhere, and holds it to the range Settings offers.
//!
//! <https://developer.android.com/guide/topics/ui/look-and-feel/text-scaling>

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};
use jni::{jni_sig, jni_str, sys::jfloat};

use super::jni_glue::with_activity;

/// The activity's current `Configuration.fontScale`, held to the range (`platform_values`), or `None` when the
/// activity cannot be asked.
pub(crate) fn read(app: &AndroidApp) -> Option<f32> {
    let asked = with_activity(app, |env, activity| -> Result<f32> {
        let resources = env
            .call_method(
                activity,
                jni_str!("getResources"),
                jni_sig!(() -> "android.content.res.Resources"),
                &[],
            )
            .context("Activity.getResources")?
            .l()
            .context("getResources returned non-object")?;
        let config = env
            .call_method(
                &resources,
                jni_str!("getConfiguration"),
                jni_sig!(() -> "android.content.res.Configuration"),
                &[],
            )
            .context("Resources.getConfiguration")?
            .l()
            .context("getConfiguration returned non-object")?;
        env.get_field(&config, jni_str!("fontScale"), jni_sig!(jfloat))
            .context("Configuration.fontScale")?
            .f()
            .context("fontScale is not a float")
    });
    match asked {
        Ok(scale) => Some(super::platform_values::clamp_font_scale(scale)),
        Err(error) => {
            log::warn!("font scale unread: {error:#}");
            None
        }
    }
}

