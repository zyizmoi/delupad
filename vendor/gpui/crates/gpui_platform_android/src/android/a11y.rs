//! delu: a11y-names — GPUI's accessibility tree, published to Android (TalkBack, UI Automator).
//!
//! AccessKit's Android adapter installs an accessibility delegate on GameActivity's surface view.
//! Nothing is built until a service asks for a node; from then on GPUI sends one tree per frame.
//! The adapter has no word for "accessibility was switched off", so each update asks Android
//! first: when it is off, GPUI is told to stop building the tree and the adapter is replaced, so
//! the next service starts from a fresh one. No frame is drawn for this, and nothing runs while
//! the tree is off.

use std::sync::Arc;

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, Rect, TreeUpdate};
use accesskit_android::InjectingAdapter;
use anyhow::{Context as _, Result};
use gpui::A11yCallbacks;
use jni::{
    Env, jni_sig, jni_str,
    objects::{Global, JObject},
};
use parking_lot::Mutex;

/// GPUI's callbacks, shared by the adapter's handlers (called on the UI thread) and the window.
type Callbacks = Arc<Mutex<A11yCallbacks>>;

struct Activation(Callbacks);

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0.lock().activation)()
    }
}

struct Actions(Callbacks);

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        (self.0.lock().action)(request);
    }
}

/// One window's tree on its way to Android.
pub(crate) struct Accessibility {
    callbacks: Callbacks,
    /// The system's `AccessibilityManager`.
    manager: Global<JObject<'static>>,
    /// `None` only if installing a fresh adapter failed.
    adapter: Option<InjectingAdapter>,
}

impl Accessibility {
    pub(crate) fn new(callbacks: A11yCallbacks) -> Result<Self> {
        let callbacks = Arc::new(Mutex::new(callbacks));
        let app = super::android_app().context("no AndroidApp")?;
        let (manager, adapter) = super::with_activity(&app, |env, activity| {
            let name = env.new_string("accessibility")?;
            let manager = env
                .call_method(
                    activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[(&name).into()],
                )?
                .l()?;
            let manager = env.new_global_ref(manager)?;
            Ok((manager, inject(env, activity, &callbacks)?))
        })?;
        Ok(Self {
            callbacks,
            manager,
            adapter: Some(adapter),
        })
    }

    /// Publishes one frame's tree. `size` is the surface's, in device pixels.
    pub(crate) fn update(&mut self, mut update: TreeUpdate, size: (f64, f64)) {
        let app = super::android_app();
        let enabled = app.as_ref().map(|app| {
            super::with_activity(app, |env, _| {
                Ok(env
                    .call_method(&self.manager, jni_str!("isEnabled"), jni_sig!("()Z"), &[])?
                    .z()?)
            })
        });
        if let Some(Ok(false)) = enabled {
            (self.callbacks.lock().deactivation)();
            // The old delegate comes off the view before the new one goes on: both are posted to
            // the UI thread in this order.
            self.adapter = None;
            match app.as_ref().map(|app| {
                super::with_activity(app, |env, activity| inject(env, activity, &self.callbacks))
            }) {
                Some(Ok(adapter)) => self.adapter = Some(adapter),
                Some(Err(error)) => log::warn!("accessibility unavailable: {error:#}"),
                None => {}
            }
            return;
        }
        // Android calls a node with no size invisible, and readers then skip what is in it.
        if let Some(root) = update.tree.as_ref().map(|tree| tree.root)
            && let Some((_, node)) = update.nodes.iter_mut().find(|(id, _)| *id == root)
        {
            node.set_bounds(Rect {
                x0: 0.0,
                y0: 0.0,
                x1: size.0,
                y1: size.1,
            });
        }
        if let Some(adapter) = self.adapter.as_mut() {
            adapter.update_if_active(|| update);
        }
    }
}

/// Installs AccessKit's delegate on the surface view GameActivity draws into.
fn inject<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'local>,
    callbacks: &Callbacks,
) -> Result<InjectingAdapter> {
    let view = env
        .get_field(
            activity,
            jni_str!("mSurfaceView"),
            jni_sig!("Lcom/google/androidgamesdk/GameActivity$InputEnabledSurfaceView;"),
        )?
        .l()?;
    anyhow::ensure!(!view.is_null(), "GameActivity has no surface view");
    Ok(InjectingAdapter::new(
        env,
        &view,
        Activation(callbacks.clone()),
        Actions(callbacks.clone()),
    ))
}
