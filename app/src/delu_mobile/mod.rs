//! Phone and tablet support, phase one (design-notes 11): the platform pieces and reusable
//! components, kept out of the shell so the desktop rebuild and this work do not collide.
//!
//! - [`size_class`]: width classes and the 1324 px three-pane threshold, with hysteresis.
//! - [`input`]: touch or pointer, hardware keyboard switch.
//! - [`Env`]: both of those plus safe-area insets and the on-screen keyboard height, read once
//!   per frame by [`sync`] and available app-wide through [`env`].
//! - [`selection`], [`toolbar`]: the touch selection bar and handles, the keyboard toolbar.
//! - [`sheet`], [`gutter`], [`swipe`], [`bottom_bar`]: reusable components; [`demo`] shows them.

#![allow(dead_code)]

pub(crate) mod bottom_bar;
pub(crate) mod demo;
pub(crate) mod gutter;
pub(crate) mod input;
pub(crate) mod layer;
pub(crate) mod selection;
pub(crate) mod sheet;
pub(crate) mod size_class;
pub(crate) mod swipe;
pub(crate) mod toolbar;

use gpui::{App, Global, Window};

pub(crate) use layer::MobileUi;
pub(crate) use input::{InputMode, InputState, PointerKind};
pub(crate) use size_class::{Layout, LayoutTracker, SizeClass};

/// Below this much of the window taken by something at the bottom, the on-screen keyboard is up.
const KEYBOARD_MIN: f32 = 100.;

/// Safe-area insets in logical px.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Insets {
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) left: f32,
}

/// Everything the responsive UI needs, refreshed every frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Env {
    pub(crate) layout: Layout,
    pub(crate) input: InputState,
    /// The window's logical size.
    pub(crate) size: (f32, f32),
    /// System UI the app must stay clear of (notch, home indicator).
    pub(crate) safe: Insets,
    /// Height of the on-screen keyboard (0 when closed), from the visual viewport.
    pub(crate) keyboard: f32,
    tracker: LayoutTracker,
    web_key_seq: u32,
    started: bool,
}

impl Global for Env {}

impl Env {
    /// The width class.
    pub(crate) fn size_class(&self) -> SizeClass {
        self.layout.size_class()
    }

    /// A phone on its side: the dock and status strip hide.
    pub(crate) fn short(&self) -> bool {
        size_class::is_short(self.size.1)
    }
}

static TOUCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True while touch metrics apply: the text selection is then the neutral `--sel` fill, because
/// pear means "already highlighted" (design-notes 11.7).
pub(crate) fn touch_selection() -> bool {
    TOUCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// `--sel`: light `oklch(86% 0.022 85)`, dark `oklch(35% 0.018 80)` (design-notes 11.7).
pub(crate) fn selection_fill() -> gpui::Hsla {
    use crate::delu_theme::Oklch;
    if crate::theme::dark() { Oklch::pct(35., 0.018, 80.).to_hsla() } else { Oklch::pct(86., 0.022, 85.).to_hsla() }
}

/// Registers the global and the keystroke observer. Call once at start-up.
pub(crate) fn init(cx: &mut App) {
    cx.set_global(Env::default());
    cx.observe_keystrokes(|_, window, cx| {
        // Natively every keystroke is a physical key; on the web the page script says so.
        let changed = web::physical_key_seen(cx) || cfg!(not(target_family = "wasm"));
        if changed && !cx.global::<Env>().input.hardware_keyboard() {
            cx.global_mut::<Env>().input.physical_key();
            window.refresh();
        }
    })
    .detach();
}

/// Reads the window and the page into [`Env`]. Call at the top of the root render.
pub(crate) fn sync(window: &Window, cx: &mut App) -> Env {
    if !cx.has_global::<Env>() {
        cx.set_global(Env::default());
    }
    let mut env = *cx.global::<Env>();
    let vp = window.viewport_size();
    env.size = (f32::from(vp.width), f32::from(vp.height));
    env.layout = env.tracker.update(env.size.0);
    let ins = window.insets();
    env.safe = Insets {
        top: f32::from(ins.safe_area.top),
        right: f32::from(ins.safe_area.right),
        bottom: f32::from(ins.safe_area.bottom),
        left: f32::from(ins.safe_area.left),
    };
    let vv = window.visual_viewport_bounds();
    let below = env.size.1 - f32::from(vv.origin.y + vv.size.height);
    env.keyboard = below.max(f32::from(ins.ime.bottom)).max(0.);
    if !env.started {
        env.started = true;
        env.input = InputState::new(web::coarse(cx));
    }
    if window.last_input_was_touch() {
        env.input.pointer(PointerKind::Touch);
    } else if let Some(k) = web::last_pointer() {
        env.input.pointer(k);
    }
    env.input.set_soft_keyboard(env.keyboard >= KEYBOARD_MIN);
    TOUCH.store(env.input.mode() == InputMode::Touch, std::sync::atomic::Ordering::Relaxed);
    cx.set_global(env);
    env
}

/// The current environment (as of the last [`sync`]).
pub(crate) fn env(cx: &App) -> Env {
    if cx.has_global::<Env>() { *cx.global::<Env>() } else { Env::default() }
}

/// What the page script tells us (web only; natively these are inert).
mod web {
    use super::PointerKind;
    use gpui::App;

    #[cfg(target_family = "wasm")]
    fn state() -> Option<js_sys::Object> {
        let w = web_sys::window()?;
        js_sys::Reflect::get(&w, &"__deluInput".into()).ok()?.dyn_into_object()
    }

    #[cfg(target_family = "wasm")]
    trait IntoObject {
        fn dyn_into_object(self) -> Option<js_sys::Object>;
    }
    #[cfg(target_family = "wasm")]
    impl IntoObject for wasm_bindgen::JsValue {
        fn dyn_into_object(self) -> Option<js_sys::Object> {
            use wasm_bindgen::JsCast;
            self.dyn_into::<js_sys::Object>().ok()
        }
    }

    /// `(pointer: coarse)` at start-up (or the `?input=touch` override).
    pub(super) fn coarse(_cx: &App) -> bool {
        #[cfg(target_family = "wasm")]
        {
            return state().and_then(|s| js_sys::Reflect::get(&s, &"coarse".into()).ok()).and_then(|v| v.as_bool()).unwrap_or(false);
        }
        #[cfg(not(target_family = "wasm"))]
        false
    }

    /// The pointer type of the last pointer event the page saw.
    pub(super) fn last_pointer() -> Option<PointerKind> {
        #[cfg(target_family = "wasm")]
        {
            let t = state().and_then(|s| js_sys::Reflect::get(&s, &"pointer".into()).ok()).and_then(|v| v.as_string())?;
            return PointerKind::from_dom(&t);
        }
        #[cfg(not(target_family = "wasm"))]
        None
    }

    /// Whether the page script has seen a physical (non-IME) key since the last call.
    pub(super) fn physical_key_seen(_cx: &App) -> bool {
        #[cfg(target_family = "wasm")]
        {
            let Some(s) = state() else { return false };
            let hw = js_sys::Reflect::get(&s, &"hardwareKey".into()).ok().and_then(|v| v.as_bool()).unwrap_or(false);
            let _ = js_sys::Reflect::set(&s, &"hardwareKey".into(), &false.into());
            return hw;
        }
        #[cfg(not(target_family = "wasm"))]
        false
    }
}
