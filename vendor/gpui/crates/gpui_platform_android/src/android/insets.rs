//! IME inset query.
//!
//! With `windowSoftInputMode="adjustResize"` and edge-to-edge enabled, modern
//! Android no longer auto-resizes the GameActivity surface when the IME
//! shows — apps are expected to inspect `WindowInsets.Type.ime()` and adapt
//! their layout. This module exposes that bottom inset (in logical pixels)
//! so [`AndroidWindow`](super::window::AndroidWindow) can shrink its
//! reported bounds while the soft keyboard is visible, which keeps the
//! focused input visible above the keyboard instead of behind it.
//!
//! Pre-API-30 devices don't have the typed `WindowInsets.Type.ime()` API.
//! We detect the runtime SDK with `Build.VERSION.SDK_INT` and fall back to
//! `0` for older devices — the IME will overlap content there, but that's
//! the documented Android behaviour and most users are on API 30+ in
//! practice.

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};
use jni::{Env, jni_sig, jni_str, objects::JObject};

use super::jni_glue::with_activity;

/// Bottom inset (in logical pixels) currently occupied by the soft keyboard.
/// Returns `0.0` when the IME is hidden, when the view tree hasn't laid out
/// yet, or on pre-API-30 devices that don't expose the typed inset.
///
/// `scale_factor` converts the platform's physical-pixel inset to GPUI's
/// logical pixels — pass [`AndroidWindow::scale_factor`].
pub(crate) fn ime_bottom_inset_logical(app: &AndroidApp, scale_factor: f32) -> f32 {
    match query(app, scale_factor) {
        Ok(inset) => inset,
        Err(error) => {
            // Don't spam the log on every InsetsChanged event — the IME
            // inset query frequently races with view-tree teardown during
            // surface transitions, which throws benign exceptions.
            log::debug!("ime_bottom_inset_logical: {error:#}");
            0.0
        }
    }
}

fn query(app: &AndroidApp, scale_factor: f32) -> Result<f32> {
    if scale_factor <= 0.0 {
        return Ok(0.0);
    }
    with_activity(app, |env, activity| {
        if sdk_int(env)? < 30 {
            return Ok(0.0);
        }
        let bottom_px = ime_bottom_pixels(env, activity)?;
        Ok(bottom_px as f32 / scale_factor)
    })
}

/// `Build.VERSION.SDK_INT`, read once per process: it cannot change while the process runs,
/// and the keyboard-up frame path asks on every frame (repo review V02-04).
pub(crate) fn sdk_int<'local>(env: &mut Env<'local>) -> Result<i32> {
    static SDK_INT: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    if let Some(value) = SDK_INT.get() {
        return Ok(*value);
    }
    let value = read_sdk_int(env).inspect_err(|_| env.exception_clear())?;
    Ok(*SDK_INT.get_or_init(|| value))
}

fn read_sdk_int<'local>(env: &mut Env<'local>) -> Result<i32> {
    let class = env
        .find_class(jni_str!("android/os/Build$VERSION"))
        .context("FindClass Build$VERSION")?;
    let value = env
        .get_static_field(&class, jni_str!("SDK_INT"), jni_sig!(jint))
        .context("Build.VERSION.SDK_INT")?
        .i()
        .context("SDK_INT not int")?;
    Ok(value)
}

fn ime_bottom_pixels<'local>(env: &mut Env<'local>, activity: &JObject<'local>) -> Result<i32> {
    // delu 0119: the class and member handles are resolved once (see `jni_cache`); this runs on
    // every frame the keyboard is up, so it must not look any of them up again.
    let Some(jni) = super::jni_cache::frame_jni(env, activity) else {
        return Ok(0);
    };
    let window = super::jni_cache::activity_get_window(env, jni, activity)?;
    let decor = super::jni_cache::window_get_decor_view(env, jni, &window)?;
    let insets = super::jni_cache::view_get_root_window_insets(env, jni, &decor)?;
    Ok(super::jni_cache::ime_inset_pixels(env, jni, &insets)?.unwrap_or(0))
}

/// What the system covers, in logical pixels: the status and navigation bars and the display
/// cutout (`safe_area`), the soft keyboard (`ime`) and the strips whose swipes it takes
/// (`system_gestures`).
///
/// The activity is edge to edge, so the surface lies under all of these and the app pads
/// itself. From API 30 the typed insets are read; before that the deprecated
/// `getSystemWindowInset*` (bars and cutout, no keyboard) are used. All zero when the view tree
/// has no insets yet.
pub(crate) fn window_insets(app: &AndroidApp, scale_factor: f32) -> gpui::WindowInsets {
    match query_window_insets(app, scale_factor) {
        Ok(insets) => insets,
        Err(error) => {
            log::debug!("window_insets: {error:#}");
            gpui::WindowInsets::default()
        }
    }
}

fn query_window_insets(app: &AndroidApp, scale_factor: f32) -> Result<gpui::WindowInsets> {
    if scale_factor <= 0.0 {
        return Ok(gpui::WindowInsets::default());
    }
    with_activity(app, |env, activity| {
        let root = root_window_insets(env, activity)?;
        if root.is_null() {
            return Ok(gpui::WindowInsets::default());
        }
        // delu: the system gesture strips are read with the rest.
        let (safe, ime, gestures) = if sdk_int(env)? >= 30 {
            let type_class = env
                .find_class(jni_str!("android/view/WindowInsets$Type"))
                .context("FindClass WindowInsets$Type")?;
            let mut mask = |name: &jni::strings::JNIStr| -> Result<i32> {
                env.call_static_method(&type_class, name, jni_sig!(() -> jint), &[])
                    .with_context(|| "WindowInsets$Type mask")?
                    .i()
                    .context("mask not int")
            };
            let bars = mask(jni_str!("systemBars"))?;
            let cutout = mask(jni_str!("displayCutout"))?;
            let ime_mask = mask(jni_str!("ime"))?;
            let gesture_mask = mask(jni_str!("systemGestures"))?;
            (
                typed_insets(env, &root, bars | cutout)?,
                typed_insets(env, &root, ime_mask)?,
                typed_insets(env, &root, gesture_mask)?,
            )
        } else {
            let mut side = |name: &jni::strings::JNIStr| -> Result<i32> {
                env.call_method(&root, name, jni_sig!(() -> jint), &[])
                    .with_context(|| "getSystemWindowInset")?
                    .i()
                    .context("inset not int")
            };
            (
                [
                    side(jni_str!("getSystemWindowInsetLeft"))?,
                    side(jni_str!("getSystemWindowInsetTop"))?,
                    side(jni_str!("getSystemWindowInsetRight"))?,
                    side(jni_str!("getSystemWindowInsetBottom"))?,
                ],
                [0; 4],
                [0; 4],
            )
        };
        let edges = |[left, top, right, bottom]: [i32; 4]| gpui::Edges {
            left: gpui::px(left.max(0) as f32 / scale_factor),
            top: gpui::px(top.max(0) as f32 / scale_factor),
            right: gpui::px(right.max(0) as f32 / scale_factor),
            bottom: gpui::px(bottom.max(0) as f32 / scale_factor),
        };
        Ok(gpui::WindowInsets {
            safe_area: edges(safe),
            ime: edges(ime),
            system_gestures: edges(gestures),
            ..Default::default()
        })
    })
}

fn root_window_insets<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
) -> Result<JObject<'local>> {
    let window = env
        .call_method(activity, jni_str!("getWindow"), jni_sig!(() -> "android.view.Window"), &[])
        .context("Activity.getWindow")?
        .l()
        .context("getWindow returned non-object")?;
    let decor = env
        .call_method(&window, jni_str!("getDecorView"), jni_sig!(() -> "android.view.View"), &[])
        .context("Window.getDecorView")?
        .l()
        .context("getDecorView returned non-object")?;
    env.call_method(
        &decor,
        jni_str!("getRootWindowInsets"),
        jni_sig!(() -> "android.view.WindowInsets"),
        &[],
    )
    .context("View.getRootWindowInsets")?
    .l()
    .context("getRootWindowInsets returned non-object")
}

/// `[left, top, right, bottom]` of `WindowInsets.getInsets(mask)`, in physical pixels.
fn typed_insets<'local>(
    env: &mut Env<'local>,
    root: &JObject<'local>,
    mask: i32,
) -> Result<[i32; 4]> {
    let insets = env
        .call_method(
            root,
            jni_str!("getInsets"),
            jni_sig!((mask: jint) -> "android.graphics.Insets"),
            &[jni::objects::JValue::Int(mask)],
        )
        .context("WindowInsets.getInsets")?
        .l()
        .context("getInsets returned non-object")?;
    if insets.is_null() {
        return Ok([0; 4]);
    }
    let mut field = |name: &jni::strings::JNIStr| -> Result<i32> {
        env.get_field(&insets, name, jni_sig!(jint))
            .with_context(|| "Insets field")?
            .i()
            .context("Insets field not int")
    };
    Ok([
        field(jni_str!("left"))?,
        field(jni_str!("top"))?,
        field(jni_str!("right"))?,
        field(jni_str!("bottom"))?,
    ])
}
