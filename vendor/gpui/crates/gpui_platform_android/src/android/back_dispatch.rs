//! System Back ingress (delu 0151): the host Activity's single
//! `OnBackPressedCallback` (registered in its `onCreate`; see the app's
//! `MainActivity`) forwards each committed Back here over JNI, and the
//! enabled flag travels the other way. The callback runs on the JVM main
//! thread while GPUI's window lives on the `android_main` thread, so events
//! queue process-wide (the pickers' registry precedent — one window per
//! process in practice) and the run loop drains them on the app thread;
//! the push wakes that loop through android-activity's waker. Predictive
//! progress events (delu 0154) ride the same queue: the drain folds them
//! into the window's level-triggered progress (latest value wins), and the
//! app reads it per frame.

use std::collections::VecDeque;
use std::sync::Mutex;

use anyhow::{Context as _, Result};
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JValue},
    sys::jfloat,
};

use super::android_app;
use super::jni_glue::with_activity;

/// One system Back event, delivered on the app thread by the run loop.
/// `progress` is the gesture's 0..1 travel (0 for a button press).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BackEvent {
    Started(f32),
    Progressed(f32),
    Cancelled,
    Invoked,
}

static QUEUE: Mutex<VecDeque<BackEvent>> = Mutex::new(VecDeque::new());

/// Queue one event from any thread and wake the app thread's looper.
pub(crate) fn push(event: BackEvent) {
    QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push_back(event);
    if let Some(app) = android_app() {
        app.create_waker().wake();
    }
}

/// Take every queued event, oldest first. Called on the app thread.
pub(crate) fn take_all() -> Vec<BackEvent> {
    QUEUE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .drain(..)
        .collect()
}

/// Tell the host callback whether the app would handle Back now. The host
/// method hops to the UI thread itself (`Activity.runOnUiThread`).
pub(crate) fn set_activity_back_enabled(enabled: bool) {
    let Some(app) = android_app() else {
        return;
    };
    let result: Result<()> = with_activity(&app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("setDeluBackEnabled"),
            jni_sig!((enabled: jboolean) -> void),
            &[JValue::Bool(enabled)],
        )
        .context("Activity.setDeluBackEnabled")?;
        Ok(())
    });
    if let Err(error) = result {
        log::warn!("android back: enabling the host callback failed: {error:#}");
    }
}

/// JNI entry point invoked by the host Activity's `OnBackPressedCallback`
/// (`handleOnBackPressed`), forwarded through
/// `dev.zed.gpui.NativeBridge.onBackPressed`.
///
/// # Safety
///
/// Only ever called by the JVM through the matching `native` declaration in
/// `dev.zed.gpui.NativeBridge`; we touch no JNI objects, so the
/// `EnvUnowned` needs no `with_env` round-trip.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onBackPressed<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    push(BackEvent::Invoked);
}

/// JNI entry point for `handleOnBackStarted` (delu 0154). # Safety: as
/// [`Java_dev_zed_gpui_NativeBridge_onBackPressed`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onBackStarted<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    progress: jfloat,
) {
    push(BackEvent::Started(progress));
}

/// JNI entry point for `handleOnBackProgressed` (delu 0154). # Safety: as
/// [`Java_dev_zed_gpui_NativeBridge_onBackPressed`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onBackProgressed<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    progress: jfloat,
) {
    push(BackEvent::Progressed(progress));
}

/// JNI entry point for `handleOnBackCancelled` (delu 0154). # Safety: as
/// [`Java_dev_zed_gpui_NativeBridge_onBackCancelled`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_onBackCancelled<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    push(BackEvent::Cancelled);
}
