//! Conversion from `android-activity` input events to GPUI's [`PlatformInput`].
//!
//! Fingers and styluses become raw [`PlatformInput::Touch`] events: GPUI recognizes taps,
//! pans (with momentum), long presses and pinches from them itself. A pointing device
//! (an attached mouse) becomes mouse events. Hardware keys become key events.

use std::collections::HashMap;

use android_activity::input::{
    InputEvent, KeyAction, KeyEvent, Keycode, MetaState, MotionAction, MotionEvent, ToolType,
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
/// delu: 0106 android-modifiers. An IME in front of the app forwards hardware keys to the text
/// connection and may drop their meta state. The physical modifier keys' own down and up events
/// still arrive, so the window keeps their state and [`key_to_keystroke`] folds it into later
/// keys that do not report their own.
pub(crate) fn observe_modifiers(event: &KeyEvent, held: &mut Modifiers) {
    let press = KeyPress {
        code: event.key_code(),
        down: event.action() == KeyAction::Down,
        meta: event.meta_state(),
        repeat: false,
    };
    observe_modifier(&press, held);
}

/// Ctrl and Meta chords come straight from the attached keyboard (`ImeActivity`, delu 0204), so
/// their meta state is right: a key that carries neither lets go of one whose release was lost.
/// Shift and Alt still pass through the input method, which may drop them.
pub(crate) fn observe_modifier(press: &KeyPress, held: &mut Modifiers) {
    let down = press.down;
    match press.code {
        Keycode::CtrlLeft | Keycode::CtrlRight => held.control = down,
        Keycode::ShiftLeft | Keycode::ShiftRight => held.shift = down,
        Keycode::AltLeft | Keycode::AltRight => held.alt = down,
        Keycode::MetaLeft | Keycode::MetaRight => held.platform = down,
        _ => {
            held.control &= press.meta.ctrl_on();
            held.platform &= press.meta.meta_on();
        }
    }
}

/// Outcome of translating one android-activity input event.
pub(crate) enum Translated {
    /// Touch or mouse events from one `MotionEvent`, in order.
    Motion(Vec<PlatformInput>),
    /// Hardware keyboard input, and the device it came from, whose key map says what it types.
    Key(KeyPress, i32),
    /// The system Back key or gesture (`true` on press).
    Back(bool),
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
            match key.action() {
                KeyAction::Down | KeyAction::Up => Translated::Key(
                    KeyPress {
                        code: key.key_code(),
                        down: key.action() == KeyAction::Down,
                        meta: key.meta_state(),
                        repeat: key.repeat_count() > 0,
                    },
                    key.device_id(),
                ),
                _ => Translated::None,
            }
        }
        // Text and editor actions come through `ime_queue` (delu 0189), never this way.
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

/// One press or release of a key, from a keyboard attached to the device or the soft keyboard.
pub(crate) struct KeyPress {
    pub(crate) code: Keycode,
    pub(crate) down: bool,
    pub(crate) meta: MetaState,
    pub(crate) repeat: bool,
}

/// The GPUI event for a key. `typed` is what the device's key map says the key types.
pub(crate) fn key_input(press: &KeyPress, held: Modifiers, typed: Option<char>) -> Option<PlatformInput> {
    let keystroke = key_to_keystroke(press, held, typed.filter(|c| !c.is_control()))?;
    Some(if press.down {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: press.repeat,
            prefer_character_input: false,
        })
    } else {
        PlatformInput::KeyUp(KeyUpEvent { keystroke })
    })
}

fn key_to_keystroke(press: &KeyPress, held: Modifiers, typed: Option<char>) -> Option<Keystroke> {
    // A key without a name of its own (`@`, `#`) is named after what it types.
    let key = match key_name(press.code) {
        Some(name) => name.to_owned(),
        None => typed?.to_string(),
    };
    let own = Modifiers {
        control: press.meta.ctrl_on(),
        alt: press.meta.alt_on(),
        shift: press.meta.shift_on(),
        platform: press.meta.meta_on(),
        function: false,
    };
    let modifiers = merge_modifiers(&key, own, held);
    let key_char = if !modifiers.control && !modifiers.alt && !modifiers.platform {
        typed
            .or_else(|| printable_char(press.code, modifiers.shift))
            .map(|c| c.to_string())
    } else {
        None
    };
    Some(Keystroke {
        modifiers,
        key,
        key_char,
    })
}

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

    fn press(code: Keycode, down: bool, meta: u32) -> KeyPress {
        KeyPress {
            code,
            down,
            meta: MetaState(meta),
            repeat: false,
        }
    }

    #[test]
    fn a_held_shift_key_reaches_the_next_key_even_when_its_meta_state_is_empty() {
        let mut held = Modifiers::default();
        observe_modifier(&press(Keycode::ShiftLeft, true, 0), &mut held);
        observe_modifier(&press(Keycode::DpadLeft, true, 0), &mut held);
        assert!(merge_modifiers("left", Modifiers::default(), held).shift);
        // Releasing the key stops the fold.
        observe_modifier(&press(Keycode::ShiftLeft, false, 0), &mut held);
        assert!(!merge_modifiers("left", Modifiers::default(), held).shift);
    }

    /// The release of Ctrl was lost with the keyboard's old connection: Shift+End then read as
    /// Ctrl+Shift+End, which chooses to the end of the note.
    #[test]
    fn a_key_without_ctrl_lets_go_of_one_whose_release_was_lost() {
        const CTRL_ON: u32 = 0x1000;
        let mut held = Modifiers::default();
        observe_modifier(&press(Keycode::CtrlLeft, true, CTRL_ON), &mut held);
        observe_modifier(&press(Keycode::Z, true, CTRL_ON), &mut held);
        assert!(held.control, "a chord keeps it");
        observe_modifier(&press(Keycode::MoveEnd, true, 0), &mut held);
        assert!(!held.control);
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
