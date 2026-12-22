//! Conversion from `android-activity` input events to GPUI's [`PlatformInput`].
//!
//! Fingers and styluses become raw [`PlatformInput::Touch`] events: GPUI recognizes taps,
//! pans (with momentum), long presses and pinches from them itself. A pointing device
//! (an attached mouse) becomes mouse events. Hardware keys become key events.

use std::collections::HashMap;

use android_activity::input::{
    InputEvent, KeyAction, KeyEvent, Keycode, MotionAction, MotionEvent, ToolType,
};
use gpui::{
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Point, TouchEvent, TouchId, TouchPhase, px,
};

/// Gives every finger contact a [`TouchId`] that is never reused (GPUI requires it): Android
/// reuses small pointer ids for later contacts.
#[derive(Default)]
pub(crate) struct TouchTracker {
    next: u64,
    active: HashMap<i32, TouchId>,
}

impl TouchTracker {
    fn begin(&mut self, pointer_id: i32) -> TouchId {
        self.next += 1;
        let id = TouchId(self.next);
        self.active.insert(pointer_id, id);
        id
    }
}

/// Folds a physical modifier key's press or release into `held`.
///
/// delu: 0106 android-modifiers. An IME in front of the app (Gboard does this) forwards hardware
/// keys to the text connection and may drop their meta state: after a bare `KEYCODE_CTRL_LEFT`
/// down, `KEYCODE_Z` arrived with `meta_state == 0`, so the platform read Ctrl+Z as the letter
/// "z" and the editor typed it. The physical modifier keys' own down and up events still arrive,
/// so the window keeps their state and [`key_to_keystroke`] folds it into later keys that do not
/// report their own.
pub(crate) fn observe_modifiers(event: &KeyEvent, held: &mut Modifiers) {
    observe_modifier(event.key_code(), event.action() == KeyAction::Down, held);
}

fn observe_modifier(code: Keycode, down: bool, held: &mut Modifiers) {
    match code {
        Keycode::CtrlLeft | Keycode::CtrlRight => held.control = down,
        Keycode::ShiftLeft | Keycode::ShiftRight => held.shift = down,
        Keycode::AltLeft | Keycode::AltRight => held.alt = down,
        Keycode::MetaLeft | Keycode::MetaRight => held.platform = down,
        _ => {}
    }
}

/// Outcome of translating one android-activity input event.
pub(crate) enum Translated {
    /// Touch or mouse events from one `MotionEvent`, in order.
    Motion(Vec<PlatformInput>),
    /// Hardware keyboard input.
    Key(PlatformInput),
    /// The system Back key or gesture (`true` on press).
    Back(bool),
    /// IME state delivered via `MainEvent::InputAvailable` + `TextEvent`.
    /// Routed to `PlatformInputHandler` instead of the input callback.
    TextState(android_activity::input::TextInputState),
    /// The keyboard's action key (Done, Go, Search, Send), which a field with an input action
    /// shows where Enter would be.
    EditorAction,
    /// No-op event (unrecognized variants, etc.).
    None,
}

/// Translates a single android-activity input event for routing.
///
/// `scale_factor` is the window's logical-pixel scale. Android delivers
/// motion-event coordinates in *physical* pixels; GPUI works in logical
/// `Pixels`, so we divide by the scale factor here.
pub(crate) fn translate(
    event: &InputEvent,
    scale_factor: f32,
    touches: &mut TouchTracker,
    modifiers: &mut Modifiers,
) -> Translated {
    match event {
        InputEvent::MotionEvent(motion) => {
            Translated::Motion(translate_motion(motion, scale_factor, touches))
        }
        InputEvent::KeyEvent(key) if key.key_code() == Keycode::Back => {
            Translated::Back(key.action() == KeyAction::Down)
        }
        InputEvent::KeyEvent(key) => {
            observe_modifiers(key, modifiers);
            match translate_key(key, *modifiers) {
                Some(input) => Translated::Key(input),
                None => Translated::None,
            }
        }
        InputEvent::TextEvent(state) => Translated::TextState(state.clone()),
        InputEvent::TextAction(_) => Translated::EditorAction,
        // android-activity adds new variants over time; fall back to no-op.
        _ => Translated::None,
    }
}

fn logical(pointer: &android_activity::input::Pointer<'_>, scale_factor: f32) -> Point<gpui::Pixels> {
    Point { x: px(pointer.x() / scale_factor), y: px(pointer.y() / scale_factor) }
}

fn translate_motion(
    event: &MotionEvent,
    scale_factor: f32,
    touches: &mut TouchTracker,
) -> Vec<PlatformInput> {
    let action = event.action();
    // The pointer an action names (down/up of one finger among several).
    let index = event.pointer_index();
    let Some(first) = event.pointers().nth(index.min(event.pointer_count().saturating_sub(1))) else {
        return Vec::new();
    };
    if matches!(first.tool_type(), ToolType::Mouse) {
        return translate_mouse(event, &first, scale_factor);
    }
    let touch = |id: TouchId, phase: TouchPhase, position: Point<gpui::Pixels>, force: f32| {
        PlatformInput::Touch(TouchEvent {
            id,
            phase,
            position,
            predicted_position: None,
            force: (force > 0.0).then_some(force.min(1.0)),
        })
    };
    match action {
        MotionAction::Down | MotionAction::PointerDown => {
            let id = touches.begin(first.pointer_id());
            vec![touch(id, TouchPhase::Started, logical(&first, scale_factor), first.pressure())]
        }
        MotionAction::Up | MotionAction::PointerUp => {
            let Some(id) = touches.active.remove(&first.pointer_id()) else { return Vec::new() };
            vec![touch(id, TouchPhase::Ended, logical(&first, scale_factor), 0.0)]
        }
        MotionAction::Move => event
            .pointers()
            .filter_map(|p| {
                let id = *touches.active.get(&p.pointer_id())?;
                Some(touch(id, TouchPhase::Moved, logical(&p, scale_factor), p.pressure()))
            })
            .collect(),
        MotionAction::Cancel => {
            let ended: Vec<_> = touches.active.drain().collect();
            event
                .pointers()
                .filter_map(|p| {
                    let (_, id) = ended.iter().find(|(pid, _)| *pid == p.pointer_id())?;
                    Some(touch(*id, TouchPhase::Cancelled, logical(&p, scale_factor), 0.0))
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn translate_mouse(
    event: &MotionEvent,
    pointer: &android_activity::input::Pointer<'_>,
    scale_factor: f32,
) -> Vec<PlatformInput> {
    let position = logical(pointer, scale_factor);
    let modifiers = Modifiers::default();
    match event.action() {
        MotionAction::Down => vec![PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        })],
        MotionAction::Up | MotionAction::Cancel => vec![PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        })],
        MotionAction::Move => vec![PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers,
        })],
        MotionAction::HoverMove => vec![PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        })],
        _ => Vec::new(),
    }
}

/// The keyboard's action key as the app hears it: a press of Enter, which is what a one-line
/// field submits on.
pub(crate) fn enter_press() -> [PlatformInput; 2] {
    let keystroke = Keystroke {
        modifiers: Modifiers::default(),
        key: "enter".to_owned(),
        key_char: None,
    };
    [
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }),
        PlatformInput::KeyUp(KeyUpEvent { keystroke }),
    ]
}

fn translate_key(event: &KeyEvent, held: Modifiers) -> Option<PlatformInput> {
    let keystroke = key_to_keystroke(event, held)?;
    match event.action() {
        KeyAction::Down => Some(PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: event.repeat_count() > 0,
            prefer_character_input: false,
        })),
        KeyAction::Up => Some(PlatformInput::KeyUp(KeyUpEvent { keystroke })),
        // android-activity may report multi-key events; ignore them for v0.
        _ => None,
    }
}

fn key_to_keystroke(event: &KeyEvent, held: Modifiers) -> Option<Keystroke> {
    let key = key_name(event.key_code())?;
    let meta_state = event.meta_state();
    let own = Modifiers {
        control: meta_state.ctrl_on(),
        alt: meta_state.alt_on(),
        shift: meta_state.shift_on(),
        platform: meta_state.meta_on(),
        // Android's MetaState has no Fn-key bit; physical fn keys ride
        // through KEYCODE_FUNCTION instead.
        function: false,
    };
    let modifiers = merge_modifiers(key, own, held);
    let key_char = if !modifiers.control && !modifiers.alt && !modifiers.platform {
        printable_char(event.key_code(), modifiers.shift).map(|c| c.to_string())
    } else {
        None
    };
    Some(Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char,
    })
}

/// What a keystroke reports: the event's own modifiers, plus the physical keys still held (an IME
/// may forward the key without them, see [`observe_modifiers`]), minus the key's own modifier.
fn merge_modifiers(key: &str, own: Modifiers, held: Modifiers) -> Modifiers {
    let mut modifiers = Modifiers {
        control: own.control || held.control,
        alt: own.alt || held.alt,
        shift: own.shift || held.shift,
        platform: own.platform || held.platform,
        function: false,
    };
    // A modifier key's own event does not carry itself as a modifier.
    match key {
        "control" => modifiers.control = false,
        "alt" => modifiers.alt = false,
        "shift" => modifiers.shift = false,
        "platform" => modifiers.platform = false,
        _ => {}
    }
    modifiers
}

/// Mapping from android `Keycode` to GPUI key name (matching the macOS/Linux
/// vocabulary so cross-platform keymaps still work).
fn key_name(code: Keycode) -> Option<&'static str> {
    Some(match code {
        Keycode::Keycode0 => "0",
        Keycode::Keycode1 => "1",
        Keycode::Keycode2 => "2",
        Keycode::Keycode3 => "3",
        Keycode::Keycode4 => "4",
        Keycode::Keycode5 => "5",
        Keycode::Keycode6 => "6",
        Keycode::Keycode7 => "7",
        Keycode::Keycode8 => "8",
        Keycode::Keycode9 => "9",
        Keycode::A => "a",
        Keycode::B => "b",
        Keycode::C => "c",
        Keycode::D => "d",
        Keycode::E => "e",
        Keycode::F => "f",
        Keycode::G => "g",
        Keycode::H => "h",
        Keycode::I => "i",
        Keycode::J => "j",
        Keycode::K => "k",
        Keycode::L => "l",
        Keycode::M => "m",
        Keycode::N => "n",
        Keycode::O => "o",
        Keycode::P => "p",
        Keycode::Q => "q",
        Keycode::R => "r",
        Keycode::S => "s",
        Keycode::T => "t",
        Keycode::U => "u",
        Keycode::V => "v",
        Keycode::W => "w",
        Keycode::X => "x",
        Keycode::Y => "y",
        Keycode::Z => "z",
        Keycode::Space => "space",
        Keycode::Enter => "enter",
        Keycode::Tab => "tab",
        Keycode::Del => "backspace",
        Keycode::ForwardDel => "delete",
        Keycode::Escape => "escape",
        Keycode::DpadUp => "up",
        Keycode::DpadDown => "down",
        Keycode::DpadLeft => "left",
        Keycode::DpadRight => "right",
        Keycode::PageUp => "pageup",
        Keycode::PageDown => "pagedown",
        Keycode::MoveHome => "home",
        Keycode::MoveEnd => "end",
        Keycode::F1 => "f1",
        Keycode::F2 => "f2",
        Keycode::F3 => "f3",
        Keycode::F4 => "f4",
        Keycode::F5 => "f5",
        Keycode::F6 => "f6",
        Keycode::F7 => "f7",
        Keycode::F8 => "f8",
        Keycode::F9 => "f9",
        Keycode::F10 => "f10",
        Keycode::F11 => "f11",
        Keycode::F12 => "f12",
        Keycode::Comma => ",",
        Keycode::Period => ".",
        Keycode::Slash => "/",
        Keycode::Backslash => "\\",
        Keycode::Semicolon => ";",
        Keycode::Apostrophe => "'",
        Keycode::Grave => "`",
        Keycode::LeftBracket => "[",
        Keycode::RightBracket => "]",
        Keycode::Equals => "=",
        Keycode::Minus => "-",
        Keycode::Plus => "+",
        Keycode::ShiftLeft | Keycode::ShiftRight => "shift",
        Keycode::AltLeft | Keycode::AltRight => "alt",
        Keycode::CtrlLeft | Keycode::CtrlRight => "control",
        Keycode::MetaLeft | Keycode::MetaRight => "platform",
        _ => return None,
    })
}

/// A best-effort character mapping for keys that produce one. Android's IME
/// usually handles printable-character input for soft keyboards; this only
/// matters for hardware keyboards in edge cases (e.g. shortcut handlers that
/// inspect `key_char`).
fn printable_char(code: Keycode, shift: bool) -> Option<char> {
    let lower = match code {
        Keycode::A => 'a',
        Keycode::B => 'b',
        Keycode::C => 'c',
        Keycode::D => 'd',
        Keycode::E => 'e',
        Keycode::F => 'f',
        Keycode::G => 'g',
        Keycode::H => 'h',
        Keycode::I => 'i',
        Keycode::J => 'j',
        Keycode::K => 'k',
        Keycode::L => 'l',
        Keycode::M => 'm',
        Keycode::N => 'n',
        Keycode::O => 'o',
        Keycode::P => 'p',
        Keycode::Q => 'q',
        Keycode::R => 'r',
        Keycode::S => 's',
        Keycode::T => 't',
        Keycode::U => 'u',
        Keycode::V => 'v',
        Keycode::W => 'w',
        Keycode::X => 'x',
        Keycode::Y => 'y',
        Keycode::Z => 'z',
        Keycode::Space => ' ',
        Keycode::Keycode0 => '0',
        Keycode::Keycode1 => '1',
        Keycode::Keycode2 => '2',
        Keycode::Keycode3 => '3',
        Keycode::Keycode4 => '4',
        Keycode::Keycode5 => '5',
        Keycode::Keycode6 => '6',
        Keycode::Keycode7 => '7',
        Keycode::Keycode8 => '8',
        Keycode::Keycode9 => '9',
        _ => return None,
    };
    if shift {
        Some(lower.to_ascii_uppercase())
    } else {
        Some(lower)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_control_key_reaches_the_next_key_even_when_its_meta_state_is_empty() {
        // Gboard forwards KEYCODE_Z after a bare KEYCODE_CTRL_LEFT down with meta_state 0.
        let mut held = Modifiers::default();
        observe_modifier(Keycode::CtrlLeft, true, &mut held);
        let modifiers = merge_modifiers("z", Modifiers::default(), held);
        assert!(modifiers.control);
        assert!(!modifiers.shift);
        // Shift too, for Ctrl+Shift+Z (redo).
        observe_modifier(Keycode::ShiftLeft, true, &mut held);
        let modifiers = merge_modifiers("z", Modifiers::default(), held);
        assert!(modifiers.control && modifiers.shift);
        // Releasing the keys stops the fold: the next press is a plain letter again.
        observe_modifier(Keycode::CtrlLeft, false, &mut held);
        observe_modifier(Keycode::ShiftLeft, false, &mut held);
        let modifiers = merge_modifiers("z", Modifiers::default(), held);
        assert!(!modifiers.control && !modifiers.shift);
    }

    #[test]
    fn the_events_own_meta_state_still_counts_and_a_modifier_is_not_its_own_modifier() {
        let own = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert!(merge_modifiers("z", own, Modifiers::default()).control);
        let ctrl = merge_modifiers("control", own, Modifiers::default());
        assert!(!ctrl.control, "the control key's own event carries no control");
        let shift_own = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let shift = merge_modifiers("shift", shift_own, Modifiers::default());
        assert!(!shift.shift, "the shift key's own event carries no shift");
    }
}
