// Module layout mirrors `gpui_platform_linux::linux::*` for muscle memory: each piece
// of the platform owns its own file, the `pub use` re-exports below collapse
// them under `crate::android::*` so the `Platform` impl in `platform.rs` can
// say `super::AndroidWindow` etc.
mod a11y;
mod app;
mod back_dispatch;
#[cfg(feature = "trace-slices")]
mod atrace;
mod bell;
mod clipboard;
mod dispatcher;
mod display;
mod emoji;
mod fonts;
pub mod ime;
mod input;
mod ime_queue;
mod insets;
mod jni_cache;
mod performance_hint;
mod intents;
mod jni_glue;
mod keyboard;
mod keystore;
mod pickers;
mod picker_initial;
mod platform;
mod platform_values;
mod sched;
mod text_scale;
mod text_system;
mod vsync;
mod window;

pub use app::{android_app, set_android_app};
pub(crate) use dispatcher::*;
pub(crate) use display::*;
pub use ime::{keyboard_bottom_inset, request_ime_input_type};
pub(crate) use insets::ime_bottom_inset_logical;
pub(crate) use text_system::AndroidTextSystem;
pub(crate) use keyboard::*;
pub(crate) use vsync::VsyncClock;
pub use pickers::{pick_directory, pick_files, pick_images};
pub use jni_glue::{java_string_to_rust, with_activity};
pub use platform::AndroidPlatform;
pub(crate) use window::*;

use std::rc::Rc;

/// Build the default GPUI `Platform` for Android.
///
/// This is what [`gpui_platform::current_platform`] hands back when running
/// on `target_os = "android"`. You normally do **not** call it directly —
/// instead use [`gpui_platform::application`] inside `android_main`.
///
/// # Parameters
///
/// - `headless` is forwarded to [`AndroidPlatform::new`]. When `true`,
///   `open_window` returns an error so consumers can run executors / text
///   systems without trying to allocate a `wgpu::Surface`. The Android port
///   does not have a separate headless backend; the flag is just stashed on
///   the platform struct.
///
/// # Threading
///
/// Returns an [`Rc<dyn Platform>`] (so it must be held on the same thread
/// that constructed it). The returned platform's [`Platform::run`] method
/// blocks the calling thread; that thread becomes that platform's "main"
/// thread. A later `android_main` in the same process (an Activity the system
/// destroyed and recreated while the process lived) gets its own platform and
/// records its own main thread, so the second `App` builds instead of failing
/// `App::new_app`'s main-thread check. (delu 0065)
///
/// [`gpui_platform::current_platform`]: https://docs.rs/gpui_platform/latest/gpui_platform/fn.current_platform.html
/// [`gpui_platform::application`]: https://docs.rs/gpui_platform/latest/gpui_platform/fn.application.html
/// [`Platform::run`]: gpui::Platform::run
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    Rc::new(AndroidPlatform::new(headless))
}
