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
pub(crate) mod metrics;
#[cfg(test)]
mod responsive_tests;
pub(crate) mod selection;
pub(crate) mod sheet;
pub(crate) mod shell;
pub(crate) mod size_class;
pub(crate) mod swipe;
pub(crate) mod toolbar;

use gpui::{App, Global, Window};

pub(crate) use input::{InputMode, InputState, PointerKind};
pub(crate) use layer::MobileUi;
pub(crate) use size_class::{Layout, LayoutTracker, SizeClass};

/// Below this much of the window taken by something at the bottom, the on-screen keyboard is up.
const KEYBOARD_MIN: f32 = 100.;

/// Height of the window-controls row (the desktop header, `HEADER_H`).
pub(crate) const LIGHTS_ROW: f32 = 44.;
/// Width the macOS traffic lights take at the top left.
pub(crate) const LIGHTS_W: f32 = 92.;

/// Below this window width a tablet-class settings page stacks into one column, like the phone's.
pub(crate) const TWO_COLUMN_MIN: f32 = 760.;

/// A top bar in a pane narrower than this drops the reader's status words ("4 notes · 1 open point") so the title keeps room.
pub(crate) const STATUS_MIN_PANE: f32 = 700.;

/// The width of the page pane: the window minus the sidebar beside it (280 pinned at touch density,
/// the dragged width on the desktop layout).
pub(crate) fn pane_width(
    layout: Layout,
    window_w: f32,
    sidebar_open: bool,
    desktop_sidebar_w: f32,
) -> f32 {
    if !sidebar_beside(layout, sidebar_open) {
        window_w
    } else if layout == Layout::Wide {
        window_w - desktop_sidebar_w
    } else {
        window_w - 280.
    }
}

/// Whether a sidebar occupies the window's left edge at this layout: only the two desktop-sized
/// layouts have one beside the page; on Compact and Medium the library is a screen or a drawer.
pub(crate) fn sidebar_beside(layout: Layout, sidebar_open: bool) -> bool {
    sidebar_open && matches!(layout, Layout::Expanded | Layout::Wide)
}

/// Native macOS outside full screen is the only place the system draws window controls over the app.
pub(crate) fn lights_drawn(mac: bool, fullscreen: bool) -> bool {
    mac && !fullscreen
}

/// Height a pane that starts at the window's top-left (the pinned sidebar, the drawer, the phone's
/// library screen) leaves above its content for the window controls.
pub(crate) fn pane_top_clear(mac: bool, fullscreen: bool) -> f32 {
    if lights_drawn(mac, fullscreen) {
        LIGHTS_ROW
    } else {
        0.
    }
}

/// Left padding a top bar adds to stay clear of the window controls: only a bar that starts at the
/// window's left edge needs it (no sidebar beside the page).
pub(crate) fn bar_left_clear(mac: bool, fullscreen: bool, beside: bool) -> f32 {
    if lights_drawn(mac, fullscreen) && !beside {
        LIGHTS_W
    } else {
        0.
    }
}

/// [`pane_top_clear`] for this build and window.
pub(crate) fn pane_top() -> f32 {
    pane_top_clear(cfg!(target_os = "macos"), crate::theme::fullscreen())
}

/// [`bar_left_clear`] for this build, window and frame.
pub(crate) fn bar_left() -> f32 {
    bar_left_clear(
        cfg!(target_os = "macos"),
        crate::theme::fullscreen(),
        metrics::beside(),
    )
}

/// Whether the page's headers see a sidebar at the left. On native macOS that is what is on screen
/// this frame; elsewhere the sidebar's own open flag, as before.
pub(crate) fn sidebar_at_left(open: bool) -> bool {
    if cfg!(target_os = "macos") {
        metrics::beside()
    } else {
        open
    }
}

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
    crate::delu_theme::color(crate::delu_theme::Token::Sel)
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
    metrics::set_current(env.layout);
    let ins = window.insets();
    let real = Insets {
        top: f32::from(ins.safe_area.top),
        right: f32::from(ins.safe_area.right),
        bottom: f32::from(ins.safe_area.bottom),
        left: f32::from(ins.safe_area.left),
    };
    // `?safe=top,right,bottom,left` (the page shell) stands in for a notch and home indicator
    // that a desktop browser does not have, so frames can be compared with the mockup.
    env.safe = web::safe_override().map_or(real, |o| Insets {
        top: real.top.max(o.top),
        right: real.right.max(o.right),
        bottom: real.bottom.max(o.bottom),
        left: real.left.max(o.left),
    });
    let vv = window.visual_viewport_bounds();
    let below = env.size.1 - f32::from(vv.origin.y + vv.size.height);
    // `?kbd=<px>` (the page shell) stands in for an on-screen keyboard that a desktop browser does not raise
    env.keyboard = below
        .max(f32::from(ins.ime.bottom))
        .max(web::keyboard_override())
        .max(0.);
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
    TOUCH.store(
        env.input.mode() == InputMode::Touch,
        std::sync::atomic::Ordering::Relaxed,
    );
    cx.set_global(env);
    env
}

/// The current environment (as of the last [`sync`]).
pub(crate) fn env(cx: &App) -> Env {
    if cx.has_global::<Env>() {
        *cx.global::<Env>()
    } else {
        Env::default()
    }
}

/// What the page script tells us (web only; natively these are inert).
/// The scroll position the page asked for (`?scroll=`), if any.
pub(crate) fn scroll_override() -> Option<f32> {
    web::scroll_override()
}

mod web {
    use super::PointerKind;
    use gpui::App;

    #[cfg(target_family = "wasm")]
    fn state() -> Option<js_sys::Object> {
        let w = web_sys::window()?;
        js_sys::Reflect::get(&w, &"__deluInput".into())
            .ok()?
            .dyn_into_object()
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
            state()
                .and_then(|s| js_sys::Reflect::get(&s, &"coarse".into()).ok())
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        }
        #[cfg(not(target_family = "wasm"))]
        false
    }

    /// The test keyboard height from the page's `?kbd=` parameter (0 when absent).
    pub(super) fn keyboard_override() -> f32 {
        #[cfg(target_family = "wasm")]
        {
            state()
                .and_then(|s| js_sys::Reflect::get(&s, &"kbd".into()).ok())
                .and_then(|v| v.as_f64())
                .unwrap_or(0.) as f32
        }
        #[cfg(not(target_family = "wasm"))]
        0.
    }

    /// The scroll position from the page's `?scroll=` parameter, in logical px.
    pub(super) fn scroll_override() -> Option<f32> {
        #[cfg(target_family = "wasm")]
        {
            state()
                .and_then(|s| js_sys::Reflect::get(&s, &"scroll".into()).ok())
                .and_then(|v| v.as_f64())
                .map(|v| v as f32)
        }
        #[cfg(not(target_family = "wasm"))]
        None
    }

    /// The test insets from the page's `?safe=` parameter.
    pub(super) fn safe_override() -> Option<super::Insets> {
        #[cfg(target_family = "wasm")]
        {
            let s = state()?;
            let a = js_sys::Reflect::get(&s, &"safe".into()).ok()?;
            let a: js_sys::Array = wasm_bindgen::JsCast::dyn_into(a).ok()?;
            let n = |i: u32| a.get(i).as_f64().unwrap_or(0.) as f32;
            (a.length() == 4).then(|| super::Insets {
                top: n(0),
                right: n(1),
                bottom: n(2),
                left: n(3),
            })
        }
        #[cfg(not(target_family = "wasm"))]
        None
    }

    /// The pointer type of the last pointer event the page saw.
    pub(super) fn last_pointer() -> Option<PointerKind> {
        #[cfg(target_family = "wasm")]
        {
            let t = state()
                .and_then(|s| js_sys::Reflect::get(&s, &"pointer".into()).ok())
                .and_then(|v| v.as_string())?;
            PointerKind::from_dom(&t)
        }
        #[cfg(not(target_family = "wasm"))]
        None
    }

    /// Whether the page script has seen a physical (non-IME) key since the last call.
    pub(super) fn physical_key_seen(_cx: &App) -> bool {
        #[cfg(target_family = "wasm")]
        {
            let Some(s) = state() else { return false };
            let hw = js_sys::Reflect::get(&s, &"hardwareKey".into())
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let _ = js_sys::Reflect::set(&s, &"hardwareKey".into(), &false.into());
            hw
        }
        #[cfg(not(target_family = "wasm"))]
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUTS: [Layout; 4] = [
        Layout::Compact,
        Layout::Medium,
        Layout::Expanded,
        Layout::Wide,
    ];

    #[test]
    fn macos_window_controls_stay_clear_in_every_size_class() {
        for layout in LAYOUTS {
            for open in [false, true] {
                let beside = sidebar_beside(layout, open);
                // a pane at the left edge (drawer, library screen, pinned sidebar) leaves the row
                assert!(pane_top_clear(true, false) >= LIGHTS_ROW, "{layout:?}");
                // a bar at the left edge starts right of the lights; beside a sidebar it need not
                let left = bar_left_clear(true, false, beside);
                if beside {
                    assert_eq!(left, 0., "{layout:?} open={open}");
                } else {
                    assert!(left >= LIGHTS_W, "{layout:?} open={open}");
                }
            }
        }
    }

    #[test]
    fn compact_and_medium_never_count_a_sidebar_beside_the_page() {
        assert!(!sidebar_beside(Layout::Compact, true));
        assert!(!sidebar_beside(Layout::Medium, true));
        assert!(sidebar_beside(Layout::Expanded, true));
        assert!(sidebar_beside(Layout::Wide, true));
        assert!(!sidebar_beside(Layout::Wide, false));
    }

    #[test]
    fn fullscreen_web_and_android_reserve_nothing() {
        for layout in LAYOUTS {
            let beside = sidebar_beside(layout, false);
            assert_eq!(pane_top_clear(true, true), 0.);
            assert_eq!(bar_left_clear(true, true, beside), 0.);
            assert_eq!(pane_top_clear(false, false), 0.);
            assert_eq!(bar_left_clear(false, false, beside), 0.);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn lights_width_matches_the_theme() {
        assert_eq!(LIGHTS_W, crate::theme::TRAFFIC_LIGHTS_W);
        assert_eq!(LIGHTS_ROW, crate::app::HEADER_H);
    }
}
