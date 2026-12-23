//! The permission sheet takes no press until it has stood still: a second quick tap where the
//! keyboard's Return was, or an Enter held from the key field, is not permission.

use std::time::Duration;

use super::*;

const PHONE: (f32, f32) = (390., 844.);
/// Long enough to be sure the sheet has settled, and not long enough to be a long press.
const SETTLE: Duration = Duration::from_millis(600);
const SOON: Duration = Duration::from_millis(300);

/// A phone with the sheet just opened, its arrival already played out.
fn sheet_up(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    crate::design::motion::freeze(Some(Duration::from_secs(1)));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, PHONE);
    ready_remote(&ws, cx);
    draw(cx, &ws, PHONE);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    (ws, cx)
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> gpui::Point<gpui::Pixels> {
    cx.debug_bounds(name).expect(name).center()
}

fn touch(cx: &mut VisualTestContext, phase: gpui::TouchPhase, position: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

fn tap(cx: &mut VisualTestContext, ws: &Entity<Workspace>, position: gpui::Point<gpui::Pixels>) {
    touch(cx, gpui::TouchPhase::Started, position);
    touch(cx, gpui::TouchPhase::Ended, position);
    draw(cx, ws, PHONE);
}

fn enter(cx: &mut VisualTestContext, is_held: bool) {
    let keystroke = Keystroke::parse("enter").expect("a keystroke");
    cx.simulate_event(KeyDownEvent {
        keystroke,
        is_held,
        prefer_character_input: false,
    });
}

fn release(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let keystroke = Keystroke::parse("enter").expect("a keystroke");
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx, ws, PHONE);
}

/// The sheet is still up and nobody has answered it either way.
fn unanswered(cx: &mut VisualTestContext, ws: &Entity<Workspace>, when: &str) {
    assert!(consent_open(ws, cx), "{when}: the sheet stays");
    let prefs = crate::settings::prefs().reader;
    assert!(!prefs.is_confirmed(), "{when}: no permission");
    assert!(!prefs.consent_declined, "{when}: not declined either");
}

fn permitted(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    assert!(!consent_open(ws, cx), "the sheet closed");
    assert!(crate::settings::prefs().reader.is_confirmed(), "permission");
}

#[gpui::test]
fn a_quick_tap_never_answers_the_permission_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = sheet_up(cx);
    let yes = at(cx, "consent-turn-on");
    tap(cx, &ws, yes);
    unanswered(cx, &ws, "a tap as it appears");
    let no = at(cx, "consent-not-now");
    tap(cx, &ws, no);
    unanswered(cx, &ws, "Not now as it appears");
    tap(cx, &ws, gpui::point(px(20.), px(20.)));
    unanswered(cx, &ws, "the scrim as it appears");
    crate::clock::advance(SETTLE);
    tap(cx, &ws, yes);
    permitted(cx, &ws);
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn a_press_that_began_before_the_sheet_settled_does_not_count(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = sheet_up(cx);
    let yes = at(cx, "consent-turn-on");
    crate::clock::advance(SOON);
    touch(cx, gpui::TouchPhase::Started, yes);
    crate::clock::advance(SOON);
    touch(cx, gpui::TouchPhase::Ended, yes);
    draw(cx, &ws, PHONE);
    unanswered(cx, &ws, "a finger down too soon, lifted later");
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn a_mouse_button_held_from_before_does_not_count(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = sheet_up(cx);
    let yes = at(cx, "consent-turn-on");
    cx.simulate_mouse_down(yes, gpui::MouseButton::Left, gpui::Modifiers::none());
    crate::clock::advance(SETTLE);
    cx.simulate_mouse_up(yes, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, PHONE);
    unanswered(cx, &ws, "pressed too soon, released later");
    cx.simulate_click(yes, gpui::Modifiers::none());
    draw(cx, &ws, PHONE);
    permitted(cx, &ws);
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn an_enter_held_or_repeated_never_presses_the_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = sheet_up(cx);
    cx.simulate_keystrokes("tab");
    draw(cx, &ws, PHONE);
    enter(cx, false);
    release(cx, &ws);
    unanswered(cx, &ws, "Enter as it appears");
    enter(cx, false);
    crate::clock::advance(SETTLE);
    release(cx, &ws);
    unanswered(cx, &ws, "Enter down too soon, up later");
    enter(cx, true);
    release(cx, &ws);
    unanswered(cx, &ws, "a repeat of a held Enter");
    enter(cx, false);
    release(cx, &ws);
    permitted(cx, &ws);
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn a_sheet_that_moves_starts_the_wait_again(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = sheet_up(cx);
    crate::clock::advance(SETTLE);
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        bottom: 58.,
        ..Default::default()
    });
    draw(cx, &ws, PHONE);
    let yes = at(cx, "consent-turn-on");
    tap(cx, &ws, yes);
    unanswered(cx, &ws, "a tap right after it moved");
    crate::clock::advance(SETTLE);
    tap(cx, &ws, yes);
    permitted(cx, &ws);
    crate::delu_mobile::clear_safe();
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn opening_the_permission_sheet_closes_the_keyboard(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, PHONE);
    ready_remote(&ws, cx);
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, PHONE);
    let before = ws.read_with(cx, |w, _| w.mobile.keyboard_hides);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.keyboard_hides),
        before + 1,
        "once, as the sheet opens"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}
