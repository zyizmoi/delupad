//! Phone and tablet support, phase one (design-notes 11): the platform pieces and reusable
//! components, kept out of the shell so the desktop rebuild and this work do not collide.
//!
//! - [`size_class`]: the two width breakpoints (phone, overlay, docked) and hysteresis.
//! - [`input`]: touch or pointer, hardware keyboard switch.
//! - [`Env`]: both of those plus safe-area insets and the on-screen keyboard height, read once
//!   per frame by [`sync`] and available app-wide through [`env`].
//! - [`selection`], [`toolbar`]: the touch selection bar and handles, the keyboard toolbar.
//! - [`sheet`], [`gutter`], [`swipe`], [`bottom_bar`]: reusable components; [`demo`] shows them.

pub(crate) mod bottom_bar;
#[cfg_attr(
    any(not(target_family = "wasm"), not(feature = "dev-seed")),
    expect(
        dead_code,
        reason = "web-only: the phone demo screen is part of the dev-seed browser shell (A12-10)"
    )
)]
pub(crate) mod demo;
pub(crate) mod gutter;
pub(crate) mod input;
pub(crate) mod insets;
pub(crate) mod layer;
pub(crate) mod metrics;
#[cfg(test)]
mod responsive_tests;
pub(crate) mod selection;
#[cfg_attr(
    any(not(target_family = "wasm"), not(feature = "dev-seed")),
    expect(
        dead_code,
        reason = "web-only: the bottom sheet is the phone UI, native uses desktop panels"
    )
)]
pub(crate) mod sheet;
pub(crate) mod shell;
pub(crate) mod size_class;
pub(crate) mod swipe;
pub(crate) mod toolbar;

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Bounds, Global, HitboxBehavior, HitboxId, Pixels, Point, Window};

pub(crate) use input::{InputMode, InputState, PointerKind};
pub(crate) use layer::MobileUi;
pub(crate) use size_class::{Layout, LayoutTracker};

/// The two "Check me" controls of the phone layout: the dock's pear pill and the keyboard
/// toolbar's Delu mark. A finger's press is tracked at the touch layer (GPUI delivers a touch in
/// one piece on release), which is how a pressed state can show on touch down at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckSpot {
    /// The "Check me" pill in the dock.
    Dock = 0,
    /// The Delu mark at the keyboard toolbar's right end.
    Toolbar = 1,
}

/// A phone control that takes raw touch-downs (the dock's Check me, the keyboard toolbar's
/// Delu mark): where it painted, and the hitbox it inserted there. The touch layer claims it
/// only while GPUI's hit test still reaches that hitbox, so a sheet, dialog or the tour painted
/// over the control takes the press. Every later control records through this same helper.
#[derive(Clone, Default)]
pub(crate) struct TouchTarget(Rc<Cell<Option<(Bounds<Pixels>, HitboxId)>>>);

impl TouchTarget {
    /// Records the control's painted bounds and the hitbox it inserts there.
    pub(crate) fn record(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
        self.0.set(Some((bounds, hitbox)));
    }

    /// A control hidden this frame records nothing.
    pub(crate) fn clear(&self) {
        self.0.set(None);
    }

    /// Whether `p` is inside the control's painted bounds (the touch it already claimed).
    pub(crate) fn holds(&self, p: Point<Pixels>) -> bool {
        self.0.get().is_some_and(|(b, _)| b.contains(&p))
    }

    /// Whether a touch-down at `p` starts on the control: inside it, and still reached by the
    /// hit test, so nothing painted over the control holds the point.
    pub(crate) fn takes(&self, p: Point<Pixels>, window: &Window) -> bool {
        self.0
            .get()
            .is_some_and(|(b, hit)| b.contains(&p) && hit.is_hovered(window))
    }
}

impl CheckSpot {
    /// The check control at `p`, for a touch it already claimed (the dock's first).
    #[must_use]
    pub(crate) fn holds(p: Point<Pixels>, targets: [&TouchTarget; 2]) -> Option<Self> {
        [CheckSpot::Dock, CheckSpot::Toolbar]
            .into_iter()
            .find(|s| targets[*s as usize].holds(p))
    }

    /// The check control a touch-down at `p` starts on, if no layer painted over it: a press
    /// inside a sheet, a dialog or the tour belongs to that layer, never to the check under it.
    #[must_use]
    pub(crate) fn takes(
        p: Point<Pixels>,
        targets: [&TouchTarget; 2],
        window: &Window,
    ) -> Option<Self> {
        [CheckSpot::Dock, CheckSpot::Toolbar]
            .into_iter()
            .find(|s| targets[*s as usize].takes(p, window))
    }
}

/// What the phone's check controls show: a read out (the control dims, the Delu mark thinks) and a
/// read that failed (the mark is the worried one). Mirrored from the reader each time its status
/// changes, so the keyboard toolbar, a view of its own, follows the check it starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CheckUi {
    pub(crate) reading: bool,
    pub(crate) troubled: bool,
}

/// Below this much of the window taken by something at the bottom, the on-screen keyboard is up.
const KEYBOARD_MIN: f32 = 100.;

/// Below this window width a tablet-class settings page stacks into one column, like the phone's.
pub(crate) const TWO_COLUMN_MIN: f32 = 760.;

/// The touch sidebar pinned beside the page (design-notes 11.1).
pub(crate) const TOUCH_SIDEBAR_W: f32 = 280.;

/// The touch sidebar's painted width: its 280 px, and the cutout or side bar it reaches under.
pub(crate) fn touch_sidebar_w() -> f32 {
    TOUCH_SIDEBAR_W + insets::safe().left
}

/// The width of the page pane: the window minus the sidebar beside it (the 280 px touch sidebar
/// at touch density, the dragged width with a pointer) and the side insets.
pub(crate) fn pane_width(
    layout: Layout,
    window_w: f32,
    sidebar_open: bool,
    desktop_sidebar_w: f32,
) -> f32 {
    let safe = insets::safe();
    if !sidebar_beside(layout, sidebar_open) {
        window_w - safe.left - safe.right
    } else if touch_density() {
        window_w - touch_sidebar_w() - safe.right
    } else {
        window_w - desktop_sidebar_w - safe.left - safe.right
    }
}

/// Whether a sidebar occupies the window's left edge: only the docked layout has one beside the
/// page; phone and overlay widths show the library as a screen or a drawer.
pub(crate) fn sidebar_beside(layout: Layout, sidebar_open: bool) -> bool {
    sidebar_open && layout.docked()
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
    /// A phone on its side: the dock and status strip hide.
    pub(crate) fn short(&self) -> bool {
        size_class::is_short(self.size.1)
    }

    /// Whether the phone's bottom bar has its room: an on-screen keyboard or a short window takes
    /// it. The top bar carries the comments' button while it is away, and only then.
    pub(crate) fn dock_fits(&self) -> bool {
        self.keyboard < 100. && !self.short()
    }

    /// An on-screen keyboard over a short window: the title bar and status strip give their room
    /// to the line being typed (DESIGN.md §10). A physical keyboard takes none.
    pub(crate) fn typing_in_short_window(&self) -> bool {
        self.short() && self.input.soft_keyboard()
    }

    /// The height the keyboard toolbar takes: its own, or 0 where it would leave the page less
    /// than the line being typed and one more. On a phone on its side it gives way, as the title
    /// bar does (DESIGN.md §10).
    pub(crate) fn toolbar_height(&self) -> f32 {
        let two_lines = 2. * crate::editor_theme::body_line() + crate::editor_theme::block_gap();
        let left = self.size.1 - self.keyboard - self.safe.top - toolbar::HEIGHT;
        if self.typing_in_short_window() && left < two_lines {
            0.
        } else {
            toolbar::HEIGHT
        }
    }
}

thread_local! {
    /// Per UI thread: all windows on one thread share the pointer, and render tests on their own
    /// threads cannot see each other's finger.
    static TOUCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether key hints are drawn at all, from the last [`sync`] (see
    /// [`InputState::shortcut_hints`]). Kept beside `TOUCH` so the UI code that draws a hint but
    /// has no `App` at hand (the palette's caps, a menu row) asks one place.
    static HINTS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// True while the primary pointer is coarse (touch), at every width: the density rule of
/// design-notes 11.12. It never follows the width class.
pub(crate) fn touch_density() -> bool {
    TOUCH.with(std::cell::Cell::get)
}

/// Whether key hints are drawn at all: with a pointer, or on a touch screen once a physical key
/// has been pressed (design-notes 11.9). The last [`sync`]'s answer.
pub(crate) fn shortcut_hints() -> bool {
    HINTS.with(std::cell::Cell::get)
}

/// A native phone or tablet is a finger's device before the first event: the first frame already
/// draws touch chrome. (The web asks `(pointer: coarse)`; a desktop is a pointer device.) QA 59:
/// without this the cold-launch frame was pointer mode, and the keyboard toolbar stayed away
/// while the restored note had focus and the soft keyboard was up.
fn native_touch() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

/// A render test stands in for a tablet: the test window's pointer is a mouse, so set the input
/// the way a coarse device would report it.
#[cfg(test)]
pub(crate) fn set_touch_for_test(cx: &mut App, touch: bool) {
    if !cx.has_global::<Env>() {
        cx.set_global(Env::default());
    }
    let mut env = *cx.global::<Env>();
    env.input = InputState::new(touch);
    // a fresh Env would take the window's own (mouse) pointer on its first sync
    env.started = true;
    TOUCH.with(|t| t.set(touch));
    HINTS.with(|h| h.set(env.input.shortcut_hints()));
    cx.set_global(env);
}

/// Test-only: this thread is a pointer device again (what `set_touch_for_test(cx, false)` does to
/// the thread's state, without an `App`, so a guard can do it while a test unwinds).
#[cfg(test)]
pub(crate) fn clear_touch_for_test() {
    TOUCH.with(|t| t.set(false));
    HINTS.with(|h| h.set(InputState::new(false).shortcut_hints()));
}

/// True when the chrome uses touch targets and touch type: a coarse pointer, or the phone shell,
/// which is the design's phone at 15 to 15.5 whatever the pointer (design-notes 11.2).
pub(crate) fn touch_targets() -> bool {
    touch_density() || metrics::current().phone()
}

/// Touch metrics in the text layer: the selection is the neutral `--sel` fill then, because pear
/// means "already highlighted" (design-notes 11.7).
pub(crate) fn touch_selection() -> bool {
    touch_density()
}

/// `--sel`: light `oklch(86% 0.022 85)`, dark `oklch(35% 0.018 80)` (design-notes 11.7).
#[expect(
    dead_code,
    reason = "design-notes 11.7: the --sel fill for touch selection, kept for the selection renderer"
)]
pub(crate) fn selection_fill() -> gpui::Hsla {
    crate::delu_theme::color(crate::delu_theme::Token::Sel)
}

/// Registers the global and the keystroke observer. Call once at start-up.
pub(crate) fn init(cx: &mut App) {
    cx.set_global(Env::default());
    cx.observe_keystrokes(|ev, window, cx| {
        // Natively every keystroke is a physical key; on the web the page script says so.
        // A plain character typed while the soft keyboard is up is the IME, not a hardware
        // keyboard (QA3: Gboard typing switched the ⌘ caps on across the whole palette);
        // a modified or named key still counts.
        let changed = web::physical_key_seen(cx) || cfg!(not(target_family = "wasm"));
        let m = &ev.keystroke.modifiers;
        let ime_plain = cx.global::<Env>().input.soft_keyboard()
            && !(m.platform || m.control || m.alt)
            && ev.keystroke.key.chars().count() == 1;
        if changed && !ime_plain && !cx.global::<Env>().input.hardware_keyboard() {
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
    // the room the app has: the window less its own frame, where it draws one
    let content = crate::window_frame::content(window).size;
    env.size = (f32::from(content.width), f32::from(content.height));
    env.layout = env.tracker.update(env.size.0);
    metrics::set_current(env.layout);
    let ins = window.insets();
    let real = Insets {
        top: f32::from(ins.safe_area.top),
        right: f32::from(ins.safe_area.right),
        bottom: f32::from(ins.safe_area.bottom),
        left: f32::from(ins.safe_area.left),
    };
    // A render test stands in for a device's safe area: the test window has none, and its inset
    // observer is gpui_web's.
    #[cfg(test)]
    let real = tests::safe_override().unwrap_or(real);
    // `?safe=top,right,bottom,left` (the page shell) stands in for a notch and home indicator
    // that a desktop browser does not have, so frames can be compared with the mockup.
    env.safe = web::safe_override().map_or(real, |o| Insets {
        top: real.top.max(o.top),
        right: real.right.max(o.right),
        bottom: real.bottom.max(o.bottom),
        left: real.left.max(o.left),
    });
    let vv = window.visual_viewport_bounds();
    let below = f32::from(vp.height) - f32::from(vv.origin.y + vv.size.height);
    // `?kbd=<px>` (the page shell) stands in for an on-screen keyboard that a desktop browser does not raise
    // A render test stands in for one too: the test window has no IME inset.
    #[cfg(test)]
    let test_keyboard = tests::keyboard_override();
    #[cfg(not(test))]
    let test_keyboard = 0.;
    env.keyboard = below
        .max(f32::from(ins.ime.bottom))
        .max(web::keyboard_override())
        .max(test_keyboard)
        .max(0.);
    let gestures = (
        f32::from(ins.system_gestures.left),
        f32::from(ins.system_gestures.right),
    );
    #[cfg(test)]
    let gestures = tests::gestures_override().unwrap_or(gestures);
    insets::record(env.safe, gestures, env.keyboard);
    if !env.started {
        env.started = true;
        env.input = InputState::new(native_touch() || web::coarse(cx));
    }
    // Density follows the last input kind on every platform: the page
    // script's pointer type on web (pen included), GPUI's modality
    // natively. Keyboard input leaves the kind alone.
    if let Some(k) = web::last_pointer() {
        env.input.pointer(k);
    } else {
        env.input
            .follow_last_input(window.last_input_was_touch(), window.last_input_was_mouse());
    }
    env.input.set_soft_keyboard(env.keyboard >= KEYBOARD_MIN);
    TOUCH.with(|t| t.set(env.input.mode() == InputMode::Touch));
    HINTS.with(|h| h.set(env.input.shortcut_hints()));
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

/// Hides the soft keyboard when one is actually up (its inset is over the
/// window): blur whatever holds the keys, then ask the platform to dismiss
/// the IME. With a hardware keyboard or on desktop there is no inset and
/// nothing happens, so every caller can share this one path; the platform
/// split is only the hide call itself (`Window::dismiss_virtual_keyboard`,
/// plus the blur that drops the focused text handler). Returns whether it hid.
pub(crate) fn hide_soft_keyboard(window: &mut gpui::Window, cx: &mut gpui::App) -> bool {
    if env(cx).keyboard <= 0. {
        return false;
    }
    if window.focused(cx).is_some() {
        window.blur(cx);
    }
    window.dismiss_virtual_keyboard();
    true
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
    thread_local! {
        /// The page's `window.__deluInput`, looked up once it is there.
        static STATE: std::cell::RefCell<Option<js_sys::Object>> =
            const { std::cell::RefCell::new(None) };
        /// `?kbd=`, `?scroll=` and `?safe=`: the page fixes them when it loads, so they are read
        /// once, not on every frame (A12-08).
        static FIXED: std::cell::OnceCell<Fixed> = const { std::cell::OnceCell::new() };
    }

    /// The page parameters that never change while it is open.
    #[cfg(target_family = "wasm")]
    #[derive(Clone, Copy)]
    struct Fixed {
        kbd: f32,
        scroll: Option<f32>,
        safe: Option<super::Insets>,
    }

    #[cfg(target_family = "wasm")]
    fn state() -> Option<js_sys::Object> {
        if let Some(s) = STATE.with(|s| s.borrow().clone()) {
            return Some(s);
        }
        let w = web_sys::window()?;
        let s = js_sys::Reflect::get(&w, &"__deluInput".into())
            .ok()?
            .dyn_into_object()?;
        STATE.with(|c| *c.borrow_mut() = Some(s.clone()));
        Some(s)
    }

    #[cfg(target_family = "wasm")]
    fn fixed() -> Fixed {
        if let Some(f) = FIXED.with(|f| f.get().copied()) {
            return f;
        }
        let Some(s) = state() else {
            // the page script has not run yet: nothing to keep, ask again next frame
            return Fixed {
                kbd: 0.,
                scroll: None,
                safe: None,
            };
        };
        let num = |k: &str| {
            js_sys::Reflect::get(&s, &k.into())
                .ok()
                .and_then(|v| v.as_f64())
        };
        let safe = js_sys::Reflect::get(&s, &"safe".into())
            .ok()
            .and_then(|a| wasm_bindgen::JsCast::dyn_into::<js_sys::Array>(a).ok())
            .filter(|a| a.length() == 4)
            .map(|a| {
                let n = |i: u32| a.get(i).as_f64().unwrap_or(0.) as f32;
                super::Insets {
                    top: n(0),
                    right: n(1),
                    bottom: n(2),
                    left: n(3),
                }
            });
        let f = Fixed {
            kbd: num("kbd").unwrap_or(0.) as f32,
            scroll: num("scroll").map(|v| v as f32),
            safe,
        };
        FIXED.with(|c| {
            let _ = c.set(f);
        });
        f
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
            fixed().kbd
        }
        #[cfg(not(target_family = "wasm"))]
        0.
    }

    /// The scroll position from the page's `?scroll=` parameter, in logical px.
    pub(super) fn scroll_override() -> Option<f32> {
        #[cfg(target_family = "wasm")]
        {
            fixed().scroll
        }
        #[cfg(not(target_family = "wasm"))]
        None
    }

    /// The test insets from the page's `?safe=` parameter.
    pub(super) fn safe_override() -> Option<super::Insets> {
        #[cfg(target_family = "wasm")]
        {
            fixed().safe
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
pub(crate) use tests::{clear_safe, set_gestures, set_keyboard, set_safe};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// A safe area a render test wants instead of the test window's (always zero).
        static SAFE: Cell<Option<Insets>> = const { Cell::new(None) };
        static GESTURES: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
        /// An on-screen keyboard height a render test wants (none by default).
        static KEYBOARD: Cell<f32> = const { Cell::new(0.) };
    }

    /// What [`sync`] should read as the device's safe area in tests, if one was set.
    pub(super) fn safe_override() -> Option<Insets> {
        SAFE.with(Cell::get)
    }

    /// Stands in for a device's notch and home indicator in a render test.
    pub(crate) fn set_safe(safe: Insets) {
        SAFE.with(|s| s.set(Some(safe)));
    }

    /// Back to the test window's own (zero) insets.
    pub(crate) fn clear_safe() {
        SAFE.with(|s| s.set(None));
        GESTURES.with(|g| g.set(None));
    }

    pub(super) fn gestures_override() -> Option<(f32, f32)> {
        GESTURES.with(Cell::get)
    }

    /// Stands in for a device's sideways system gestures (left, right) in a render test.
    pub(crate) fn set_gestures(sides: (f32, f32)) {
        GESTURES.with(|g| g.set(Some(sides)));
    }

    /// What [`sync`] should read as the on-screen keyboard's height in tests.
    pub(super) fn keyboard_override() -> f32 {
        KEYBOARD.with(Cell::get)
    }

    /// Stands in for a device's soft keyboard in a render test (0 hides it).
    pub(crate) fn set_keyboard(height: f32) {
        KEYBOARD.with(|k| k.set(height));
    }

    #[test]
    fn only_a_docked_sidebar_sits_beside_the_page() {
        assert!(!sidebar_beside(Layout::Compact, true));
        assert!(!sidebar_beside(Layout::Overlay, true));
        assert!(sidebar_beside(Layout::Docked, true));
        assert!(!sidebar_beside(Layout::Docked, false));
    }
}
