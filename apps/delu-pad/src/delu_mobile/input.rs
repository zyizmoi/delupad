//! Input mode: touch or pointer, and whether a hardware keyboard is in use (design-notes 11.5, 11.9).
//!
//! Width decides the layout; this decides target sizes, hover behaviour and shortcut hints, and
//! the two are independent (a landscape tablet is wide and touch at once). The pure state is
//! [`InputState`]; the web build feeds it from a few lines of page script
//! (`window.__deluInput`, see platforms/web/index.html) and from GPUI's own last-input tracking.

/// What kind of pointer produced the last pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub(crate) enum PointerKind {
    /// A finger.
    Touch,
    /// A stylus.
    #[cfg_attr(
        not(any(test, target_family = "wasm")),
        expect(
            dead_code,
            reason = "web-only: the browser reports stylus pointer events"
        )
    )]
    Pen,
    /// A mouse or trackpad.
    #[default]
    Mouse,
}

impl PointerKind {
    /// Parses the DOM's `PointerEvent.pointerType`.
    #[cfg_attr(
        not(any(test, target_family = "wasm")),
        expect(
            dead_code,
            reason = "web-only: only the browser parses DOM pointer types"
        )
    )]
    pub(crate) fn from_dom(s: &str) -> Option<Self> {
        match s {
            "touch" => Some(Self::Touch),
            "pen" => Some(Self::Pen),
            "mouse" => Some(Self::Mouse),
            _ => None,
        }
    }
}

/// Touch or pointer: which metrics and affordances apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub(crate) enum InputMode {
    /// 48 px hit areas, no hover-only affordances.
    Touch,
    /// Desktop metrics, hover handles.
    #[default]
    Pointer,
}

/// The input facts the UI depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct InputState {
    primary_coarse: bool,
    last_pointer: PointerKind,
    hardware_keyboard: bool,
    soft_keyboard: bool,
}

impl InputState {
    /// A fresh state. `primary_coarse` is the primary pointer being a finger
    /// (`matchMedia("(pointer: coarse)")`, or a native phone or tablet).
    pub(crate) fn new(primary_coarse: bool) -> Self {
        Self {
            primary_coarse,
            last_pointer: if primary_coarse {
                PointerKind::Touch
            } else {
                PointerKind::Mouse
            },
            ..Self::default()
        }
    }

    /// Records the pointer type of a pointer event.
    pub(crate) fn pointer(&mut self, kind: PointerKind) {
        self.last_pointer = kind;
    }

    /// Follows GPUI's input modality (the shared rule with the web path,
    /// which feeds the same state from the page script): touch and mouse
    /// set the pointer kind, keyboard input leaves it alone — typing
    /// after a touch must not shrink targets. On a 2-in-1 the trackpad
    /// after a tap returns to pointer density, and vice versa.
    pub(crate) fn follow_last_input(&mut self, was_touch: bool, was_mouse: bool) {
        if was_touch {
            self.pointer(PointerKind::Touch);
        } else if was_mouse {
            self.pointer(PointerKind::Mouse);
        }
    }

    /// A physical key was pressed: hints switch on and the on-screen toolbar goes.
    pub(crate) fn physical_key(&mut self) {
        self.hardware_keyboard = true;
    }

    /// The on-screen keyboard opened or closed. Opening it again means the hardware keyboard is
    /// not in use: hints go (design-notes 11.9).
    pub(crate) fn set_soft_keyboard(&mut self, open: bool) {
        if open && !self.soft_keyboard {
            self.hardware_keyboard = false;
        }
        self.soft_keyboard = open;
    }

    /// Touch metrics apply whenever the primary pointer is coarse, at every width, and also after
    /// a finger touched a screen whose primary pointer is not one.
    pub(crate) fn mode(&self) -> InputMode {
        if self.primary_coarse || self.last_pointer == PointerKind::Touch {
            InputMode::Touch
        } else {
            InputMode::Pointer
        }
    }

    /// Whether a physical key has been pressed since the on-screen keyboard last opened.
    pub(crate) fn hardware_keyboard(&self) -> bool {
        self.hardware_keyboard
    }

    /// Whether the on-screen keyboard is up.
    pub(crate) fn soft_keyboard(&self) -> bool {
        self.soft_keyboard
    }

    /// Key caps on Check me, card actions and the palette footer: always with a pointer
    /// (desktop), on touch devices only once a physical key has been pressed.
    pub(crate) fn shortcut_hints(&self) -> bool {
        self.mode() == InputMode::Pointer || self.hardware_keyboard
    }

    /// The 48 px toolbar over the keyboard: touch and a caret in text. The caller shows it only
    /// while the on-screen keyboard is up, which is what it rides on (design-notes 11.8); a
    /// tablet with a hardware keyboard has no on-screen keyboard and so no toolbar (11.9). A
    /// physical key typed while the IME stays up (an adb injection, a Bluetooth key with the IME
    /// open) does not take it away: QA 59 found the toolbar gone after Ctrl+Z and after typed
    /// dashes, while the keyboard was still on screen.
    pub(crate) fn keyboard_toolbar(&self, caret_in_text: bool) -> bool {
        self.mode() == InputMode::Touch && caret_in_text
    }

    /// Hover-only affordances may be relied on only with a mouse or trackpad in play.
    pub(crate) fn hover(&self) -> bool {
        self.last_pointer == PointerKind::Mouse && !self.primary_coarse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_is_pointer_and_shows_hints() {
        let s = InputState::new(false);
        assert_eq!(s.mode(), InputMode::Pointer);
        assert!(s.shortcut_hints());
        assert!(s.hover());
        assert!(!s.keyboard_toolbar(true));
    }

    #[test]
    fn a_tablet_is_touch_at_every_width_even_with_a_mouse() {
        let mut s = InputState::new(true);
        assert_eq!(s.mode(), InputMode::Touch);
        s.pointer(PointerKind::Mouse);
        assert_eq!(
            s.mode(),
            InputMode::Touch,
            "a mouse does not shrink a tablet's targets"
        );
        assert!(!s.hover());
    }

    #[test]
    fn a_finger_on_a_laptop_switches_to_touch() {
        let mut s = InputState::new(false);
        s.pointer(PointerKind::Touch);
        assert_eq!(s.mode(), InputMode::Touch);
        s.pointer(PointerKind::Mouse);
        assert_eq!(s.mode(), InputMode::Pointer);
        s.pointer(PointerKind::Pen);
        assert_eq!(s.mode(), InputMode::Pointer);
    }

    #[test]
    fn first_physical_key_shows_hints_and_keeps_the_toolbar() {
        let mut s = InputState::new(true);
        assert!(!s.shortcut_hints());
        assert!(s.keyboard_toolbar(true));
        s.physical_key();
        assert!(s.shortcut_hints());
        // QA 59: the IME may still be up (hints say a hardware key was seen); the toolbar stays
        // until the on-screen keyboard goes.
        assert!(s.keyboard_toolbar(true));
        assert!(s.hardware_keyboard());
    }

    #[test]
    fn the_on_screen_keyboard_opening_takes_hints_away_again() {
        let mut s = InputState::new(true);
        s.physical_key();
        s.set_soft_keyboard(true);
        assert!(!s.hardware_keyboard());
        assert!(!s.shortcut_hints());
        // staying open does not reset a later physical key
        s.physical_key();
        s.set_soft_keyboard(true);
        assert!(s.hardware_keyboard());
        s.set_soft_keyboard(false);
        s.set_soft_keyboard(true);
        assert!(!s.hardware_keyboard());
    }

    #[test]
    fn no_toolbar_without_a_caret_in_text() {
        assert!(!InputState::new(true).keyboard_toolbar(false));
    }

    #[test]
    fn modality_follows_the_last_input_kind() {
        // A 2-in-1: mouse first, then a finger tap, then the trackpad.
        let mut s = InputState::new(false);
        s.follow_last_input(false, true);
        assert_eq!(s.mode(), InputMode::Pointer);
        s.follow_last_input(true, false);
        assert_eq!(s.mode(), InputMode::Touch);
        assert!(!s.hover());
        // Typing is neither: the touch kind (and its targets) stay.
        s.follow_last_input(false, false);
        assert_eq!(s.mode(), InputMode::Touch);
        s.follow_last_input(false, true);
        assert_eq!(s.mode(), InputMode::Pointer);
        assert!(s.hover());
        // A primarily-coarse device keeps touch density whatever follows.
        let mut t = InputState::new(true);
        t.follow_last_input(false, true);
        assert_eq!(t.mode(), InputMode::Touch);
    }

    #[test]
    fn dom_pointer_types() {
        assert_eq!(PointerKind::from_dom("touch"), Some(PointerKind::Touch));
        assert_eq!(PointerKind::from_dom("pen"), Some(PointerKind::Pen));
        assert_eq!(PointerKind::from_dom("mouse"), Some(PointerKind::Mouse));
        assert_eq!(PointerKind::from_dom("gamepad"), None);
    }
}
