//! Long press, handles, lift/swipe and word selection at wraps.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    HOME_CASES, WRAP_LINE, block_with_text, body_text, caret_point, clear_selection, draw,
    drawer_swipe, glyph_map, home_note, note_markdown, open_files, open_with_text,
    painted_glyphs_at, phone_jitter_setup, phone_long_press_title_word, phone_long_press_word,
    phone_selection, phone_touch, plain_frame, quotes_of, scroll_top, select_text, select_words,
    selected_text, text_block, text_blocks, text_drag_active, wrap_probe,
};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

/// The owner's phone recording: a held touch carries "with Ines started as a mistake" from the
/// second paragraph, past two other paragraphs, into the last one. The run must stay one piece
/// under the finger at every slot, with motion playing as it does on the phone (not Off).
/// Y1: on a phone, holding a finger on plain text selects the word under it and raises the
/// selection's handles and bar. The gesture is a raw touch, so GPUI's recognizer supplies the
/// press/hold, not a synthesized `LongPressEvent`.
#[gpui::test]
fn phone_long_press_on_plain_text_selects_the_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    // The layer reads the geometry the editor painted, so its handles arrive one frame later.
    draw(cx, &ws, (390., 844.));
    let (selected, dragging) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.text_drag_active())
    });
    assert_eq!(selected, "two", "the word under the finger is selected");
    assert!(!dragging, "a press on unselected text does not carry it");
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    // Lifting the finger keeps the word selected (the claimed long press is not a tap).
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()),
        "two",
        "the word stays selected after the finger lifts"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Android extends a word selection a whole word at a time as the finger moves.
#[gpui::test]
fn phone_long_press_then_move_extends_by_words(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    let far = caret_point(&ws, cx, block, 16) + point(px(2.), px(6.));
    let near = caret_point(&ws, cx, block, 10) + point(px(2.), px(6.));
    let touch = |phase, position| gpui::TouchEvent {
        id: gpui::TouchId(4),
        phase,
        position,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started, press));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, far));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(
        selected, "two three four",
        "the finger extends by whole words"
    );
    cx.simulate_event(touch(gpui::TouchPhase::Moved, near));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three", "moving back gives a whole word back");
    cx.simulate_event(touch(gpui::TouchPhase::Ended, near));
    draw(cx, &ws, (390., 844.));
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Links, checkboxes and code blocks hold text too: a long press selects a word in each, and
/// none of them opens a link, ticks the box, or starts a text drag on the phone.
#[gpui::test]
fn phone_long_press_selects_words_in_links_todos_and_code(cx: &mut TestAppContext) {
    for (kind, note) in [
        ("link", "# N\n\n[one two three](https://example.com)\n"),
        ("checkbox", "# N\n\n- [ ] one two three\n"),
        ("code", "# N\n\n```rust\none two three\n```\n"),
    ] {
        let (selected, dragging) = phone_long_press_word(cx, note, 5);
        assert_eq!(selected, "two", "{kind}: the word under the finger");
        assert!(!dragging, "{kind}: no text drag");
    }
}

/// B2: the last pixel of a word is still on that word, at the end of the text as anywhere else.
#[gpui::test]
fn phone_long_press_at_a_title_word_end_selects_the_word(cx: &mut TestAppContext) {
    assert_eq!(
        phone_long_press_title_word(cx),
        "Parking",
        "the word ending under the finger is selected"
    );
}

/// The same boundary inside a body paragraph selects the word to the left.
#[gpui::test]
fn phone_long_press_at_a_body_word_end_selects_the_word_to_the_left(cx: &mut TestAppContext) {
    let (selected, _) = phone_long_press_word(cx, "# Untitled\n\nalpha beta gamma delta\n", 10);
    assert_eq!(selected, "beta", "the word to the left is selected");
}

/// B2: the fresh one-line note from the phone report, with the IME still up.
#[gpui::test]
fn phone_long_press_in_a_one_line_note_with_the_keyboard_up_selects_the_word(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Untitled\n\nalpha beta gamma delta\n");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 8) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(11),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    crate::delu_mobile::set_keyboard(0.);
    assert_eq!(selected, "beta", "the word under the finger is selected");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The same press-and-hold on a selection still lifts it, so word selection does not take over
/// the text drag that the phone already has.
#[gpui::test]
fn phone_long_press_on_a_selection_still_starts_the_drag(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len - 3) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the selection lifted");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    assert_ne!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the held run moved"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// X4/F8: a held run is its own selection indication; the touch handles and
/// bar hide while it moves.
#[gpui::test]
fn phone_held_text_drag_hides_the_selection_handles(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    assert!(text_drag_active(&ws, cx), "the long press lifts the run");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the start handle hides while the run moves"
    );
    assert!(
        cx.debug_bounds("he").is_none(),
        "the end handle hides while the run moves"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(4),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 3 of the phone QA: the two handles are the selection's ends, so dragging one moves that
/// knob with the finger and both sit on the selection after the release.
#[gpui::test]
fn phone_handles_follow_a_handle_drag_and_stay_after_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five six seven eight nine ten\n",
    );
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let text = "one two three four five six seven eight nine ten";
    let four = text.find("four").expect("four") + 2;
    let ten = text.len();
    // A real long press on "four" selects it (the handles appear).
    let press = caret_point(&ws, cx, block, four) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let knob = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
    };
    let hs_before = knob(cx, "hs");
    let he_before = knob(cx, "he");
    // The end knob is dragged to "ten": its aim is the knob's height above the finger.
    let target_line = caret_point(&ws, cx, block, ten);
    let target = point(target_line.x, target_line.y + px(24.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Started,
        position: he_before,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert!(
        selected.ends_with("ten"),
        "the handle drag reached ten: {selected:?}"
    );
    let head = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .ordered()
            .1
    });
    let line_height = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache
            .borrow()
            .get(&head.block)
            .expect("the line")
            .line_height
    });
    let expected_end =
        caret_point(&ws, cx, block, head.offset) + point(px(0.), px(f32::from(line_height) + 8.));
    let he_held = knob(cx, "he");
    assert!(
        (f32::from(he_held.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_held.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the selection while held: knob={he_held:?} end={expected_end:?} selected={selected:?}"
    );
    assert_eq!(knob(cx, "hs"), hs_before, "the start knob stays at four");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let he_after = knob(cx, "he");
    assert!(
        (f32::from(he_after.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_after.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob stays on the selection after the release: knob={he_after:?} end={expected_end:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 3 of the phone QA (020/021): a word selection is extended with the finger still down.
/// The knobs are the selection's ends, so they move with it — while held and after the release.
#[gpui::test]
fn phone_knobs_follow_a_long_press_extend_and_stay_after_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let body = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november tango uniform victor whiskey";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{body}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let golf = body.find("golf").expect("golf") + 2;
    let tango = body.find("tango").expect("tango") + 3;
    let press = caret_point(&ws, cx, block, golf) + point(px(1.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let knob = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
    };
    let hs_before = knob(cx, "hs");
    let he_before = knob(cx, "he");
    let target_line = caret_point(&ws, cx, block, tango);
    let target = point(target_line.x, target_line.y + px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    // A plain frame: the app's own loop draws only what was told it changed. A resize would
    // refresh the window and hide a layer that was never told its selection moved.
    plain_frame(cx);
    let (selected, head) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.core.ordered().1.offset)
    });
    assert!(
        selected.contains("tango"),
        "the held finger extended the selection: {selected:?}"
    );
    let lh = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache.borrow().get(&block).expect("the line").line_height
    });
    let expected_end = caret_point(&ws, cx, block, head) + point(px(0.), px(f32::from(lh) + 8.));
    let he_held = knob(cx, "he");
    assert!(
        (f32::from(he_held.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_held.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the extended selection while held: knob={he_held:?} end={expected_end:?} selected={selected:?}"
    );
    assert_eq!(knob(cx, "hs"), hs_before, "the start knob stays at golf");
    assert_ne!(he_before, he_held, "the end knob left golf");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let he_after = knob(cx, "he");
    assert!(
        (f32::from(he_after.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_after.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob stays on the selection after the release: knob={he_after:?} end={expected_end:?}"
    );
    // The finger crosses the anchor: the knobs swap ends with the selection's order.
    ws.update(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").clone();
        e.update(cx, |e, cx| e.touch_collapse(cx));
    });
    cx.run_until_parked();
    let charlie = body.find("charlie").expect("charlie") + 2;
    let press = caret_point(&ws, cx, block, golf) + point(px(1.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    let target_line = caret_point(&ws, cx, block, charlie);
    let target = point(target_line.x, target_line.y + px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let (a, b) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (a, b) = e.core.ordered();
        (a.offset, b.offset)
    });
    assert!(a < golf, "the selection crossed the anchor: {a}..{b}");
    let expected_start = caret_point(&ws, cx, block, a) + point(px(0.), px(8.) * -1.);
    let expected_end = caret_point(&ws, cx, block, b) + point(px(0.), px(f32::from(lh) + 8.0));
    let hs_cross = knob(cx, "hs");
    let he_cross = knob(cx, "he");
    assert!(
        (f32::from(hs_cross.x) - f32::from(expected_start.x)).abs() <= 2.
            && (f32::from(hs_cross.y) - f32::from(expected_start.y)).abs() <= 2.,
        "the start knob follows the crossed selection: knob={hs_cross:?} start={expected_start:?}"
    );
    assert!(
        (f32::from(he_cross.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_cross.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the crossed selection: knob={he_cross:?} end={expected_end:?}"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let hs_after = knob(cx, "hs");
    assert!(
        (f32::from(hs_after.x) - f32::from(expected_start.x)).abs() <= 2.
            && (f32::from(hs_after.y) - f32::from(expected_start.y)).abs() <= 2.,
        "the crossed knobs stay after the release: knob={hs_after:?} start={expected_start:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 2 of the phone QA: a finger that goes down on the selected text and stays still lifts the
/// run at the long press, even inside a handle's 44 px square; one that moves first drags the
/// handle. The knob itself, or the square off the glyphs, is always the handle. Golf and a
/// two-letter word at the start, middle and end of a line, at 1x and 2.75x, by real touches.
#[gpui::test]
fn phone_a_still_finger_on_selected_text_lifts_it_inside_a_handle_square(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let lines = [
        ("golf", "golf alpha bravo charlie delta"),
        ("golf", "alpha bravo golf charlie delta"),
        ("golf", "alpha bravo charlie delta golf"),
        ("to", "to alpha bravo charlie delta"),
        ("to", "alpha bravo to charlie delta"),
        ("to", "alpha bravo charlie delta to"),
    ];
    for scale in [1.0f32, 2.75] {
        let note = format!(
            "# N\n\n{}\n",
            lines
                .iter()
                .map(|(_, line)| *line)
                .collect::<Vec<_>>()
                .join("\n\n")
        );
        let (ws, cx) = open_files(cx, &[(format!("word-{scale}"), note)]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let selected_text = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .core
                    .selected_text()
            })
        };
        let touch = |cx: &mut VisualTestContext,
                     id: u64,
                     phase: gpui::TouchPhase,
                     position: gpui::Point<gpui::Pixels>| {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(id),
                phase,
                position,
                predicted_position: None,
                force: None,
            });
        };
        let knob = |cx: &mut VisualTestContext, id: &'static str| {
            let b = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} is drawn"));
            point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
        };
        let mut id = 0u64;
        // A fresh selection for each gesture (setup only: the gestures themselves are touches).
        let collapse = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.update(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").clone();
                e.update(cx, |e, cx| e.touch_collapse(cx));
            });
            cx.run_until_parked();
        };
        for (word, line) in lines {
            let block = block_with_text(&ws, cx, line);
            let at = line.find(word).expect("the word");
            let press = caret_point(&ws, cx, block, at + word.len() / 2) + point(px(1.), px(6.));
            let select = |cx: &mut VisualTestContext, id: u64| {
                touch(cx, id, gpui::TouchPhase::Started, press);
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(600));
                cx.run_until_parked();
                cx.simulate_event(gpui::TouchEvent {
                    id: gpui::TouchId(id),
                    phase: gpui::TouchPhase::Ended,
                    position: press,
                    predicted_position: None,
                    force: None,
                });
                draw(cx, &ws, (390., 844.));
            };
            // The word is selected: its handles are around it, their squares on the glyphs.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            assert_eq!(selected_text(&ws, cx), word, "{scale} {line:?}: selected");
            // A still finger on the text inside the square is the lift's, after the delay.
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                text_drag_active(&ws, cx),
                "{scale} {line:?}: a still finger lifts inside the square"
            );
            assert!(
                cx.debug_bounds("hs").is_none() && cx.debug_bounds("he").is_none(),
                "{scale} {line:?}: a lifted run hides the handles"
            );
            touch(cx, id, gpui::TouchPhase::Ended, press);
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: the drop ends it"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                line,
                "{scale} {line:?}: a still press and release changes nothing"
            );
            // Moving before the delay is the handle's: the selection changes, nothing lifts.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let later = caret_point(&ws, cx, block, at + word.len() + 3) + point(px(1.), px(6.));
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, press);
            touch(cx, id, gpui::TouchPhase::Moved, later);
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger that moves first never lifts"
            );
            assert_ne!(
                selected_text(&ws, cx),
                word,
                "{scale} {line:?}: the move dragged a handle"
            );
            touch(cx, id, gpui::TouchPhase::Ended, later);
            draw(cx, &ws, (390., 844.));
            // The knob itself is the handle, however long it is held.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let knob_centre = knob(cx, "he");
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, knob_centre);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(700));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger on the knob never lifts"
            );
            touch(cx, id, gpui::TouchPhase::Ended, knob_centre);
            draw(cx, &ws, (390., 844.));
            // Inside the square but off the glyphs is the handle too.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let off = knob(cx, "hs") + point(px(-18.), px(0.));
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, off);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(700));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger in the square off the text never lifts"
            );
            touch(cx, id, gpui::TouchPhase::Ended, off);
            draw(cx, &ws, (390., 844.));
        }
        // Both handles of the two-letter word still drag: the selection's start and end move.
        let line = "alpha bravo to charlie delta";
        let block = block_with_text(&ws, cx, line);
        let at = line.find("to").expect("to");
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        for (id_base, edge) in [(90u64, "hs"), (96, "he")] {
            collapse(&ws, cx);
            let press2 = press;
            touch(cx, id_base, gpui::TouchPhase::Started, press2);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(id_base),
                phase: gpui::TouchPhase::Ended,
                position: press2,
                predicted_position: None,
                force: None,
            });
            draw(cx, &ws, (390., 844.));
            assert_eq!(selected_text(&ws, cx), "to", "{scale}: to is selected");
            let start = knob(cx, edge);
            let line_top = caret_point(&ws, cx, block, at);
            let (x, by) = if edge == "hs" {
                (caret_point(&ws, cx, block, at - 3).x, px(-24.))
            } else {
                (caret_point(&ws, cx, block, at + 4).x, px(24.))
            };
            let target = point(x, line_top.y + by);
            touch(cx, id_base + 1, gpui::TouchPhase::Started, start);
            touch(cx, id_base + 1, gpui::TouchPhase::Moved, target);
            draw(cx, &ws, (390., 844.));
            let (a, b) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let (a, b) = e.core.ordered();
                (a.offset, b.offset)
            });
            assert!(
                (a < at || b > at + 2),
                "{scale}: the {edge} handle drags on a short word: {a}..{b} at {at}"
            );
            touch(cx, id_base + 1, gpui::TouchPhase::Ended, target);
            draw(cx, &ws, (390., 844.));
        }
        // The deferred lift is a whole drag: the same still finger moves the run and drops it.
        collapse(&ws, cx);
        let line = "alpha bravo to charlie delta";
        let block = block_with_text(&ws, cx, line);
        let at = line.find("to").expect("to");
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        // A long press selects the word first (its handles are then around it).
        touch(cx, 121, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        touch(cx, 121, gpui::TouchPhase::Ended, press);
        draw(cx, &ws, (390., 844.));
        assert_eq!(selected_text(&ws, cx), "to", "{scale}: to is selected");
        // A second still finger inside its handle square lifts it.
        touch(cx, 120, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: the still finger on the square lifted the run"
        );
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        touch(cx, 120, gpui::TouchPhase::Moved, end);
        draw(cx, &ws, (390., 844.));
        touch(cx, 120, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            body_text(&ws, cx, block),
            "alpha bravo charlie delta to",
            "{scale}: the deferred lift dropped the run where the finger went"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The drawer's edge passes the finger's start point: the old `on_scroll` listener lost the
/// gesture to a fresh hit test, so the drag was never released and the scrim held every tap.
#[gpui::test]
fn phone_a_swipe_whose_edge_passes_the_finger_still_settles(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );

    // 300 → 100 in a 320 px drawer: its edge crosses the finger's start at p≈0.94.
    drawer_swipe(cx, 91, 300., 100., 500., std::time::Duration::ZERO);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the fast left flick closes it");
        assert_eq!(w.mobile.drawer_flow.p(), 0., "it lands fully closed");
        assert!(
            !w.mobile.drawer_flow.has_drag(),
            "the release was delivered"
        );
    });
    assert!(
        cx.debug_bounds("mobile-drawer").is_none(),
        "the drawer is gone"
    );
    assert_eq!(body_text(&ws, cx, block), before, "the note is intact");

    // Taps work again after the settle.
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer), "it reopens");
    let drawer_bounds = cx.debug_bounds("mobile-drawer").expect("the drawer");
    cx.simulate_click(
        point(
            drawer_bounds.right() + px(20.),
            drawer_bounds.top() + px(20.),
        ),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a tap outside closes it"
    );

    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The owner's phone case: a finger is never still. 1–3 px of jitter in both axes during the
/// 500 ms must not take the handle; the lift comes, the selection never moved, and the run then
/// moves as it does after any long press.
#[gpui::test]
fn phone_jitter_inside_the_slop_still_lifts_and_leaves_the_selection_alone(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 301, gpui::TouchPhase::Started, press);
        let jitter = [
            (2., 0.),
            (1., 3.),
            (3., 1.),
            (-2., 2.),
            (2., -1.),
            (1., 1.),
            (-1., -2.),
            (2., 2.),
        ];
        for (dx, dy) in jitter {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
            phone_touch(
                cx,
                301,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
            assert!(
                !text_drag_active(&ws, cx),
                "{scale}: jitter does not lift before the delay"
            );
            assert_eq!(
                phone_selection(&ws, cx),
                before,
                "{scale}: jitter inside the slop never moved the selection"
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: the lift comes through the jitter"
        );
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: the lift never moved the selection"
        );
        // The lifted run follows the finger, as after any long press.
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        phone_touch(cx, 301, gpui::TouchPhase::Moved, end);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, 301, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_ne!(
            body_text(&ws, cx, block),
            line,
            "{scale}: the deferred lift is a whole drag"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A slow drift that stays under the slop is still a still finger: the lift comes.
#[gpui::test]
fn phone_a_drift_under_the_slop_still_lifts(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 310, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        phone_touch(
            cx,
            310,
            gpui::TouchPhase::Moved,
            press + point(px(5.), px(4.)),
        );
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: a sub-slop drift never moved the selection"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: a drift under 8 px still lifts"
        );
        phone_touch(cx, 310, gpui::TouchPhase::Ended, press);
        draw(cx, &ws, (390., 844.));
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Past the slop the handle takes over from where the finger is, and the lift never happens.
#[gpui::test]
fn phone_a_move_past_the_slop_drags_the_handle_and_no_lift_follows(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let at = line.find("golf").expect("golf");
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        let far = caret_point(&ws, cx, block, at + 6) + point(px(1.), px(6.));
        phone_touch(cx, 320, gpui::TouchPhase::Started, press);
        phone_touch(cx, 320, gpui::TouchPhase::Moved, far);
        draw(cx, &ws, (390., 844.));
        assert!(
            !text_drag_active(&ws, cx),
            "{scale}: past the slop the handle has the press"
        );
        assert_ne!(
            ws.read_with(cx, |w, cx| w
                .editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .selected_text()),
            "golf",
            "{scale}: the handle drag moved the selection"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(700));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            !text_drag_active(&ws, cx),
            "{scale}: no lift comes after the handle took over"
        );
        phone_touch(cx, 320, gpui::TouchPhase::Ended, far);
        draw(cx, &ws, (390., 844.));
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Jitter and a release before the delay: the handle never moved and nothing was edited.
#[gpui::test]
fn phone_jitter_and_release_before_the_delay_changes_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 330, gpui::TouchPhase::Started, press);
        for (dx, dy) in [(2., 1.), (-1., 2.), (3., -1.)] {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            phone_touch(
                cx,
                330,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        phone_touch(cx, 330, gpui::TouchPhase::Ended, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(!text_drag_active(&ws, cx), "{scale}: no late lift");
        assert_eq!(body_text(&ws, cx, block), line, "{scale}: no edit");
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: the selection did not move"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Back during a jittered lift: no edit when the finger moves and lifts, and the next press still
/// selects a word.
#[gpui::test]
fn phone_back_during_a_jittered_lift_leaves_no_edit_and_the_next_press_works(
    cx: &mut TestAppContext,
) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        phone_touch(cx, 340, gpui::TouchPhase::Started, press);
        for (dx, dy) in [(2., 1.), (-2., 2.), (1., -2.)] {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            phone_touch(
                cx,
                340,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(text_drag_active(&ws, cx), "{scale}: the lift is up");
        ws.update_in(cx, |w, window, cx| {
            w.nav = Default::default();
            w.nav_here(cx);
            w.android_back(window, cx);
            assert_eq!(w.view, View::Doc, "Back cancels the run, not the note");
        });
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        phone_touch(cx, 340, gpui::TouchPhase::Moved, end);
        phone_touch(cx, 340, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            body_text(&ws, cx, block),
            line,
            "{scale}: the release after Back made no edit"
        );
        // The next press still selects a word.
        ws.update(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").clone();
            e.update(cx, |e, cx| e.touch_collapse(cx));
        });
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        let charlie = caret_point(&ws, cx, block, line.find("charlie").expect("charlie") + 2)
            + point(px(1.), px(6.));
        phone_touch(cx, 341, gpui::TouchPhase::Started, charlie);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        phone_touch(cx, 341, gpui::TouchPhase::Ended, charlie);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            ws.read_with(cx, |w, cx| w
                .editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .selected_text()),
            "charlie",
            "{scale}: the next press selects its word"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A second finger or a cancelled touch while the lift is armed: the timer never lifts late.
#[gpui::test]
fn phone_a_second_finger_or_cancel_while_the_lift_is_armed_never_lifts(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        for cancel in [false, true] {
            let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
            let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
                + point(px(1.), px(6.));
            phone_touch(cx, 350, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(80));
            phone_touch(
                cx,
                350,
                gpui::TouchPhase::Moved,
                press + point(px(2.), px(1.)),
            );
            if cancel {
                phone_touch(cx, 350, gpui::TouchPhase::Cancelled, press);
            } else {
                // A second finger: the recognizer cancels the first touch's drag for the pinch.
                phone_touch(
                    cx,
                    351,
                    gpui::TouchPhase::Started,
                    press + point(px(90.), px(60.)),
                );
            }
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} cancel={cancel}: no late lift"
            );
            assert_eq!(body_text(&ws, cx, block), line, "no edit");
            phone_touch(cx, 350, gpui::TouchPhase::Ended, press);
            if !cancel {
                phone_touch(
                    cx,
                    351,
                    gpui::TouchPhase::Ended,
                    press + point(px(90.), px(60.)),
                );
            }
            draw(cx, &ws, (390., 844.));
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Lift a selected run with a real touch long press, jitter it inside the slop and release at
/// home: the text, the selection and the undo history are exactly as before, and every held
/// frame is the original paragraph's glyphs. At 390 (1x and 2.75x); all motion levels for the
/// first case.
#[gpui::test]
fn phone_home_lift_with_jitter_changes_nothing(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let layouts = [(390.0f32, 1.0f32), (390., 2.75)];
    for (width, scale) in layouts {
        let (ws, cx) = open_files(cx, &[(format!("home-{scale}"), home_note())]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (width, 844.));
        let cases: [(&str, &str, Level); 9] = [
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Off),
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Gentle),
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Playful),
            (HOME_CASES[1].0, HOME_CASES[1].1, Level::Off),
            (HOME_CASES[2].0, HOME_CASES[2].1, Level::Off),
            (HOME_CASES[3].0, HOME_CASES[3].1, Level::Off),
            (HOME_CASES[4].0, HOME_CASES[4].1, Level::Off),
            (HOME_CASES[5].0, HOME_CASES[5].1, Level::Off),
            (HOME_CASES[6].0, HOME_CASES[6].1, Level::Off),
        ];
        for (i, (needle, run, level)) in cases.iter().enumerate() {
            motion::set_test_level(Some(*level));
            draw(cx, &ws, (width, 844.));
            let block = block_with_text(&ws, cx, needle);
            let line = body_text(&ws, cx, block);
            let at = line
                .find(run)
                .unwrap_or_else(|| panic!("case {i}: {run:?}"));
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (width, 844.));
            let before = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.)));
            let sel = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                (e.core.sel.anchor, e.core.sel.head)
            });
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            phone_touch(cx, 700 + i as u64, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (width, 844.));
            assert!(
                text_drag_active(&ws, cx),
                "case {i} {run:?}: the long press lifts"
            );
            ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                assert_eq!(
                    e.text_drag_preview_home_debug(),
                    Some(true),
                    "case {i} {run:?}: the run's own place is home"
                );
                assert_eq!(
                    e.text_drag_target_debug(),
                    None,
                    "case {i}: home is not a move"
                );
            });
            // A real finger is never still: jitter inside the slop stays home.
            for (dx, dy) in [(2., 1.), (-1., 2.), (2., -2.), (1., 1.)] {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(40));
                phone_touch(
                    cx,
                    700 + i as u64,
                    gpui::TouchPhase::Moved,
                    press + point(px(dx), px(dy)),
                );
            }
            draw(cx, &ws, (width, 844.));
            assert_eq!(
                glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.))),
                before,
                "case {i} {run:?}: every held frame is the original paragraph by glyph"
            );
            phone_touch(
                cx,
                700 + i as u64,
                gpui::TouchPhase::Ended,
                press + point(px(1.), px(1.)),
            );
            draw(cx, &ws, (width, 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "case {i}: the drop ends the drag"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                line,
                "case {i} {run:?}: a release at home edits nothing"
            );
            ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                assert_eq!(
                    (e.core.sel.anchor, e.core.sel.head),
                    sel,
                    "case {i} {run:?}: the selection is as before"
                );
            });
            let undone = ws.update(cx, |w, cx| {
                let ed = w.editor.clone().expect("the note is open");
                ed.update(cx, |e, _| e.core.undo())
            });
            assert!(!undone, "case {i} {run:?}: home left no undo step");
            assert_eq!(
                glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.))),
                before,
                "case {i}: nothing moved"
            );
        }
        motion::set_test_level(None);
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A mouse lift with a sub-slop move is home too: the run is held at its own place and the
/// release edits nothing. At 1440 and 390 (1x and 2.75x).
#[gpui::test]
fn mouse_home_lift_with_a_sub_slop_move_changes_nothing(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    for (width, scale) in [(1440.0f32, 1.0f32), (390., 1.0), (390., 2.75)] {
        let (ws, cx) = open_files(cx, &[(format!("home-mouse-{scale}"), home_note())]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (width, 900.));
        let block = block_with_text(&ws, cx, HOME_CASES[1].0);
        let line = body_text(&ws, cx, block);
        let at = line.find("golf").expect("golf");
        select_text(&ws, cx, block, at, at + 4);
        draw(cx, &ws, (width, 900.));
        let before = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.)));
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        // Past ARM_PX, inside the shared 8 px home slop: the lift is home.
        cx.simulate_mouse_move(
            press + point(px(5.), px(2.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        assert!(text_drag_active(&ws, cx), "{scale}: the mouse lift is out");
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            assert_eq!(
                e.text_drag_preview_home_debug(),
                Some(true),
                "{scale}: a sub-slop move lifts at home"
            );
            assert_eq!(
                e.text_drag_target_debug(),
                None,
                "{scale}: home is not a move"
            );
            assert_eq!(
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, t, _)| t.plain_text()),
                Some(line.clone()),
                "{scale}: the held paragraph is the document's own"
            );
        });
        assert_eq!(
            glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.))),
            before,
            "{scale}: the held frame is the original by glyph"
        );
        cx.simulate_mouse_up(
            press + point(px(5.), px(2.)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            line,
            "{scale}: a release at home edits nothing"
        );
        let undone = ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, _| e.core.undo())
        });
        assert!(!undone, "{scale}: home left no undo step");
    }
    crate::design::motion::set_test_level(None);
}

/// Out to a real slot and back home, release: no change and no undo step. Then the same drag to
/// that real slot moves the run, and one undo restores the paragraph.
#[gpui::test]
fn mouse_drag_out_and_back_home_edits_nothing_then_a_real_slot_undoes_once(
    cx: &mut TestAppContext,
) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let line = body_text(&ws, cx, block);
    let two = line.find("two").expect("two");
    let five = line.find("five").expect("five");
    let select_run = |cx: &mut VisualTestContext| {
        select_text(&ws, cx, block, two, two + 3);
        draw(cx, &ws, (1200., 800.));
    };
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    let out = caret_point(&ws, cx, block, five) + point(px(1.), px(6.));
    // Out to a real slot and back to the press point: home, and the release edits nothing.
    select_run(cx);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug()),
        Some(false),
        "the far slot is a real one"
    );
    cx.simulate_mouse_move(
        press,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug()),
        Some(true),
        "back at the press point is home"
    );
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "out and back edits nothing"
    );
    let undone = ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(!undone, "out and back left no undo step");
    // The same drag to the real slot moves the run, and one undo restores it.
    select_run(cx);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(out, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_ne!(
        body_text(&ws, cx, block),
        line,
        "the real slot moved the run"
    );
    let undone = ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(undone, "one undo step restores the move");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "undo restored the paragraph"
    );
    crate::design::motion::set_test_level(None);
}

/// A long press at a wrapped line's end: the word under the finger on the finger's own row.
/// Left half, right half and the space after it, at 390 in both scales. The right half and the
/// space used to select the next row's first word.
#[gpui::test]
fn phone_long_press_at_a_wrap_selects_the_line_end_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for (n, scale) in [(1u64, 1.0f32), (2, 2.75)] {
        let (ws, cx) = open_files(
            cx,
            &[(
                format!("wrap-press-{scale}"),
                format!("# N\n\n{WRAP_LINE}\n"),
            )],
        );
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let (block, _) = text_block(&ws, cx);
        let p = wrap_probe(&ws, cx, block);
        for (i, (which, at)) in [("left", p.left), ("right", p.right), ("space", p.space)]
            .into_iter()
            .enumerate()
        {
            clear_selection(&ws, cx, block);
            draw(cx, &ws, (390., 844.));
            phone_touch(cx, n * 10 + i as u64, gpui::TouchPhase::Started, at);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert_eq!(
                selected_text(&ws, cx),
                p.word,
                "scale {scale} {which} half: the line-end word is selected, not the next row's"
            );
            phone_touch(cx, n * 10 + i as u64, gpui::TouchPhase::Ended, at);
            draw(cx, &ws, (390., 844.));
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The same rule for the desktop's double click, which shares the point-to-word code.
#[gpui::test]
fn mouse_double_click_at_a_wrap_selects_the_line_end_word(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{WRAP_LINE}\n"));
    draw(cx, &ws, (1440., 900.));
    let (block, _) = text_block(&ws, cx);
    let p = wrap_probe(&ws, cx, block);
    for (i, (which, at)) in [("left", p.left), ("right", p.right), ("space", p.space)]
        .into_iter()
        .enumerate()
    {
        clear_selection(&ws, cx, block);
        draw(cx, &ws, (1440., 900.));
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count: 2,
            first_mouse: i == 0,
        });
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            selected_text(&ws, cx),
            p.word,
            "{which} half: the double click selects the line-end word"
        );
    }
}

/// The tap caret at a wrap stays on the finger's row: the caret is stored at the row's end and
/// flagged so the editor draws it there, not at the next row's start.
#[gpui::test]
fn a_tap_at_a_wrap_puts_the_caret_at_the_row_end(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{WRAP_LINE}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let p = wrap_probe(&ws, cx, block);
    // A tap on the word's right half lands at the word's end, on the finger's row.
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: p.right,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: true,
    });
    draw(cx, &ws, (390., 844.));
    let head = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .sel
            .head
            .offset
    });
    assert!(
        head < p.row_end,
        "the right half's caret stays on the row: {head} < {}",
        p.row_end
    );
    // A tap at the row's end keeps the caret on the finger's row: stored at the row end and
    // drawn there (the flag), not at the next row's start.
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: p.end,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    draw(cx, &ws, (390., 844.));
    let (head, row_end) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.sel.head, e.caret_row_end_debug())
    });
    assert!(ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core.sel.is_collapsed()
    }));
    assert_eq!(head.offset, p.row_end, "the caret is at the row's end");
    assert_eq!(
        row_end,
        Some((block, p.row_end)),
        "the caret is drawn at the row's end"
    );
}

/// The drawer is over the note: the selection's bar and handles hide while it is open, a touch
/// over the drawer never reaches them, and closing gives them back with the selection.
#[gpui::test]
fn the_drawer_hides_the_selection_bar_and_handles_and_keeps_their_touches_out(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie delta\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 5);
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    let sel = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).core.sel
    });
    let he = cx.debug_bounds("he").expect("the end handle").center();
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    crate::clock::advance(std::time::Duration::from_millis(300));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the start handle hides under the drawer"
    );
    assert!(
        cx.debug_bounds("he").is_none(),
        "the end handle hides under the drawer"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_none(),
        "the selection bar hides under the drawer"
    );
    // A touch where the end handle was: the drawer's, never the selection's.
    phone_touch(cx, 71, gpui::TouchPhase::Started, he);
    phone_touch(cx, 71, gpui::TouchPhase::Moved, he + point(px(60.), px(0.)));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).core.sel
        }),
        sel,
        "the drawer's touch never reaches the handle"
    );
    assert!(
        !text_drag_active(&ws, cx),
        "no text drag starts under the drawer"
    );
    // Closing gives them back, with the selection.
    cx.simulate_click(point(px(350.), px(400.)), gpui::Modifiers::none());
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the scrim closes the drawer"
    );
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is back");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is back");
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "the selection bar is back"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).core.sel
        }),
        sel,
        "the selection survived the drawer"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A handle drag to the end of a wrapped row: the end knob sits at the selection's end (the
/// row's end the editor draws the caret at), not at the next row's start.
#[gpui::test]
fn a_handle_drag_to_a_wrap_leaves_the_end_knob_at_the_selections_end(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for (n, scale) in [(1u64, 1.0f32), (2, 2.75)] {
        let (ws, cx) = open_files(
            cx,
            &[(
                format!("wrap-knob-{scale}"),
                format!("# N\n\n{WRAP_LINE}\n"),
            )],
        );
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let (block, _) = text_block(&ws, cx);
        let p = wrap_probe(&ws, cx, block);
        select_text(&ws, cx, block, p.word_range.start, p.word_range.end);
        draw(cx, &ws, (390., 844.));
        let he = cx.debug_bounds("he").expect("the end handle").center();
        // The knob hangs below the caret; its aim is the caret line, so the finger goes 24 down.
        let target = p.row_point + point(px(0.), px(24.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Started, he);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Moved, target);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Ended, target);
        draw(cx, &ws, (390., 844.));
        let head = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .ordered()
                .1
                .offset
        });
        assert_eq!(
            head, p.row_end,
            "scale {scale}: the drag reached the row's end"
        );
        let he2 = cx.debug_bounds("he").expect("the end handle").center();
        let expected = p.row_point + point(px(0.), p.line_height + px(8.));
        assert!(
            (f32::from(he2.x) - f32::from(expected.x)).abs() <= 2.
                && (f32::from(he2.y) - f32::from(expected.y)).abs() <= 2.,
            "scale {scale}: the end knob is at the selection's end: knob={he2:?} expected={expected:?}"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The phone's selection bar is the design's five actions (Highlight · Note · Copy · Copy all ·
/// Aa), kept inside the window with the same margin on both sides; no action is left off screen
/// behind the right edge.
#[gpui::test]
fn the_phone_selection_bar_fits_the_window(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities keep copying the same parking quota, and nobody checks the numbers at all.\n",
    );
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("selection-bar")
        .expect("the selection bar is drawn on the phone");
    assert!(
        b.origin.x >= px(8.) - px(0.5) && b.right() <= px(390. - 8.) + px(0.5),
        "the bar keeps its 8 px margin on both sides: {b:?}"
    );
    assert!(
        b.origin.y >= px(47.) - px(0.5) && b.bottom() <= px(844. - 8.) + px(0.5),
        "the bar stays below the top bar and above the dock: {b:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The phone's closed bar is Highlight · Note · Copy · Copy all · Aa; Aa opens the format
/// group (Back, Cut, Paste, Bold, Italic, Link), Back returns, and Highlight on
/// the closed bar still highlights through the touch editor.
#[gpui::test]
fn the_phone_aa_opens_the_format_group_and_highlight_still_works(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities keep copying the same parking quota, and nobody checks the numbers at all.\n",
    );
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let aa = cx.debug_bounds("selbar-aa").expect("Aa on the closed bar");
    assert!(
        cx.debug_bounds("selbar-bold").is_none(),
        "no format keys while Aa is closed"
    );
    assert!(
        cx.debug_bounds("selbar-copy").is_some(),
        "Copy sits on the closed bar"
    );
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("selbar-bold").is_some(),
        "Aa reveals the format group"
    );
    assert!(
        cx.debug_bounds("selbar-highlight").is_none(),
        "the closed bar gives way to the group"
    );
    let back = cx.debug_bounds("selbar-back").expect("Back in the group");
    cx.simulate_click(back.center(), Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("selbar-highlight").is_some(),
        "Back returns to the closed bar"
    );
    let hl = cx
        .debug_bounds("selbar-highlight")
        .expect("Highlight on the closed bar");
    cx.simulate_click(hl.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let quoted: Vec<String> = quotes_of(&ws, cx).into_iter().map(|(_, q)| q).collect();
    assert_eq!(
        quoted,
        vec!["parking quota".to_owned()],
        "Highlight on the phone bar highlights the selection"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// F3 (android sweep): a touch long-press selection showed handles and the bar but no
/// `--sel` fill behind the glyphs (device pixel-verified, both themes). The selection
/// segments the editor paints must reach the touch selection.
#[gpui::test]
fn phone_touch_selection_paints_its_fill(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    // The finger is still down and the selection is live; its fill must paint this frame.
    crate::editor::text::deco_probe::start();
    draw(cx, &ws, (390., 844.));
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .any(|(id, k, r, _, _)| *id == block.0 && *k == "selection" && !r.is_empty()),
        "the touch selection paints its fill: {deco:?}"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A note of `n` one-line-ish paragraphs, for handle-drag autoscroll tests.
fn many_paras(n: usize) -> String {
    let mut t = String::from("# N\n\n");
    for i in 0..n {
        t.push_str(&format!("paragraph {i} has a few words to fill a line\n\n"));
    }
    t
}

fn knob_centre(cx: &mut VisualTestContext, id: &'static str) -> gpui::Point<gpui::Pixels> {
    let b = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is drawn"));
    point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
}

fn touch_ev(
    id: u64,
    phase: gpui::TouchPhase,
    position: gpui::Point<gpui::Pixels>,
) -> gpui::TouchEvent {
    gpui::TouchEvent {
        id: gpui::TouchId(id),
        phase,
        position,
        predicted_position: None,
        force: None,
    }
}

fn viewport_bottom(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui::Pixels {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .viewport_bounds()
            .bottom()
    })
}

fn viewport_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui::Pixels {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .viewport_bounds()
            .top()
    })
}

/// One frame, 16 ms on from the last: the app's clock moves a frame at a time, not by however long
/// the draws took. The autoscroll reads that clock, so a held finger scrolls the same distance in a
/// frame on any machine, and a test that waits for it waits a number of frames, not a number of
/// milliseconds.
fn tick(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    crate::clock::advance(std::time::Duration::from_millis(16));
    draw(cx, ws, (390., 844.));
}

/// Draws with the finger held still until `done` reads the selection, bounded so a broken
/// autoscroll fails the assert instead of hanging the test.
fn draw_until(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    done: impl Fn(&str) -> bool,
) -> bool {
    for _ in 0..160 {
        tick(cx, ws);
        if done(&selected_text(ws, cx)) {
            return true;
        }
    }
    false
}

/// A handle held at the bottom edge scrolls the page down and the selection keeps extending
/// under the still finger; lifting the finger stops both.
#[gpui::test]
fn a_handle_held_at_the_bottom_edge_scrolls_with_a_still_finger(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(60));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 9);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let he = knob_centre(cx, "he");
    let bottom = viewport_bottom(&ws, cx);
    let x = caret_point(&ws, cx, block, 0).x;
    let target = point(x, bottom - px(10.));
    let before = scroll_top(&ws, cx);
    cx.simulate_event(touch_ev(31, gpui::TouchPhase::Started, he));
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(31, gpui::TouchPhase::Moved, target));
    draw(cx, &ws, (390., 844.));
    // No more touch events: the finger rests at the edge and the page must keep scrolling.
    // (The aim already maps to the bottom visible row, so the selection reaching paragraph 2
    // is instant; the scroll delta over still-finger frames is the autoscroll proof.)
    let reached = draw_until(cx, &ws, |sel| sel.contains("paragraph 2 has"));
    for _ in 0..300 {
        if scroll_top(&ws, cx) - before > px(80.) {
            break;
        }
        tick(cx, &ws);
    }
    let scrolled = scroll_top(&ws, cx) - before;
    cx.simulate_event(touch_ev(31, gpui::TouchPhase::Ended, target));
    draw(cx, &ws, (390., 844.));
    let stopped_at = scroll_top(&ws, cx);
    let selected_at_stop = selected_text(&ws, cx);
    for _ in 0..8 {
        draw(cx, &ws, (390., 844.));
    }
    assert!(
        reached,
        "the selection extended past paragraph 2 under a still finger"
    );
    assert!(scrolled > px(40.), "the page scrolled down: {scrolled:?}");
    assert_eq!(
        scroll_top(&ws, cx),
        stopped_at,
        "lifting the finger stops the scrolling"
    );
    assert_eq!(
        selected_text(&ws, cx),
        selected_at_stop,
        "lifting the finger stops the extension"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The mirror at the top edge: the start handle held at the top scrolls up and the
/// selection grows upward under a still finger.
#[gpui::test]
fn a_handle_held_at_the_top_edge_scrolls_with_a_still_finger(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(24));
    draw(cx, &ws, (390., 844.));
    // To the end of the note, then select a word in its last paragraph.
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(100_000.));
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let before = scroll_top(&ws, cx);
    let (last_block, _) = *text_blocks(&ws, cx).last().expect("paragraphs");
    select_text(&ws, cx, last_block, 0, 9);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let hs = knob_centre(cx, "hs");
    let top = viewport_top(&ws, cx);
    let x = caret_point(&ws, cx, last_block, 0).x;
    let target = point(x, top + px(10.));
    cx.simulate_event(touch_ev(32, gpui::TouchPhase::Started, hs));
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(32, gpui::TouchPhase::Moved, target));
    draw(cx, &ws, (390., 844.));
    let reached = draw_until(cx, &ws, |sel| sel.contains("paragraph 22 has"));
    for _ in 0..300 {
        if before - scroll_top(&ws, cx) > px(80.) {
            break;
        }
        tick(cx, &ws);
    }
    let scrolled_up = before - scroll_top(&ws, cx);
    cx.simulate_event(touch_ev(32, gpui::TouchPhase::Ended, target));
    draw(cx, &ws, (390., 844.));
    assert!(
        reached,
        "the selection grew up into paragraph 22 under a still finger"
    );
    assert!(
        scrolled_up > px(30.),
        "the page scrolled up: {scrolled_up:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Held at the bottom edge long enough, the selection reaches the note's last word and then
/// everything stops, finger still down: no more scrolling, no more extending.
#[gpui::test]
fn a_handle_at_the_edge_stops_at_the_end_of_the_note(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(24));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 9);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let he = knob_centre(cx, "he");
    let bottom = viewport_bottom(&ws, cx);
    let x = caret_point(&ws, cx, block, 0).x;
    let target = point(x, bottom - px(10.));
    cx.simulate_event(touch_ev(33, gpui::TouchPhase::Started, he));
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(33, gpui::TouchPhase::Moved, target));
    draw(cx, &ws, (390., 844.));
    let last_text = "paragraph 23 has a few words to fill a line";
    let mut reached = false;
    for _ in 0..400 {
        tick(cx, &ws);
        if selected_text(&ws, cx).ends_with(last_text) {
            reached = true;
            break;
        }
    }
    // The selection reaches the end (clamped) before the page finishes scrolling to its
    // max; with the finger still at the edge both must then stand still.
    let mut at_end_scroll = scroll_top(&ws, cx);
    let mut still_for = 0;
    for _ in 0..400 {
        tick(cx, &ws);
        let now = scroll_top(&ws, cx);
        if now == at_end_scroll {
            still_for += 1;
            if still_for >= 15 {
                break;
            }
        } else {
            at_end_scroll = now;
            still_for = 0;
        }
    }
    let at_end_sel = selected_text(&ws, cx);
    // The finger is still at the edge: nothing may move any more.
    for _ in 0..12 {
        tick(cx, &ws);
    }
    cx.simulate_event(touch_ev(33, gpui::TouchPhase::Ended, target));
    draw(cx, &ws, (390., 844.));
    assert!(
        reached,
        "the selection reached the last paragraph's last word"
    );
    assert_eq!(
        scroll_top(&ws, cx),
        at_end_scroll,
        "at the note's end the page stops scrolling"
    );
    assert_eq!(
        selected_text(&ws, cx),
        at_end_sel,
        "at the note's end the selection stops extending"
    );
    // And the page did not scroll into the void past the content: its offset stays within
    // the estimated travel the page itself reports (the held finger above would otherwise
    // keep growing the raw offset, `scroll_by` having no clamp of its own).
    let (offset, content, view) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .estimated_scroll_metrics()
    });
    assert!(
        offset <= (content - view).max(px(0.)) + px(2.),
        "no overscroll past the content: offset={offset:?} content={content:?} view={view:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The long-press drag that extends by words has the same edge scrolling: held at the
/// bottom edge with a still finger, it keeps extending word by word as the page scrolls.
#[gpui::test]
fn a_long_press_extend_held_at_the_edge_scrolls_with_a_still_finger(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(60));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    let bottom = viewport_bottom(&ws, cx);
    let x = caret_point(&ws, cx, block, 0).x;
    let target = point(x, bottom - px(10.));
    let before = scroll_top(&ws, cx);
    cx.simulate_event(touch_ev(34, gpui::TouchPhase::Started, press));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(34, gpui::TouchPhase::Moved, target));
    draw(cx, &ws, (390., 844.));
    let reached = draw_until(cx, &ws, |sel| sel.contains("paragraph 2 has"));
    // As in the handle test: the aim reaches paragraph 2 at once, so keep drawing until the
    // still finger has actually scrolled the page (a frame is 16 ms on the held clock).
    for _ in 0..300 {
        if scroll_top(&ws, cx) - before > px(80.) {
            break;
        }
        tick(cx, &ws);
    }
    let scrolled = scroll_top(&ws, cx) - before;
    cx.simulate_event(touch_ev(34, gpui::TouchPhase::Ended, target));
    draw(cx, &ws, (390., 844.));
    assert!(
        reached,
        "the long-press selection extended under a still finger"
    );
    assert!(scrolled > px(40.), "the page scrolled down: {scrolled:?}");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// With the keyboard up, the visible bottom is the keyboard's top, not the window's: a
/// finger 120 px above the keyboard rests (no zone), a finger over the keyboard scrolls.
/// The animation clock is frozen and stepped 16 ms a frame, so each autoscroll step's
/// `dt` is exact (900 px/s at full speed past the edge = 14.4 px a step) whatever pace
/// the machine is running at — the scroll total never depends on real frame times.
#[gpui::test]
fn handle_autoscroll_uses_the_keyboard_inset_not_the_window_edge(cx: &mut TestAppContext) {
    use std::time::Duration;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    // Freeze before the editor exists, so its drag clock reads the frozen age and the
    // steps below control every autoscroll `dt`.
    crate::design::motion::freeze(Some(Duration::ZERO));
    let mut age = Duration::ZERO;
    let (ws, cx) = open_with_text(cx, &many_paras(60));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 9);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let he = knob_centre(cx, "he");
    let x = caret_point(&ws, cx, block, 0).x;
    let visible_bottom = 844. - 320.;
    let rest = point(x, px(visible_bottom - 120.));
    cx.simulate_event(touch_ev(35, gpui::TouchPhase::Started, he));
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(35, gpui::TouchPhase::Moved, rest));
    draw(cx, &ws, (390., 844.));
    let rested = scroll_top(&ws, cx);
    for _ in 0..10 {
        age += Duration::from_millis(16);
        crate::design::motion::freeze(Some(age));
        draw(cx, &ws, (390., 844.));
    }
    let still = scroll_top(&ws, cx) == rested;
    let over_keyboard = point(x, px(visible_bottom + 40.));
    cx.simulate_event(touch_ev(35, gpui::TouchPhase::Moved, over_keyboard));
    draw(cx, &ws, (390., 844.));
    // Bounded loop on the scroll delta at stepped frames (as the sibling autoscroll
    // tests bound on real draws): past the visible edge the speed is the full
    // 900 px/s, so 16 ms steps pass 80 px within a handful of frames, every run.
    let mut reached = false;
    for _ in 0..60 {
        age += Duration::from_millis(16);
        crate::design::motion::freeze(Some(age));
        draw(cx, &ws, (390., 844.));
        if scroll_top(&ws, cx) - rested > px(80.) {
            reached = selected_text(&ws, cx).contains("paragraph 1 has");
            break;
        }
    }
    let scrolled = scroll_top(&ws, cx) - rested;
    cx.simulate_event(touch_ev(35, gpui::TouchPhase::Ended, over_keyboard));
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(None);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    assert!(
        still,
        "120 px above the keyboard is outside the zone: no scrolling"
    );
    assert!(reached, "over the keyboard the selection keeps extending");
    assert!(
        scrolled > px(30.),
        "over the keyboard (past the visible bottom) the page scrolls: {scrolled:?}"
    );
}

/// Copy all on the closed bar: one tap copies the whole note (title excluded, as Copy with
/// everything selected excludes it) in Copy's formats, and leaves the selection, the scroll
/// position and the note itself alone.
#[gpui::test]
fn copy_all_copies_the_whole_note_and_leaves_everything_else_alone(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nFirst para quota here.\n\nSecond para follows.\n",
    );
    select_words(&ws, cx, "quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // The contract: exactly what Copy produces with everything selected (⌘A escalated to the
    // document, then copied). In this Markdown note the "# Parking" line is the first block,
    // so that copy includes it; in a docxml note the title sits outside the blocks and that
    // copy excludes it. Copy all matches either way, by construction.
    let (expected_text, expected_blocks) = ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, _| {
            let whole: Vec<_> = e.core.doc.blocks.iter().map(|b| b.id).collect();
            for _ in 0..6 {
                e.core.select_all();
                if e.core.block_sel_ids() == whole {
                    break;
                }
            }
            e.core.copied().expect("everything selected copies")
        })
    });
    let expected_xml = crate::docxml::serialize(&crate::model::Document {
        blocks: expected_blocks.clone(),
        ..Default::default()
    });
    // Back to the small selection Copy all must not disturb.
    select_words(&ws, cx, "quota");
    draw(cx, &ws, (390., 844.));
    let copy_all = cx
        .debug_bounds("selbar-copy-all")
        .expect("Copy all on the closed bar");
    let scroll_before = scroll_top(&ws, cx);
    let md_before = ws.read_with(cx, note_markdown);
    cx.simulate_click(copy_all.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let item = cx
        .read_from_clipboard()
        .expect("Copy all wrote the clipboard");
    let s = item
        .entries()
        .iter()
        .find_map(|e| match e {
            gpui::ClipboardEntry::String(s) => Some(s),
            _ => None,
        })
        .expect("a text flavour");
    assert_eq!(
        s.text().as_str(),
        expected_text.as_str(),
        "Copy all's text is Copy-with-everything-selected's text"
    );
    assert!(
        expected_text.starts_with("Parking\n"),
        "in this Markdown note the title line is the first block, so that copy includes it: {expected_text:?}"
    );
    let xml = s
        .metadata_json::<String>()
        .expect("the DocxXML flavour Copy carries");
    assert_eq!(
        xml, expected_xml,
        "Copy all's DocxXML is that copy's DocxXML"
    );
    let html = s.html.clone().expect("the HTML flavour Copy carries");
    assert!(
        html.contains("First para quota here.") && html.contains("Second para follows."),
        "html carries every block: {html}"
    );
    assert_eq!(
        selected_text(&ws, cx),
        "quota",
        "the selection is left alone"
    );
    assert_eq!(
        scroll_top(&ws, cx),
        scroll_before,
        "the scroll position is left alone"
    );
    let md_after = ws.read_with(cx, note_markdown);
    assert_eq!(md_after, md_before, "the note itself is unchanged");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A selection taller than the viewport (what an edge drag leaves behind): the off-screen
/// end has no painted layout, but the in-view end keeps its handle and the bar, at both
/// scroll extremes — lifting the finger after scrolling either way must not strand the
/// selection with nothing to grab or copy with.
#[gpui::test]
fn handles_and_bar_stay_for_the_in_view_end_of_a_tall_selection(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(60));
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let (first, _) = blocks.first().copied().expect("paragraphs");
    let (last, last_len) = blocks.last().copied().expect("paragraphs");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(first, 0),
                head: Pos::new(last, last_len),
            };
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_some(),
        "at the top the start handle is in view"
    );
    let bar = cx
        .debug_bounds("selection-bar")
        .expect("the bar is drawn at the top even though the end is off-screen");
    assert!(
        bar.origin.x >= px(8.) - px(0.5)
            && bar.right() <= px(390. - 8.) + px(0.5)
            && bar.origin.y >= px(47.) - px(0.5),
        "the bar stays inside the window: {bar:?}"
    );
    // To the bottom: now the end is in view and the start is not.
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(100_000.));
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("he").is_some(),
        "at the bottom the end handle is in view"
    );
    let bar = cx
        .debug_bounds("selection-bar")
        .expect("the bar is drawn at the bottom even though the start is off-screen");
    assert!(
        bar.origin.x >= px(8.) - px(0.5)
            && bar.right() <= px(390. - 8.) + px(0.5)
            && bar.bottom() <= px(844. - 8.) + px(0.5),
        "the bar stays inside the window: {bar:?}"
    );
    // And back to the top: the start handle and bar return.
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(-100_000.));
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_some(),
        "back at the top the start handle returns"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "back at the top the bar returns"
    );
    // Head in the title (a start-handle drag that reached the top of the note): the title
    // end is in view, so its handle and the bar show there too.
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(last, last_len),
                head: Pos::new(crate::editor::core::TITLE, 1),
            };
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_some(),
        "a selection headed in the title shows its start handle at the title"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "a selection headed in the title shows the bar"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A selection wholly inside the title: the bar draws (Copy and friends work there) but
/// Highlight and Note, which act on body blocks only, are not offered instead of sitting
/// dead. The handles still draw at the title.
#[gpui::test]
fn a_title_only_selection_bar_offers_no_highlight_or_note(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst para quota here.\n");
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(TITLE, 0),
                head: Pos::new(TITLE, 7),
            };
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(selected_text(&ws, cx), "Parking");
    assert!(
        cx.debug_bounds("hs").is_some(),
        "the title ends have their handles"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "the bar itself still draws"
    );
    assert!(
        cx.debug_bounds("selbar-copy").is_some(),
        "Copy stays offered on a title selection"
    );
    assert!(
        cx.debug_bounds("selbar-copy-all").is_some(),
        "Copy all stays offered on a title selection"
    );
    assert!(
        cx.debug_bounds("selbar-highlight").is_none(),
        "Highlight is not offered where it would do nothing"
    );
    assert!(
        cx.debug_bounds("selbar-note").is_none(),
        "Note is not offered where it would do nothing"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Opening the drawer mid-handle-drag ends the drag: behind the drawer the touch layer is
/// unmounted (its lift handlers never fire), so without the end nothing would stop the
/// edge scrolling and selection growth until the note's end. After the drawer opens — and
/// after the still-held finger finally lifts — position and selection stand still.
#[gpui::test]
fn opening_the_drawer_mid_handle_drag_ends_the_drag(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paras(60));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 9);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let he = knob_centre(cx, "he");
    let bottom = viewport_bottom(&ws, cx);
    let x = caret_point(&ws, cx, block, 0).x;
    let target = point(x, bottom - px(10.));
    let before = scroll_top(&ws, cx);
    cx.simulate_event(touch_ev(41, gpui::TouchPhase::Started, he));
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch_ev(41, gpui::TouchPhase::Moved, target));
    draw(cx, &ws, (390., 844.));
    // Edge scrolling under way under the still finger.
    for _ in 0..300 {
        if scroll_top(&ws, cx) - before > px(80.) {
            break;
        }
        draw(cx, &ws, (390., 844.));
    }
    assert!(
        scroll_top(&ws, cx) - before > px(40.),
        "the drag is edge-scrolling before the drawer opens"
    );
    let at_open_scroll = scroll_top(&ws, cx);
    let at_open_sel = selected_text(&ws, cx);
    // The drawer opens (second finger / book button) while the first is still
    // down. Frames drawn now, finger still held at the edge, must not scroll:
    // capturing the scroll position only after these frames (as before) let a
    // stranded drag scroll inside them and pass unnoticed.
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    for _ in 0..8 {
        draw(cx, &ws, (390., 844.));
    }
    assert_eq!(
        scroll_top(&ws, cx),
        at_open_scroll,
        "opening the drawer stops the scrolling: nothing moves behind it"
    );
    assert_eq!(
        selected_text(&ws, cx),
        at_open_sel,
        "opening the drawer stops the selection growing behind it"
    );
    // The held finger lifts behind the drawer; its Ended reaches no layer listener.
    cx.simulate_event(touch_ev(41, gpui::TouchPhase::Ended, target));
    for _ in 0..8 {
        draw(cx, &ws, (390., 844.));
    }
    assert_eq!(
        scroll_top(&ws, cx),
        at_open_scroll,
        "the lift behind the drawer changes nothing"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Type `text` into `block` the way Gboard's per-letter commits land on the
/// typed-text round: each word an inferred composing mark, spaces plain
/// commits, caret at the end with the last word still marked.
fn type_as_gboard(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    text: &str,
) {
    use gpui::EntityInputHandler as _;
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, 0));
            // Start from an empty paragraph: the note fixture may already
            // carry the same words (the typed sequence replaces them).
            let len = e.core.text_of(block).map_or(0, |t| t.text.len());
            if len > 0 {
                e.replace_text_in_range(Some(0..len), "", window, cx);
            }
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, 0));
            let mut at = 0usize;
            for (i, part) in text.split(' ').enumerate() {
                if i > 0 {
                    e.replace_text_in_range(Some(at..at), " ", window, cx);
                    at += 1;
                }
                if !part.is_empty() {
                    let n = part.len();
                    e.replace_and_mark_text_in_range(Some(at..at), part, Some(n..n), window, cx);
                    at += n;
                }
            }
        });
    });
}

/// A held touch at `press` on just-typed text: down, `moves_before` move
/// events at the same point (what `adb input swipe x y x y` sends during
/// the hold), the long-press delay, `moves_after` more moves, then lift.
/// Returns (selection when the long press fired, drag active then,
/// selection after the finger lifts).
fn just_typed_hold(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    press: gpui::Point<gpui::Pixels>,
    moves_before: usize,
    moves_after: usize,
) -> (String, bool, String) {
    phone_touch(cx, 7, gpui::TouchPhase::Started, press);
    // Device-like hold: the swipe's move events keep arriving (and frames
    // paint) while the long-press clocks run, before and after it fires.
    for _ in 0..moves_before {
        phone_touch(cx, 7, gpui::TouchPhase::Moved, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        draw(cx, ws, (390., 844.));
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, ws, (390., 844.));
    let mid = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.text_drag_active())
    });
    for _ in 0..moves_after {
        phone_touch(cx, 7, gpui::TouchPhase::Moved, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        draw(cx, ws, (390., 844.));
    }
    draw(cx, ws, (390., 844.));
    phone_touch(cx, 7, gpui::TouchPhase::Ended, press);
    cx.run_until_parked();
    draw(cx, ws, (390., 844.));
    let fin = selected_text(ws, cx);
    (mid.0, mid.1, fin)
}

fn just_typed_note<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    typed: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    type_as_gboard(&ws, cx, block, typed);
    draw(cx, &ws, (390., 844.));
    (ws, cx, block)
}

/// Round-3 phone bug (R7z editsel): text just typed by tap, caret at the
/// end, hold on the last word with the swipe's move events — exactly that
/// word must be selected, at the long press and after the finger lifts.
#[gpui::test]
fn just_typed_hold_last_word_with_moves_selects_it(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 17) + point(px(2.), px(6.));
    let (mid, dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "juniper", "at the long press");
    assert!(!dragging, "a word select does not lift the text");
    assert_eq!(fin, "juniper", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_middle_word_with_moves_selects_it(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 10) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "meadow", "at the long press");
    assert_eq!(fin, "meadow", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_first_word_with_moves_selects_it(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 2) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "cobalt", "at the long press");
    assert_eq!(fin, "cobalt", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_past_line_end_selects_last_word(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 21) + point(px(40.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "juniper", "at the long press");
    assert_eq!(fin, "juniper", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_without_moves_selects_word(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 17) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 0, 0);
    assert_eq!(mid, "juniper", "at the long press");
    assert_eq!(fin, "juniper", "after the finger lifts");
}

/// The same hold after the composition has committed (a pause in typing):
/// no live mark, caret still at the end.
#[gpui::test]
fn committed_hold_last_word_with_moves_selects_it(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _cx| e.marked = None);
        }
    });
    let press = caret_point(&ws, cx, block, 17) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "juniper", "at the long press");
    assert_eq!(fin, "juniper", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_in_second_paragraph_selects_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# T\n\nfirst para words\n\ncobalt meadow juniper\n");
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let block = blocks[1].0;
    type_as_gboard(&ws, cx, block, "cobalt meadow juniper");
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, 10) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "meadow", "at the long press");
    assert_eq!(fin, "meadow", "after the finger lifts");
}

/// The round-3 paracase shape on device: second paragraph, press exactly
/// at the start of the just-typed (still composing-marked) word.
#[gpui::test]
fn just_typed_hold_at_word_start_in_second_paragraph(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# T\n\nfirst para words\n\nsecond para words here\n");
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let block = blocks[1].0;
    type_as_gboard(&ws, cx, block, "second para words here");
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, 12) + point(px(1.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "words", "at the long press");
    assert_eq!(fin, "words", "after the finger lifts");
}

#[gpui::test]
fn just_typed_hold_on_wrapped_line_selects_word(cx: &mut TestAppContext) {
    let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa";
    let (ws, cx, block) = just_typed_note(cx, &format!("# T\n\n{text}\n"), text);
    let press = caret_point(&ws, cx, block, 44) + point(px(2.), px(6.));
    let (mid, _dragging, fin) = just_typed_hold(&ws, cx, press, 2, 2);
    assert_eq!(mid, "theta", "at the long press");
    assert_eq!(fin, "theta", "after the finger lifts");
}

/// Device order (round-3 phone bug): the touch layer's long-press handler
/// selects the word and captures the press; the editor's own long-press
/// listener still receives the same press afterwards. It must not lift
/// the word the layer just selected — a lift on a press that started on
/// unselected text is never a move.
#[gpui::test]
fn just_typed_hold_device_order_does_not_lift_the_word(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 17) + point(px(2.), px(6.));
    phone_touch(cx, 7, gpui::TouchPhase::Started, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        selected_text(&ws, cx),
        "juniper",
        "the layer selected the word"
    );
    // The editor's long-press listener receives the same press next.
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    cx.run_until_parked();
    assert!(
        !text_drag_active(&ws, cx),
        "a fresh word selection does not lift"
    );
    for _ in 0..3 {
        phone_touch(cx, 7, gpui::TouchPhase::Moved, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
    }
    phone_touch(cx, 7, gpui::TouchPhase::Ended, press);
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        selected_text(&ws, cx),
        "juniper",
        "the word survives the hold"
    );
}

/// After the long press selects a word on just-typed text, dragging the
/// still-down finger extends the selection word by word from it.
#[gpui::test]
fn just_typed_hold_then_drag_extends_by_words(cx: &mut TestAppContext) {
    let (ws, cx, block) = just_typed_note(
        cx,
        "# T\n\ncobalt meadow juniper\n",
        "cobalt meadow juniper",
    );
    let press = caret_point(&ws, cx, block, 10) + point(px(2.), px(6.));
    phone_touch(cx, 7, gpui::TouchPhase::Started, press);
    phone_touch(cx, 7, gpui::TouchPhase::Moved, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(selected_text(&ws, cx), "meadow", "the held word");
    let onto = caret_point(&ws, cx, block, 18) + point(px(2.), px(6.));
    phone_touch(cx, 7, gpui::TouchPhase::Moved, onto);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        selected_text(&ws, cx),
        "meadow juniper",
        "the drag extends a whole word"
    );
    phone_touch(cx, 7, gpui::TouchPhase::Ended, onto);
}

/// A raw press-and-hold at `press` on the phone (the gesture the finger makes), held past the
/// long-press delay and let go.
fn hold_at(cx: &mut VisualTestContext, ws: &Entity<Workspace>, press: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, ws, (390., 844.));
    draw(cx, ws, (390., 844.));
}

/// Android's own text menu offers Paste at an empty field and an empty line when the clipboard
/// has something, and the phone does the same: a long press on an empty line puts the caret
/// there and shows Paste; with nothing on the clipboard there is no bar. The tap pastes the
/// clipboard at the caret and the bar goes.
#[gpui::test]
fn a_long_press_on_an_empty_line_offers_paste_when_the_clipboard_has_something(
    cx: &mut TestAppContext,
) {
    use gpui::Modifiers;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nfirst words\n\n&nbsp;\n\nlast words\n");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let empty = text_blocks(&ws, cx)
        .into_iter()
        .find(|(_, len)| *len == 0)
        .expect("the empty line")
        .0;
    let press = caret_point(&ws, cx, empty, 0) + point(px(2.), px(6.));
    // Nothing on the clipboard: nothing to offer.
    hold_at(cx, &ws, press);
    assert!(
        cx.debug_bounds("selbar-paste").is_none(),
        "no Paste with an empty clipboard"
    );
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted words".into()))
    });
    hold_at(cx, &ws, press);
    let paste = cx
        .debug_bounds("selbar-paste")
        .expect("Paste is offered on an empty line");
    assert!(
        cx.debug_bounds("selbar-copy").is_none() && cx.debug_bounds("selbar-highlight").is_none(),
        "only Paste: nothing is selected"
    );
    assert!(
        paste.origin.x >= px(8.) - px(0.5) && paste.right() <= px(390. - 8.) + px(0.5),
        "the bar stays in the window: {paste:?}"
    );
    cx.simulate_click(paste.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, empty), "pasted words");
    assert!(
        cx.debug_bounds("selbar-paste").is_none(),
        "the bar goes once it has pasted"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// In an empty note the long press offers Paste too, and a tap elsewhere takes the bar away.
#[gpui::test]
fn a_long_press_in_an_empty_note_offers_paste_until_a_tap_elsewhere(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("from elsewhere".into())));
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 0) + point(px(2.), px(6.));
    hold_at(cx, &ws, press);
    assert!(
        cx.debug_bounds("selbar-paste").is_some(),
        "Paste is offered in an empty note"
    );
    cx.simulate_click(point(px(200.), px(500.)), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("selbar-paste").is_none(),
        "a tap elsewhere takes the bar away"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// With text selected the closed bar gains Paste (between Copy and Copy all, as Android orders
/// Copy, Paste, Select all) when the clipboard has something, and a tap replaces the selection
/// with it; with nothing on the clipboard the bar is as it was.
#[gpui::test]
fn the_closed_bar_offers_paste_over_a_selection_and_it_replaces_it(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities keep copying the same parking quota, and nobody checks the numbers at all.\n",
    );
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("selbar-paste").is_none(),
        "no Paste while the clipboard is empty"
    );
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("curb space".into())));
    // A bar that came up before the clipboard had something asks again when it comes up again.
    let (block, _) = text_block(&ws, cx);
    clear_selection(&ws, cx, block);
    draw(cx, &ws, (390., 844.));
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (copy, paste, all) = (
        cx.debug_bounds("selbar-copy").expect("Copy"),
        cx.debug_bounds("selbar-paste").expect("Paste is offered"),
        cx.debug_bounds("selbar-copy-all").expect("Copy all"),
    );
    assert!(
        copy.right() <= paste.origin.x + px(1.) && paste.right() <= all.origin.x + px(1.),
        "Copy, Paste, Copy all, in that order: {copy:?} {paste:?} {all:?}"
    );
    cx.simulate_click(paste.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, note_markdown)
            .contains("the same curb space, and"),
        "Paste replaced the selection: {}",
        ws.read_with(cx, note_markdown)
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Shift+click at a wrap keeps the caret on the pointer's row, as a plain click does.
#[gpui::test]
fn a_shift_click_at_a_wrap_keeps_the_caret_on_its_row(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{WRAP_LINE}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    clear_selection(&ws, cx, block);
    draw(cx, &ws, (390., 844.));
    let p = wrap_probe(&ws, cx, block);
    cx.simulate_click(p.end, gpui::Modifiers::shift());
    draw(cx, &ws, (390., 844.));
    let (anchor, head, row_end) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.sel.anchor, e.core.sel.head, e.caret_row_end_debug())
    });
    assert_eq!((anchor.offset, head.offset), (0, p.row_end));
    assert_eq!(row_end, Some((block, p.row_end)), "drawn at the row's end");
}
