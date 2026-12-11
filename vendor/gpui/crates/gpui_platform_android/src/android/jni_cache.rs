//! delu 0119: cached JNI handles for the calls the frame path makes.
//!
//! The IME inset query runs once per frame while the soft keyboard is up (a dismissal is only
//! visible as the inset going to zero), and it used to resolve its class and member handles on
//! every call: `FindClass` for `WindowInsets$Type`, `GetMethodID` for `Activity.getWindow`,
//! `Window.getDecorView`, `View.getRootWindowInsets`, `WindowInsets.getInsets`,
//! `GetStaticMethodID` for `WindowInsets$Type.ime()` and `GetFieldID` for `Insets.bottom` — seven
//! lookups, each of which walks the class's method table, before four calls. The phone's own stack
//! samples show that cost as `art::mirror::Class::FindClassMethod`.
//!
//! The handles are resolved once, on the first frame that needs them, and kept: a `jmethodID`
//! belongs to its class and stays valid while that class is loaded, so the system classes are held
//! for the process lifetime and the activity's own class through the activity that resolved it.
//! Nothing here runs on the frame path after the first call; the per-frame cost is four
//! `CallXMethod` and one `GetField` with ids in hand.

use std::sync::OnceLock;

use anyhow::Result;
use jni::{
    Env,
    ids::{JFieldID, JMethodID, JStaticMethodID},
    jni_sig, jni_str,
    objects::{Global, JClass, JObject},
    signature::JavaType,
};

/// The class handles and member ids the frame path needs, resolved once per process.
pub(crate) struct FrameJni {
    activity_get_window: JMethodID,
    window_get_decor_view: JMethodID,
    view_get_root_window_insets: JMethodID,
    /// The typed IME inset handles: API 30 and up only. Kept apart so a pre-30 device still
    /// gets the refresh-rate calls (repo review V02-02).
    ime: Option<ImeInsetJni>,
    activity_set_preferred_refresh: JMethodID,
    activity_panel_refresh_rate: JMethodID,
}

/// `WindowInsets$Type.ime()`, `WindowInsets.getInsets(int)` and `Insets.bottom` (API 30).
struct ImeInsetJni {
    /// `WindowInsets$Type`, held so its static method id stays valid.
    insets_type: Global<JClass<'static>>,
    insets_type_ime: JStaticMethodID,
    window_insets_get_insets: JMethodID,
    insets_bottom: JFieldID,
}

impl FrameJni {
    /// Resolves every handle from `activity`'s class and the system classes it touches. The
    /// typed inset handles are resolved only from API 30, where those classes exist.
    fn resolve(env: &mut Env<'_>, activity: &JObject<'_>) -> Result<Self> {
        let activity_class = env
            .get_object_class(activity)
            .map_err(|error| anyhow::anyhow!("Activity class: {error}"))?;
        let activity_get_window = env
            .get_method_id(
                &activity_class,
                jni_str!("getWindow"),
                jni_sig!(() -> "android.view.Window"),
            )
            .map_err(|error| anyhow::anyhow!("Activity.getWindow id: {error}"))?;
        let activity_set_preferred_refresh = env
            .get_method_id(
                &activity_class,
                jni_str!("setPreferredRefresh"),
                jni_sig!((boolean) -> void),
            )
            .map_err(|error| anyhow::anyhow!("Activity.setPreferredRefresh id: {error}"))?;
        let activity_panel_refresh_rate = env
            .get_method_id(
                &activity_class,
                jni_str!("panelRefreshRate"),
                jni_sig!(() -> float),
            )
            .map_err(|error| anyhow::anyhow!("Activity.panelRefreshRate id: {error}"))?;

        let window_class = env
            .find_class(jni_str!("android/view/Window"))
            .map_err(|error| anyhow::anyhow!("FindClass Window: {error}"))?;
        let window_get_decor_view = env
            .get_method_id(
                &window_class,
                jni_str!("getDecorView"),
                jni_sig!(() -> "android.view.View"),
            )
            .map_err(|error| anyhow::anyhow!("Window.getDecorView id: {error}"))?;
        let view_class = env
            .find_class(jni_str!("android/view/View"))
            .map_err(|error| anyhow::anyhow!("FindClass View: {error}"))?;
        let view_get_root_window_insets = env
            .get_method_id(
                &view_class,
                jni_str!("getRootWindowInsets"),
                jni_sig!(() -> "android.view.WindowInsets"),
            )
            .map_err(|error| anyhow::anyhow!("View.getRootWindowInsets id: {error}"))?;
        let ime = if super::insets::sdk_int(env)? >= 30 {
            Some(ImeInsetJni::resolve(env)?)
        } else {
            None
        };

        Ok(Self {
            activity_get_window,
            window_get_decor_view,
            view_get_root_window_insets,
            ime,
            activity_set_preferred_refresh,
            activity_panel_refresh_rate,
        })
    }
}

impl ImeInsetJni {
    fn resolve(env: &mut Env<'_>) -> Result<Self> {
        let insets_type_class = env
            .find_class(jni_str!("android/view/WindowInsets$Type"))
            .map_err(|error| anyhow::anyhow!("FindClass WindowInsets$Type: {error}"))?;
        let insets_type_ime = env
            .get_static_method_id(
                &insets_type_class,
                jni_str!("ime"),
                jni_sig!(() -> jint),
            )
            .map_err(|error| anyhow::anyhow!("WindowInsets$Type.ime id: {error}"))?;
        let window_insets_class = env
            .find_class(jni_str!("android/view/WindowInsets"))
            .map_err(|error| anyhow::anyhow!("FindClass WindowInsets: {error}"))?;
        let window_insets_get_insets = env
            .get_method_id(
                &window_insets_class,
                jni_str!("getInsets"),
                jni_sig!((mask: jint) -> "android.graphics.Insets"),
            )
            .map_err(|error| anyhow::anyhow!("WindowInsets.getInsets id: {error}"))?;
        let insets_class = env
            .find_class(jni_str!("android/graphics/Insets"))
            .map_err(|error| anyhow::anyhow!("FindClass Insets: {error}"))?;
        let insets_bottom = env
            .get_field_id(&insets_class, jni_str!("bottom"), jni_sig!(jint))
            .map_err(|error| anyhow::anyhow!("Insets.bottom id: {error}"))?;

        Ok(Self {
            insets_type: env
                .new_global_ref(insets_type_class)
                .map_err(|error| anyhow::anyhow!("WindowInsets$Type global ref: {error}"))?,
            insets_type_ime,
            window_insets_get_insets,
            insets_bottom,
        })
    }
}

static CACHE: OnceLock<Option<FrameJni>> = OnceLock::new();

/// The cached handles, resolved on the first call and reused for the life of the process.
pub(crate) fn frame_jni<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
) -> Option<&'static FrameJni> {
    CACHE
        .get_or_init(|| match FrameJni::resolve(env, activity) {
            Ok(cache) => {
                log::debug!("jni: frame-path handles resolved once");
                Some(cache)
            }
            Err(error) => {
                // A failed FindClass or GetMethodID leaves a Java exception pending; clear it so
                // the next JNI call on this thread does not abort.
                env.exception_clear();
                // Nothing on the frame path can work without them, so this is worth a warning
                // once rather than a per-frame log.
                log::warn!("jni: cannot resolve the frame-path handles: {error:#}");
                None
            }
        })
        .as_ref()
}

/// `Activity.getWindow()`.
pub(crate) fn activity_get_window<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    activity: &JObject<'local>,
) -> Result<JObject<'local>> {
    // SAFETY: the id was resolved from this activity's class, and the activity is an instance of
    // it; the class is held by the activity for as long as the call.
    let value = unsafe {
        env.call_method_unchecked(activity, jni.activity_get_window, JavaType::Object, &[])
    }
    .map_err(|error| anyhow::anyhow!("Activity.getWindow: {error}"))?;
    Ok(value.l().map_err(|error| anyhow::anyhow!("getWindow: {error}"))?)
}

/// `Window.getDecorView()`.
pub(crate) fn window_get_decor_view<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    window: &JObject<'local>,
) -> Result<JObject<'local>> {
    // SAFETY: `Window` is a system class that stays loaded, and the id came from it.
    let value = unsafe {
        env.call_method_unchecked(window, jni.window_get_decor_view, JavaType::Object, &[])
    }
    .map_err(|error| anyhow::anyhow!("Window.getDecorView: {error}"))?;
    Ok(value.l().map_err(|error| anyhow::anyhow!("getDecorView: {error}"))?)
}

/// `View.getRootWindowInsets()`.
pub(crate) fn view_get_root_window_insets<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    view: &JObject<'local>,
) -> Result<JObject<'local>> {
    // SAFETY: as above, with `View`'s id.
    let value = unsafe {
        env.call_method_unchecked(
            view,
            jni.view_get_root_window_insets,
            JavaType::Object,
            &[],
        )
    }
    .map_err(|error| anyhow::anyhow!("View.getRootWindowInsets: {error}"))?;
    Ok(value
        .l()
        .map_err(|error| anyhow::anyhow!("getRootWindowInsets: {error}"))?)
}

/// `WindowInsets.getInsets(WindowInsets$Type.ime())`, or `None` when there is no view tree yet.
pub(crate) fn ime_inset_pixels<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    insets: &JObject<'local>,
) -> Result<Option<i32>> {
    let Some(ime) = jni.ime.as_ref() else {
        // Below API 30: no typed IME inset.
        return Ok(None);
    };
    if insets.is_null() {
        return Ok(None);
    }
    // SAFETY: `WindowInsets$Type` is held in a global ref, so its static id is valid, and
    // `WindowInsets`/`Insets` are system classes.
    let ime_type = unsafe {
        env.call_static_method_unchecked(
            &ime.insets_type,
            ime.insets_type_ime,
            JavaType::Primitive(jni::signature::Primitive::Int),
            &[],
        )
    }
    .map_err(|error| anyhow::anyhow!("WindowInsets$Type.ime: {error}"))?
    .i()
    .map_err(|error| anyhow::anyhow!("ime(): {error}"))?;
    let ime_insets = unsafe {
        env.call_method_unchecked(
            insets,
            ime.window_insets_get_insets,
            JavaType::Object,
            &[jni::sys::jvalue { i: ime_type }],
        )
    }
    .map_err(|error| anyhow::anyhow!("WindowInsets.getInsets: {error}"))?
    .l()
    .map_err(|error| anyhow::anyhow!("getInsets: {error}"))?;
    if ime_insets.is_null() {
        return Ok(None);
    }
    let bottom = unsafe {
        env.get_field_unchecked(
            &ime_insets,
            ime.insets_bottom,
            JavaType::Primitive(jni::signature::Primitive::Int),
        )
    }
    .map_err(|error| anyhow::anyhow!("Insets.bottom: {error}"))?
    .i()
    .map_err(|error| anyhow::anyhow!("bottom: {error}"))?;
    Ok(Some(bottom.max(0)))
}

/// `Activity.setPreferredRefresh(boolean)`.
pub(crate) fn set_preferred_refresh<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    activity: &JObject<'local>,
    fast: bool,
) -> Result<()> {
    // SAFETY: the id was resolved from this activity's class.
    unsafe {
        env.call_method_unchecked(
            activity,
            jni.activity_set_preferred_refresh,
            JavaType::Primitive(jni::signature::Primitive::Void),
            &[jni::sys::jvalue { z: fast }],
        )
    }
    .map_err(|error| anyhow::anyhow!("Activity.setPreferredRefresh: {error}"))?;
    Ok(())
}

/// `Activity.panelRefreshRate()`.
pub(crate) fn panel_refresh_rate<'local>(
    env: &mut Env<'local>,
    jni: &FrameJni,
    activity: &JObject<'local>,
) -> Result<f32> {
    // SAFETY: as above.
    let value = unsafe {
        env.call_method_unchecked(
            activity,
            jni.activity_panel_refresh_rate,
            JavaType::Primitive(jni::signature::Primitive::Float),
            &[],
        )
    }
    .map_err(|error| anyhow::anyhow!("Activity.panelRefreshRate: {error}"))?;
    value
        .f()
        .map_err(|error| anyhow::anyhow!("panelRefreshRate: {error}"))
}
