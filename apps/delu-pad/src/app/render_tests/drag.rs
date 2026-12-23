//! Legacy drag round-trip, deadline, grab and source break.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    a_card, asked, assert_disjoint, block_with_text, body_text, caret_point, draw, end_phone_run,
    glyph_rects, hold_a_phone_run, open_files, open_with_note, open_with_text, open_with_two_notes,
    painted_glyphs_at, plain_frame, quotes_of, select_across, select_text, select_words, shape_of,
    text_block, text_blocks, text_drag_active, text_drag_deadline_snaps, text_drag_escape_settles,
    v4_cross_accept_move, v4_hold_cross,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use delu_doc::editor::core::{Pos, TITLE};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

#[gpui::test]
fn text_drag_drops_into_a_heading_at_a_word_edge(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n## Heading words here\n";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "heading-target",
        note,
        "one two",
        "two",
        "Heading",
        "words",
        1440.,
    );
    let (frames, slot) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let c = e.text_drag_cross_debug().expect("the held cross preview");
        (c.0, c.1)
    });
    assert_eq!(
        slot.map(|p| p.block),
        Some(target),
        "a heading takes the word edge under the pointer"
    );
    let heading = frames
        .iter()
        .find(|(id, _, _)| *id == target)
        .map(|(_, t, _)| t.clone())
        .expect("the heading frame");
    assert!(
        heading.contains("two"),
        "the held heading shows the run: {heading:?}"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop lands in the heading"
    );
    assert!(
        !body_text(&ws, cx, source).contains("two"),
        "the source closes up"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_moves_a_multi_block_run_as_carried_text(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four\n\nfive six seven eight\n\nnine ten eleven twelve\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, _) = blocks[1];
    let (p3, p3_len) = blocks[2];
    let before = (
        body_text(&ws, cx, p1),
        body_text(&ws, cx, p2),
        body_text(&ws, cx, p3),
    );
    select_across(&ws, cx, (p1, 4), (p2, blocks[1].1));
    draw(cx, &ws, (1200., 800.));
    let selected_before = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(
        selected_before, "two three four\nfive six seven eight",
        "the test selected both blocks"
    );
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p3, p3_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_carried_debug()
        }),
        "a multi-block run is carried as text"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let after: Vec<String> = text_blocks(&ws, cx)
        .into_iter()
        .map(|(b, _)| body_text(&ws, cx, b))
        .collect();
    let joined = after.join("\n");
    assert!(
        joined.contains("two three four") && joined.contains("five six seven eight"),
        "the multi-block run is preserved: {joined:?}"
    );
    assert!(
        after.iter().any(|t| t.contains("two three four")),
        "the first carried block sits inline at the slot: {after:?}"
    );
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| assert!(e.core.undo()));
        }
    });
    assert_eq!(
        (
            body_text(&ws, cx, p1),
            body_text(&ws, cx, p2),
            body_text(&ws, cx, p3)
        ),
        before,
        "one undo restores all three source/target blocks"
    );
}

#[gpui::test]
#[gpui::test]
fn text_drag_opens_a_gap_in_another_paragraph(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_carried_debug()
        }),
        "a cross-paragraph run uses the carried text"
    );
    let (_, debug_target) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_debug(target)
    });
    assert_eq!(
        debug_target.map(|(b, _)| b),
        Some(p2),
        "the gap targets the paragraph under the pointer"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let p2_text = body_text(&ws, cx, p2);
    assert!(
        p2_text.contains("two three"),
        "the run landed in the other paragraph: {p2_text:?}"
    );
    assert!(
        !p2_text.contains("  "),
        "the drop keeps prose spacing: {p2_text:?}"
    );
}

#[gpui::test]
fn text_drag_outside_the_column_shows_the_row_end_gap_and_drops_there(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\nsix seven eight\n";
    let (ws, cx) = open_files(cx, &[("outside-column".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let text = body_text(&ws, cx, a);
    let at = text.find("two").expect("the run");
    select_text(&ws, cx, a, at, at + 3);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let outside = point(px(10.), px(10.));
    cx.simulate_mouse_move(
        outside,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (copy, _, opacity, valid) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_floating_debug()
            .expect("the floating copy")
    });
    assert_eq!(copy, "two");
    assert!(
        !valid && opacity > 0.5,
        "off the column the copy follows the pointer and the source is unedited"
    );
    assert_eq!(body_text(&ws, cx, a), text, "no edit is shown");
    cx.simulate_mouse_up(outside, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, a),
        text,
        "release outside the column cancels"
    );
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_reduced_motion_has_a_gap_and_settles_at_once(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx, _source, target, aim) = v4_hold_cross(
        cx,
        "reduced-cross",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    assert!(
        !ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_moving_debug()),
        "Off holds no glide"
    );
    let held = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    assert_eq!(
        held.len(),
        dropped.len(),
        "the settled held frame is the dropped frame"
    );
    let by_index: std::collections::HashMap<_, _> = dropped.into_iter().collect();
    for (i, b) in &held {
        let a = by_index.get(i).expect("the dropped glyph");
        assert!(
            (b.origin.x - a.origin.x).abs() <= px(0.5)
                && (b.origin.y - a.origin.y).abs() <= px(0.5)
        );
    }
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_two_line_mid_word_run_moves_exactly_and_undoes(cx: &mut TestAppContext) {
    let note = "# N\n\none two three four five six seven eight nine ten\n\nalpha beta gamma delta epsilon\n";
    v4_cross_accept_move(
        cx,
        "two-line-cross",
        note,
        "one two three four five six seven",
        "two three four five six seven",
        "alpha beta",
        "gamma",
        1440.,
    );
}

#[gpui::test]
fn text_drag_visits_blocks_off(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let (ws, cx, _, target, _) = v4_hold_cross(
        cx,
        "text_drag_visits_blocks_off",
        "# N\n\none two three\n\nsix seven eight\n",
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .1
    });
    assert_eq!(
        slot.map(|p| p.block),
        Some(target),
        "the pointer's block is the drop target at Off"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_visits_blocks_on_gentle(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Gentle));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let (ws, cx, _, target, _) = v4_hold_cross(
        cx,
        "text_drag_visits_blocks_on_gentle",
        "# N\n\none two three\n\nsix seven eight\n",
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .1
    });
    assert_eq!(
        slot.map(|p| p.block),
        Some(target),
        "the pointer's block is the drop target at Gentle"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_visits_blocks_on_playful(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let (ws, cx, _, target, _) = v4_hold_cross(
        cx,
        "text_drag_visits_blocks_on_playful",
        "# N\n\none two three\n\nsix seven eight\n",
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .1
    });
    assert_eq!(
        slot.map(|p| p.block),
        Some(target),
        "the pointer's block is the drop target at Playful"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

// ---- text drag

#[gpui::test]
fn text_drag_same_block_preview_drops_where_it_shows(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").expect("the run");
    let four = text.find("four").expect("the slot");
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    let target = caret_point(&ws, cx, block, four) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // The slot rule reads the paragraph WITHOUT the run: aim at that layout's
    // word edge (a second move, after the stable layout has been cached).
    let (stable, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, text, _)| (stable, text))
        .expect("the same-block preview");
    let stable_four = stable.text.find("four").expect("the stable slot");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    let (_, slot, carried) = slot.expect("the same-block preview");
    assert_eq!(slot, four, "the drop byte is the stable word edge");
    assert_eq!(carried.len(), 3, "the tinted run is 'two'");
    let (preview_text, shapes) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_texts_debug()
                .map(|(_, _, t, _)| t.plain_text()),
            e.text_drag_shape_calls_debug(),
        )
    });
    assert_eq!(
        preview_text.as_deref(),
        Some("one three two four five"),
        "the held paragraph is the dropped paragraph"
    );
    // A same-slot pointer move shapes nothing.
    let nudge = aim + point(px(1.), px(0.));
    cx.simulate_mouse_move(
        nudge,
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
            .text_drag_shape_calls_debug()),
        shapes,
        "a same-slot pointer move reshaped the paragraph"
    );
    cx.simulate_mouse_up(nudge, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one three two four five",
        "the drop lands at the preview's one slot"
    );
    crate::design::motion::set_test_level(None);
}

/// The v6-1440 case: a run from a wrapped first paragraph lands in a later
/// paragraph. The held frame must reflow exactly as the dropped frame does;
/// no replica may sit on top of the target's old words.
#[gpui::test]
fn text_drag_wrapped_cross_run_held_glyphs_equal_dropped(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# Slowness is a feature\n\nEvery messaging app is in the same race, and the race is to zero: zero delay, zero effort, zero friction. Nobody asks what the delay was doing for us while we were busy removing it.\n\nHere is what I think it was doing. A message that waits a week means more than a message that arrives at once.\n\nWhen Ines and I were students we wrote on paper, because phone calls between our two countries cost real money.\n";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "wrapped-cross",
        note,
        "Every messaging",
        "zero effort, zero friction",
        "When Ines",
        "students",
        1440.,
    );
    assert!(
        cx.debug_bounds("text-drag-carry").is_none(),
        "no floating copy overlays the held frame at a valid slot"
    );
    let held_source = painted_glyphs_at(&ws, cx, source, (1440., 900.));
    let held_target = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped_source = painted_glyphs_at(&ws, cx, source, (1440., 900.));
    let dropped_target = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    for (what, held, dropped) in [
        ("source", held_source, dropped_source),
        ("target", held_target, dropped_target),
    ] {
        assert_eq!(
            held.len(),
            dropped.len(),
            "{what}: every held glyph is dropped"
        );
        let by_index: std::collections::HashMap<_, _> = dropped.into_iter().collect();
        for (index, b) in &held {
            let after = by_index.get(index).expect("the dropped glyph");
            assert!(
                (b.origin.x - after.origin.x).abs() <= px(0.5)
                    && (b.origin.y - after.origin.y).abs() <= px(0.5),
                "{what} glyph {index} moved: {b:?} -> {after:?}"
            );
        }
    }
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The held frame is the post-move document. Once the pointer rests on a valid
/// slot the replica must fold away, not float over the reflowed words.
#[gpui::test]
fn text_drag_valid_slot_has_no_floating_copy(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::ZERO));
    let note = "# Slowness is a feature\n\nEvery messaging app is in the same race, and the race is to zero: zero delay, zero effort, zero friction. Nobody asks what the delay was doing for us while we were busy removing it.\n\nWhen Ines and I were students we wrote on paper, because phone calls between our two countries cost real money.\n";
    let (_ws, cx, _, _, _) = v4_hold_cross(
        cx,
        "wrapped-cross-copy",
        note,
        "Every messaging",
        "zero effort, zero friction",
        "When Ines",
        "students",
        1440.,
    );
    assert!(
        cx.debug_bounds("text-drag-carry").is_none(),
        "the held slot shows the reflowed frame, not a floating copy on top"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// A multi-block selection keeps its paragraph breaks: the held target
/// preview shows the same split blocks, and one undo restores the note.
#[gpui::test]
fn text_drag_keeps_the_grabbed_point_under_the_pointer(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\n```\ncode here\n```\n\nsix seven eight nine\n";
    for (width, sidebar) in [(1440., true), (390., false)] {
        let (ws, cx) = open_files(cx, &[("float-bounds".to_owned(), note.to_owned())]);
        if sidebar {
            ws.update(cx, |w, _| w.sidebar_open = true);
        }
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, _| e.page.scroll_by(px(60.)));
            }
        });
        draw(cx, &ws, (width, 900.));
        let blocks = text_blocks(&ws, cx);
        let (a, _) = blocks[0];
        let (b, _) = blocks[1];
        let text = body_text(&ws, cx, a);
        let at = text.find("two").expect("the run");
        select_text(&ws, cx, a, at, at + 3);
        draw(cx, &ws, (width, 900.));
        let press = caret_point(&ws, cx, a, at + 1) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(20.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        let (top, bottom, column_x) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let bb = e.block_bounds.borrow();
            let a = bb.get(&a).expect("the source bounds");
            let b = bb.get(&b).expect("the target bounds");
            (a.bottom(), b.top(), (a.left() + a.right()) / 2.)
        });
        let view = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .page
                .viewport_bounds()
        });
        let pointer = point(view.left() + px(40.), view.top() + px(10.));
        let _ = (top, bottom, column_x);
        cx.simulate_mouse_move(
            pointer,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        let bounds = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_floating_bounds_debug()
            })
            .expect("the floating copy is painted off every slot");
        assert!(
            bounds.left() <= pointer.x
                && bounds.right() >= pointer.x
                && bounds.top() <= pointer.y
                && bounds.bottom() >= pointer.y,
            "the grabbed point stays under the pointer at {width}: {bounds:?} vs {pointer:?}"
        );
        assert_eq!(
            body_text(&ws, cx, a),
            text,
            "off a slot the source is unedited"
        );
        cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            body_text(&ws, cx, a),
            text,
            "releasing off a slot edits nothing"
        );
    }
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_phone_glyphs_stay_in_the_column(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx, _, target, _) = v4_hold_cross(
        cx,
        "phone-column",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        390.,
    );
    let held = painted_glyphs_at(&ws, cx, target, (390., 844.));
    let page = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .viewport_bounds()
    });
    assert!(!held.is_empty(), "the phone paints the held target");
    assert!(
        held.iter()
            .all(|(_, b)| b.right() <= page.right() + px(0.5)),
        "no held glyph leaves the phone column"
    );
    motion::set_test_level(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn text_drag_release_left_of_the_column_targets_the_block_start(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx) = open_files(cx, &[("release-outside".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let text = body_text(&ws, cx, a);
    let at = text.find("two").expect("the run");
    select_text(&ws, cx, a, at, at + 3);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let outside = point(px(12.), px(420.));
    cx.simulate_mouse_move(
        outside,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(outside, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, a),
        text,
        "the new rule cancels outside the column"
    );
    assert!(
        !text_drag_active(&ws, cx),
        "no drag state survives the cancel"
    );
    motion::set_test_level(None);
}

#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_settles_without_overlaps(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five\n\nsecond paragraph six seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, b_len) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, b_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    for _ in 0..60 {
        draw(cx, &ws, (1200., 800.));
        crate::clock::advance(std::time::Duration::from_millis(8));
    }
    draw(cx, &ws, (1200., 800.));
    let moving = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.text_drag_moving_debug(), e.text_drag_closing_debug())
    });
    assert_eq!(moving, (false, false), "the drag settled");
    assert_disjoint(&glyph_rects(&ws, cx, a), "source glyphs");
    assert_disjoint(&glyph_rects(&ws, cx, b), "target glyphs");
}

#[gpui::test]
fn text_drag_run_ending_in_punctuation_gets_one_space(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(cx, "# N\n\nwalk to the ferry.\n\nnew st\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 12, 18);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 14) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, 0);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "walk to the");
    assert_eq!(body_text(&ws, cx, b), "ferry. new st");
}

/// The drag's springs and its 450 ms deadline run on the pinnable motion clock: one frame with
/// that clock frozen past the deadline snaps the held run, however long the machine took between
/// frames. (The executor's 470 ms snap task is a separate, test-clock path, covered above.)
#[gpui::test]
fn text_drag_deadline_snaps_at_off(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Off, 1200.);
}

#[gpui::test]
fn text_drag_deadline_snaps_at_gentle(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Gentle, 1200.);
}

#[gpui::test]
fn text_drag_deadline_snaps_at_playful_on_a_wrap(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Playful, 390.);
}

#[gpui::test]
fn text_drag_grab_is_press_minus_the_painted_run(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Gentle));
    crate::design::motion::set_reflow_for_test(true);
    let (ws, cx) = open_with_text(cx, "# N\n\nfirst paragraph one two three\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let (selection, expected) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let range = e
            .core
            .range_in(block, &e.core.units())
            .expect("a selection");
        let expected = e
            .cache
            .borrow()
            .get(&block)
            .expect("laid out")
            .rects_for(range)
            .into_iter()
            .reduce(|a, b| {
                gpui::Bounds::from_corners(
                    point(a.left().min(b.left()), a.top().min(b.top())),
                    point(a.right().max(b.right()), a.bottom().max(b.bottom())),
                )
            });
        (e.text_drag_selection_bounds_debug(), expected)
    });
    assert_eq!(
        selection, expected,
        "selection bounds are the painted rects"
    );
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, 20);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    // A resize between the press and the move repaints the run at a shifted
    // place. The grab must still be the press-time one.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(80)));
    draw(cx, &ws, (1000., 800.));
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let grab = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_grab_debug()
    });
    assert_eq!(grab, selection.map(|b| press - b.origin));
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_does_not_lift_below_the_threshold(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        press + point(px(1.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert!(
        phase.0 != Some("moving"),
        "one point is below the lift threshold: {phase:?}"
    );
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_lifts_drops_and_undoes_as_one_step(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is lifted");
    let debug = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_debug(target)
    });
    assert!(
        debug.1.is_some(),
        "a valid target is kept for the drop: {debug:?}"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, "one two three four five", "the run moved: {moved:?}");
    assert!(
        moved.starts_with("one four"),
        "the source closed: {moved:?}"
    );
    assert!(moved.contains("two three"), "the run landed: {moved:?}");
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three");
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| assert!(e.core.undo()));
        }
    });
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

/// A touch text-drag drop shows "Moved · Undo" (design-notes 11.6, the block-drop toast):
/// after the drop the keyboard is down and the toolbar Undo with it, so the toast is the
/// undo in reach. Its Undo restores the pre-drop text in the one step the move took.
#[gpui::test]
fn text_drag_drop_shows_moved_undo_toast_that_undoes_the_move(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert!(
        moved.starts_with("one four"),
        "the run moved before the toast is read: {moved:?}"
    );
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Moved"),
        "the drop shows the Moved toast: {titles:?}"
    );
    let clicked = ws.update_in(cx, |_, window, cx| {
        crate::design::toast::click_action(window, cx, "Undo")
    });
    assert!(clicked, "the Moved toast offers Undo");
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the toast's Undo restores the text in one step"
    );
}

/// The tester's Congestion case in the real app: a selection ending
/// mid-word ("Extending the z") dragged later in the same paragraph,
/// timers parked (autosave and the reader sync run), then the toast's
/// Undo. One undo must give the exact text back.
#[gpui::test]
fn text_drag_mid_word_drop_undoes_exactly_after_timers(cx: &mut TestAppContext) {
    let para = "Stockholm and London show that a central zone cuts traffic quickly. Extending the zone is harder, but the same logic applies: a fee that is clear and predictable works better than a patchwork of exemptions.";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{para}\n"));
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let run_at = para.find("Extending").expect("the run");
    let run_end = run_at + "Extending the z".len();
    select_text(&ws, cx, block, run_at, run_end);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, run_at + 2) + point(px(2.), px(6.));
    let same_at = para.find("same").expect("the target word");
    let target = caret_point(&ws, cx, block, same_at) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    // The real app's timers between drop and Undo: the reader sync (350 ms)
    // and the autosave (500 ms) both land before the toast is clicked.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, para, "the run moved: {moved:?}");
    let bounds = cx.debug_bounds("toaster").expect("the toast stack is up");
    let undo_at = point(
        bounds.right() - px(26.),
        bounds.top() + (bounds.bottom() - bounds.top()) / 2.,
    );
    cx.simulate_mouse_down(undo_at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(undo_at, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        para,
        "toast Undo (real click) restores"
    );
    // Redo with Cmd+Shift+Z, then Cmd+Z again: the keyboard path must agree.
    cx.simulate_keystrokes("cmd-shift-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Cmd+Shift+Z redoes the move exactly"
    );
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        para,
        "one toast Undo after the timers gives the exact text back"
    );
}

/// Cmd+Z after a drag move, pressed while the margin (not the page) holds
/// the keys: the note's undo must still get it. The Workspace capture that
/// routes ⌘Z to the folders' file history must not steal it from the open
/// document's margin.
#[gpui::test]
fn cmd_z_after_a_move_reaches_the_editor_from_the_margin(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &super::long_note());
    draw(cx, &ws, (1440., 900.));
    let (block, len) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    let run_at = before.find("cities keep").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "cities keep".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, run_at + 2) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_ne!(body_text(&ws, cx, block), before, "the run moved");
    // A card picked in the margin takes the keys there (its A/D/P/R keys
    // live in the margin), then Cmd+Z.
    let card = a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card), window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Cmd+Z from the margin undoes the move in the note"
    );
}

/// One real drag-move in the long note: "cities keep" lifted later in its
/// paragraph. Returns the workspace, its context, the block, and the exact
/// before/moved texts.
fn drag_moved_long_note(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    delu_doc::model::BlockId,
    String,
    String,
) {
    let (ws, cx) = open_with_text(cx, &super::long_note());
    draw(cx, &ws, (1440., 900.));
    let (block, len) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    let run_at = before.find("cities keep").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "cities keep".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, run_at + 2) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, before, "the run moved");
    (ws, cx, block, before, moved)
}

/// Give the keys to the note itself, as a click in the page does.
fn focus_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, |w, window, cx| {
        if let Some(ed) = w.editor.as_ref() {
            let f = ed.read(cx).focus.clone();
            window.focus(&f, cx);
        }
    });
    draw(cx, ws, (1440., 900.));
}

/// Focus in the note: Cmd+Z undoes the move, Cmd+Shift+Z redoes it, each
/// in the one step the move took.
#[gpui::test]
fn cmd_z_from_the_note_undoes_and_redoes_the_move(cx: &mut TestAppContext) {
    let (ws, cx, block, before, moved) = drag_moved_long_note(cx);
    focus_note(&ws, cx);
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Cmd+Z from the note undoes the move"
    );
    cx.simulate_keystrokes("cmd-shift-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Cmd+Shift+Z from the note redoes the move exactly"
    );
}

/// Focus on a margin card: the toast's Undo (which takes the keys back to
/// the editor itself) undoes the move, and once the card is picked again
/// Cmd+Shift+Z from the margin redoes it.
#[gpui::test]
fn toast_undo_from_a_card_then_redo_from_the_margin(cx: &mut TestAppContext) {
    let (ws, cx, block, before, moved) = drag_moved_long_note(cx);
    let card = a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card.clone()), window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    let clicked = ws.update_in(cx, |_, window, cx| {
        crate::design::toast::click_action(window, cx, "Undo")
    });
    assert!(clicked, "the Moved toast offers Undo from the card");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "the toast's Undo from a card restores the move"
    );
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card), window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("cmd-shift-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Cmd+Shift+Z from the margin redoes the move exactly"
    );
}

/// Focus in a comment box: Cmd+Z is the field's own undo (the note keeps
/// its moved text), and the toast's Undo still restores the note. Both
/// ways pinned, as the tester hit them.
#[gpui::test]
fn undo_after_a_move_from_a_comment_box_both_ways(cx: &mut TestAppContext) {
    let (ws, cx, block, before, moved) = drag_moved_long_note(cx);
    let card = a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_begin_reply(&card, window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("hi");
    draw(cx, &ws, (1440., 900.));
    let field = ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string());
    assert_eq!(field, "hi", "setup: the comment box holds the keys");
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Cmd+Z in the comment box is the field's undo, not the note's"
    );
    let field = ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string());
    assert_ne!(field, "hi", "the field's own undo ate its typing");
    let clicked = ws.update_in(cx, |_, window, cx| {
        crate::design::toast::click_action(window, cx, "Undo")
    });
    assert!(clicked, "the Moved toast offers Undo from the comment box");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "the toast's Undo from a comment box restores the move"
    );
}

/// The window went inactive between the move and the undo (the tester
/// parked the app mid-check): focus survives the round trip and Cmd+Z
/// from the note still undoes, then redoes.
#[gpui::test]
fn undo_after_a_move_survives_the_window_being_inactive(cx: &mut TestAppContext) {
    let (ws, cx, block, before, moved) = drag_moved_long_note(cx);
    focus_note(&ws, cx);
    cx.deactivate_window();
    cx.run_until_parked();
    ws.update_in(cx, |_, window, _| window.activate_window());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Cmd+Z after the window was inactive undoes the move"
    );
    cx.simulate_keystrokes("cmd-shift-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Redo after the window was inactive redoes the move exactly"
    );
}

/// A real drag-move in note A, with a folders' step pending for note B
/// (a recorded rename-to-itself, labelled Delete): both undo stacks hold
/// something, so the Edit menu's name and the chord's destination can be
/// read against each other at every focus place.
fn moved_note_with_file_step(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    delu_doc::model::BlockId,
    String,
    String,
) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".to_owned(), super::long_note()),
            ("Bee".to_owned(), "# Bee\n\nA second note.\n".to_owned()),
        ],
    );
    draw(cx, &ws, (1440., 900.));
    // The listing may open Bee first: open Parking by id, as the sidebar tests do.
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("note A")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1440., 900.));
    let (block, len) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    let run_at = before.find("cities keep").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "cities keep".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, run_at + 2) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, before, "the run moved");
    ws.update(cx, |w, cx| {
        let bee = w
            .entries
            .iter()
            .find(|e| e.title == "Bee")
            .expect("note B")
            .clone();
        w.remember_title(
            bee.clone(),
            Some(bee),
            crate::settings::tr("删除", "Delete"),
        );
        let _ = cx;
    });
    draw(cx, &ws, (1440., 900.));
    (ws, cx, block, before, moved)
}

/// The Edit menu's Undo/Redo labels right now.
fn undo_labels(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Option<String>, Option<String>) {
    ws.update_in(cx, |w, window, cx| w.undo_menu_names(window, cx))
}

/// Give the keys to the workspace root (the sidebar's state), where the
/// folders' undo owns the chord.
fn focus_workspace(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, |w, window, cx| {
        let f = w.focus.clone();
        window.focus(&f, cx);
    });
    draw(cx, ws, (1440., 900.));
}

/// Focus in the note: the menu stays plain and Cmd+Z undoes the note's
/// move; the folders' step is still there afterwards, named once the
/// keys leave the document.
#[gpui::test]
fn menu_and_chord_agree_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx, block, before, _moved) = moved_note_with_file_step(cx);
    focus_note(&ws, cx);
    assert_eq!(
        undo_labels(&ws, cx),
        (None, None),
        "in the note the menu is plain while a file step pends"
    );
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(body_text(&ws, cx, block), before, "Cmd+Z undid the move");
    focus_workspace(&ws, cx);
    assert!(
        undo_labels(&ws, cx).0.is_some(),
        "the file step survived the note undo, named from the sidebar"
    );
}

/// Focus on a picked card: the menu must stay plain (the chord is the
/// document's from the margin) — this is the review's blocking case.
#[gpui::test]
fn menu_and_chord_agree_on_a_card(cx: &mut TestAppContext) {
    let (ws, cx, block, before, moved) = moved_note_with_file_step(cx);
    let card = a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card.clone()), window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        undo_labels(&ws, cx),
        (None, None),
        "on a card the menu is plain, like the chord"
    );
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Cmd+Z from the card undid the move, not the file step"
    );
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card), window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        undo_labels(&ws, cx).1,
        None,
        "on a card the Redo menu is plain too"
    );
    cx.simulate_keystrokes("cmd-shift-z");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "Cmd+Shift+Z from the card redid the move"
    );
}

/// Focus in a comment box: plain menu; Cmd+Z is the field's own undo and
/// neither the note's move nor the file step is touched.
#[gpui::test]
fn menu_and_chord_agree_in_a_comment_box(cx: &mut TestAppContext) {
    let (ws, cx, block, _before, moved) = moved_note_with_file_step(cx);
    let card = a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_begin_reply(&card, window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("hi");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        undo_labels(&ws, cx),
        (None, None),
        "in a comment box the menu is plain"
    );
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1440., 900.));
    let field = ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string());
    assert_ne!(field, "hi", "Cmd+Z undid the field's own typing");
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "the note's move was not undone from the comment box"
    );
}

/// Focus at the workspace root: the menu names the folders' step and
/// Cmd+Z really takes it (then names its redo), the note untouched.
#[gpui::test]
fn menu_and_chord_agree_in_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx, block, _before, moved) = moved_note_with_file_step(cx);
    focus_workspace(&ws, cx);
    let (undo, redo) = undo_labels(&ws, cx);
    assert!(
        undo.is_some() && redo.is_none(),
        "from the sidebar the menu names the file step: {undo:?} / {redo:?}"
    );
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (undo, redo) = undo_labels(&ws, cx);
    assert!(
        undo.is_none() && redo.is_some(),
        "Cmd+Z took the file step (its redo is named now): {undo:?} / {redo:?}"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "the note's move was not undone from the sidebar"
    );
    cx.simulate_keystrokes("cmd-shift-z");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (undo, redo) = undo_labels(&ws, cx);
    assert!(
        undo.is_some() && redo.is_none(),
        "Cmd+Shift+Z redid the file step: {undo:?} / {redo:?}"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "the note is still as moved"
    );
}

/// A drag that starts inside a commented phrase must not open its card
/// (on a narrow window that is the sheet, opening under the dragging
/// finger): only a click or tap without movement opens it.
#[gpui::test]
fn a_drag_from_a_commented_phrase_does_not_open_it_but_a_click_does(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &super::long_note());
    draw(cx, &ws, (1440., 900.));
    let card = a_card(&ws, cx);
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.id == card)
            .map(|c| c.quote.clone())
            .expect("the card's quote")
    });
    let block = block_with_text(&ws, cx, &quote);
    let text = body_text(&ws, cx, block);
    let at = text.find(&quote).expect("the quote in its block");
    ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(2.), px(6.));
    let far_at = (at + quote.len() + 30).min(text.len().saturating_sub(1));
    let far = caret_point(&ws, cx, block, far_at) + point(px(2.), px(6.));
    // A drag starting in the phrase, extending the selection.
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(far, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(far, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_ne!(
        ws.read_with(cx, |w, _| w.reader.selected.clone()),
        Some(card.clone()),
        "the drag did not open the card it started in"
    );
    // A click without movement in the phrase opens it.
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.selected.clone()),
        Some(card),
        "the click opened it"
    );
}

/// A mouse press inside a selection that moves past the drag threshold lifts the run at once,
/// with no hold first (owner, 20 Dec 2026): the drop moves the words.
#[gpui::test]
fn a_press_in_a_selection_that_moves_lifts_it_at_once(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let far = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(far, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(
        text_drag_active(&ws, cx),
        "a press on the selection that moves lifts the run with no hold"
    );
    cx.simulate_mouse_up(far, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_ne!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the drag moved the run"
    );
}

/// A press outside any selection that drags still selects, as before: nothing lifts, nothing
/// moves, and the selection runs from the press to the pointer.
#[gpui::test]
fn a_drag_from_outside_a_selection_still_selects(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    // A selection elsewhere ("two three"); the press lands on "four", outside it.
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 15) + point(px(2.), px(6.));
    let far = caret_point(&ws, cx, block, len) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(far, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "a press outside the selection never lifts anything"
    );
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert!(
        selected.starts_with("ur") || selected.starts_with("our"),
        "the drag selects from the press to the pointer: {selected:?}"
    );
    cx.simulate_mouse_up(far, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "nothing moved"
    );
}

/// A click inside the selection, without movement, collapses it to a caret
/// at the press and moves nothing.
#[gpui::test]
fn a_click_inside_the_selection_without_moving_collapses_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let (collapsed, text) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.core.sel.is_collapsed(),
            e.core
                .text_of(block)
                .map_or_else(String::new, |t| t.text.clone()),
        )
    });
    assert!(collapsed, "the click collapsed the selection");
    assert_eq!(text, "one two three four five", "nothing moved");
}

/// Clicks as a hand makes them, up to the `count`th press, which stays down.
fn press_times(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, count: usize) {
    // past the double click's time
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    for click_count in 1..=count {
        if click_count > 1 {
            let_go(cx, at);
        }
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        asked(cx);
    }
}

fn move_held(cx: &mut VisualTestContext, to: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    asked(cx);
}

fn let_go(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    asked(cx);
}

/// The middle of the letter at `offset`.
fn letter(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) -> gpui::Point<gpui::Pixels> {
    let a = caret_point(ws, cx, block, offset);
    let b = caret_point(ws, cx, block, offset + 1);
    gpui::point((a.x + b.x) / 2., a.y + px(6.))
}

/// The selected words, and its two ends.
fn selection(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, Pos, Pos) {
    ws.read_with(cx, |w, cx| {
        let c = &w.editor.as_ref().expect("the note").read(cx).core;
        (c.selected_text(), c.sel.anchor, c.sel.head)
    })
}

/// Chinese and Japanese write no spaces: a double-click, a long press and a drag by words take
/// the word of the character under the pointer, on either half of it.
#[gpui::test]
fn a_double_click_takes_whole_chinese_and_japanese_words(cx: &mut TestAppContext) {
    // 我|喜欢|写作|。 twice, so a mark stands between two words, and 東京|に|住|んで
    let (chinese, japanese) = ("我喜欢写作。我喜欢写作。", "東京に住んで");
    let (ws, cx) = open_with_text(cx, &format!("{chinese}\n\n{japanese}\n"));
    draw(cx, &ws, (1200., 800.));
    for (para, words) in [
        (
            chinese,
            &["我", "喜欢", "写作", "。", "我", "喜欢", "写作", "。"][..],
        ),
        (japanese, &["東京", "に", "住", "んで"][..]),
    ] {
        let block = block_with_text(&ws, cx, para);
        let mut start = 0;
        for &word in words {
            for (offset, c) in word.char_indices().map(|(i, c)| (start + i, c)) {
                for across in [0.25, 0.75] {
                    let a = caret_point(&ws, cx, block, offset);
                    let b = caret_point(&ws, cx, block, offset + c.len_utf8());
                    let at = point(a.x + (b.x - a.x) * across, a.y + px(6.));
                    press_times(cx, at, 2);
                    let_go(cx, at);
                    assert_eq!(selection(&ws, cx).0, word, "{c} at {across} of it");
                    // A long press on a phone takes the same word.
                    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("the note"));
                    editor.update_in(cx, |e, window, cx| {
                        assert!(e.touch_select_word_at(at, window, cx));
                    });
                    asked(cx);
                    assert_eq!(selection(&ws, cx).0, word, "long press on {c} at {across}");
                }
            }
            start += word.len();
        }
    }

    // Held, the drag goes on by whole words, both ways.
    let block = block_with_text(&ws, cx, chinese);
    let from = letter(&ws, cx, block, 3);
    press_times(cx, from, 2);
    for (offset, chosen) in [(12, "喜欢写作"), (0, "我喜欢")] {
        let to = letter(&ws, cx, block, offset);
        move_held(cx, to);
        assert_eq!(selection(&ws, cx).0, chosen, "dragged to {offset}");
    }
    let_go(cx, from);
}

/// Chinese and Japanese write no spaces: a held run drops at every edge between two words and
/// beside a mark, what is held is what is dropped, and one undo puts the note back.
#[gpui::test]
fn text_drag_drops_between_chinese_and_japanese_words(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    // (the paragraph, the run, the word it is dropped before, the result)
    let cases = [
        (
            "我喜欢写作。今天天气很好。",
            "今天",
            "喜欢",
            "我今天喜欢写作。天气很好。",
        ),
        (
            "我喜欢读书。今天天气很好。",
            "今天",
            "。",
            "我喜欢读书今天。天气很好。",
        ),
        (
            "私は東京に住んでいます",
            "東京",
            "は",
            "私東京はに住んでいます",
        ),
        ("我用iPhone拍照片", "照片", "iPhone", "我用照片iPhone拍"),
    ];
    let text = cases.map(|c| c.0).join("\n\n");
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{text}\n"));
    for (i, (para, run, before, want)) in cases.into_iter().enumerate() {
        draw(cx, &ws, (1200., 800.));
        let block = text_blocks(&ws, cx)[i].0;
        assert_eq!(body_text(&ws, cx, block), para);
        let at = para.find(run).expect("the run");
        select_text(&ws, cx, block, at, at + run.len());
        draw(cx, &ws, (1200., 800.));
        let press = letter(&ws, cx, block, at);
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        move_held(cx, press + point(px(20.), px(0.)));
        draw(cx, &ws, (1200., 800.));
        // The slot rule reads the paragraph without the run.
        let stable = ws
            .read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                e.text_drag_preview_texts_debug()
                    .map(|(_, stable, _, _)| stable.text)
            })
            .expect("the held preview");
        let edge = stable.find(before).expect("the slot");
        let aim = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            l.position_for(edge) + point(px(1.), px(6.))
        });
        move_held(cx, aim);
        draw(cx, &ws, (1200., 800.));
        let held = ws
            .read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, text, carried)| (text.text, carried))
            })
            .expect("the held preview");
        assert_eq!(held.0, want, "held, {run} before {before}");
        assert_eq!(&held.0[held.1], run, "only the run is tinted");
        let_go(cx, aim);
        draw(cx, &ws, (1200., 800.));
        assert_eq!(body_text(&ws, cx, block), want, "dropped");
        cx.simulate_keystrokes("cmd-z");
        draw(cx, &ws, (1200., 800.));
        assert_eq!(body_text(&ws, cx, block), para, "undone");
    }
    crate::design::motion::set_test_level(None);
}

/// The same drop points under a finger, and into another paragraph: the held paragraph is the
/// dropped one and one undo gives both back.
#[gpui::test]
fn text_drag_drops_chinese_words_by_touch_and_across_paragraphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (from, into) = ("今天天气很好。", "我喜欢写作。");
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{from}\n\n{into}\n"));
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let (a, b) = (blocks[0].0, blocks[1].0);
    select_text(&ws, cx, a, 0, "今天".len());
    draw(cx, &ws, (390., 844.));
    let press = letter(&ws, cx, a, 0);
    // Onto 写 of 写作, the left half of it: the edge between 喜欢 and 写作.
    let aim = caret_point(&ws, cx, b, "我喜欢".len()) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    let held: Vec<String> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (frames, _, _) = e.text_drag_cross_debug().expect("the held paragraphs");
        frames.into_iter().map(|(_, text, _)| text).collect()
    });
    let want = ["天气很好。", "我喜欢今天写作。"];
    assert_eq!(held, want, "held");
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!([body_text(&ws, cx, a), body_text(&ws, cx, b)], want);
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (390., 844.));
    assert_eq!([body_text(&ws, cx, a), body_text(&ws, cx, b)], [from, into]);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::set_test_level(None);
}

/// A Chinese paragraph has no spaces, so its words are what the held glide moves: a new slot
/// taken in mid-flight goes on from where each character is painted, not from another row's.
#[gpui::test]
fn text_drag_glides_each_chinese_character_from_where_it_is(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    let para = "我喜欢写作。今天天气很好，我们去公园散步吧！".repeat(8);
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{para}\n"));
    motion::set_reflow_for_test(true);
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 3, 9);
    draw(cx, &ws, (1200., 800.));
    let press = letter(&ws, cx, block, 3);
    let glyphs = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let carried = e.text_drag_preview_texts_debug().expect("the preview").3;
            e.text_drag_flow_glyphs_debug(block)
                .into_iter()
                .filter(|g| !carried.contains(&g.range.start))
                .map(|g| g.laid_at + g.by)
                .collect::<Vec<_>>()
        })
    };
    // Well down the paragraph, then two words further, before anything lands.
    let aim = letter(&ws, cx, block, para.len() / 2);
    motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    move_held(cx, press + point(px(20.), px(0.)));
    draw(cx, &ws, (1200., 800.));
    move_held(cx, aim);
    draw(cx, &ws, (1200., 800.));
    let held = glyphs(cx);
    move_held(cx, aim + point(px(60.), px(0.)));
    draw(cx, &ws, (1200., 800.));
    let next = glyphs(cx);
    assert!(held.len() > 100, "setup: the glyphs glide ({})", held.len());
    assert_eq!(held.len(), next.len());
    let jumped: Vec<_> = held
        .iter()
        .zip(&next)
        .enumerate()
        .filter(|(_, (a, b))| (a.x - b.x).abs() > px(0.5) || (a.y - b.y).abs() > px(0.5))
        .collect();
    assert!(jumped.is_empty(), "of {} glyphs: {jumped:?}", held.len());
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A double-click selects its word and a triple-click its paragraph. Letting go keeps it
/// whole, and a drag goes on by the same unit, the head on the pointer's side; it never
/// lifts the word (only a single press inside an existing selection lifts it).
#[gpui::test]
fn a_double_click_drag_extends_the_word_without_moving_it(cx: &mut TestAppContext) {
    let para = "one two three four five";
    let long = "every sentence here runs on and on so that the paragraph must wrap onto more \
                than one row of the page before it ends, which is what this one is for";
    // The file's name is the note's title.
    let text = format!(
        "{para}\n\nsix seven eight\n\n| alpha beta | x |\n| --- | --- |\n\
         | gamma delta | y |\n\n{long}\n"
    );
    let (ws, cx) = open_files(cx, &[("Title words here".to_owned(), text)]);
    draw(cx, &ws, (1200., 800.));
    let first = block_with_text(&ws, cx, para);
    let second = block_with_text(&ws, cx, "six seven");
    let cell = block_with_text(&ws, cx, "gamma delta");
    let wrapped = block_with_text(&ws, cx, "every sentence");

    // Let go without moving, or after 2 px, at the first, middle and last letter.
    for offset in [4, 5, 6] {
        for (count, whole) in [(2, "two"), (3, para)] {
            for moved in [0., 2.] {
                let at = letter(&ws, cx, first, offset);
                press_times(cx, at, count);
                assert_eq!(selection(&ws, cx).0, whole, "{count} presses at {offset}");
                let to = at + point(px(moved), px(0.));
                if moved > 0. {
                    move_held(cx, to);
                }
                let_go(cx, to);
                assert_eq!(
                    selection(&ws, cx).0,
                    whole,
                    "{count} clicks at {offset}, {moved} px"
                );
            }
        }
    }

    // By words: right, left over the start, back again, then into other paragraphs.
    let at = letter(&ws, cx, first, 5);
    press_times(cx, at, 2);
    for ((block, offset), anchor, head) in [
        ((first, 15), Pos::new(first, 4), Pos::new(first, 18)),
        ((first, 1), Pos::new(first, 7), Pos::new(first, 0)),
        ((first, 10), Pos::new(first, 4), Pos::new(first, 13)),
        ((second, 6), Pos::new(first, 4), Pos::new(second, 9)),
        ((TITLE, 8), Pos::new(first, 7), Pos::new(TITLE, 6)),
    ] {
        let to = letter(&ws, cx, block, offset);
        move_held(cx, to);
        let (_, a, h) = selection(&ws, cx);
        assert_eq!((a, h), (anchor, head), "words, to {offset}");
    }
    assert!(
        !text_drag_active(&ws, cx),
        "the double-click drag does not lift the word"
    );
    let to = letter(&ws, cx, TITLE, 8);
    let_go(cx, to);
    let (_, a, h) = selection(&ws, cx);
    assert_eq!((a, h), (Pos::new(first, 7), Pos::new(TITLE, 6)));
    assert_eq!(body_text(&ws, cx, first), para, "nothing moved");

    // By paragraphs, both ways.
    let at = letter(&ws, cx, first, 5);
    press_times(cx, at, 3);
    for ((block, offset), anchor, head) in [
        ((second, 6), Pos::new(first, 0), Pos::new(second, 15)),
        ((TITLE, 8), Pos::new(first, para.len()), Pos::new(TITLE, 0)),
        ((second, 6), Pos::new(first, 0), Pos::new(second, 15)),
    ] {
        let to = letter(&ws, cx, block, offset);
        move_held(cx, to);
        let (_, a, h) = selection(&ws, cx);
        assert_eq!((a, h), (anchor, head), "paragraphs, to {offset}");
    }
    let to = letter(&ws, cx, second, 6);
    let_go(cx, to);
    assert_eq!(selection(&ws, cx).2, Pos::new(second, 15));

    // A table cell and the title hold their word, and a drag there goes by words too.
    for (block, press, into, word, both) in [
        (cell, 2, 8, "gamma", "gamma delta"),
        (TITLE, 8, 13, "words", "words here"),
    ] {
        // A table takes its caption's row once the caret is in it: go in first, then aim.
        let at = letter(&ws, cx, block, press);
        press_times(cx, at, 1);
        let_go(cx, at);
        let at = letter(&ws, cx, block, press);
        press_times(cx, at, 2);
        let_go(cx, at);
        assert_eq!(selection(&ws, cx).0, word);
        let at = letter(&ws, cx, block, press);
        press_times(cx, at, 2);
        let to = letter(&ws, cx, block, into);
        move_held(cx, to);
        let_go(cx, to);
        assert_eq!(selection(&ws, cx).0, both);
    }

    // Past the end of a wrapped row, the row's last word.
    let row = caret_point(&ws, cx, wrapped, 0);
    let right = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        cache.get(&wrapped).expect("laid out").bounds.right()
    });
    let at = point(right - px(2.), row.y + px(6.));
    press_times(cx, at, 2);
    let (word, _, end) = selection(&ws, cx);
    assert!(!word.trim().is_empty(), "setup: a word at the row's end");
    assert_eq!(caret_point(&ws, cx, wrapped, end.offset).y, row.y);
    let_go(cx, at);
    assert_eq!(selection(&ws, cx).0, word);
}

/// A text change ends the gesture a multi-click began: what the press selected is not extended
/// by the release over offsets the edit made stale, so nothing but the typed words changes.
fn a_held_click_edited_then_released(cx: &mut TestAppContext, clicks: usize, want: &str) {
    use gpui::EntityInputHandler as _;
    let para = "one two three four five six seven";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{para}\n\nafter\n"));
    draw(cx, &ws, (1200., 800.));
    let block = block_with_text(&ws, cx, para);
    let after = block_with_text(&ws, cx, "after");
    let at = letter(&ws, cx, block, 5);
    press_times(cx, at, clicks);
    cx.simulate_input("x");
    asked(cx);
    // an IME commit, as the input method sends it
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| e.replace_text_in_range(None, "城", window, cx));
    });
    asked(cx);
    let to = letter(&ws, cx, after, 2);
    move_held(cx, to);
    let_go(cx, to);
    cx.simulate_input("!");
    asked(cx);
    assert_eq!(body_text(&ws, cx, block), want, "{clicks} clicks held");
}

#[gpui::test]
fn an_edit_ends_a_held_word_selection(cx: &mut TestAppContext) {
    a_held_click_edited_then_released(cx, 2, "one x城! three four five six seven");
}

#[gpui::test]
fn an_edit_ends_a_held_paragraph_selection(cx: &mut TestAppContext) {
    a_held_click_edited_then_released(cx, 3, "x城!");
}

#[gpui::test]
fn a_comment_from_a_double_click_holds_the_whole_word(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let at = letter(&ws, cx, block, 5);
    press_times(cx, at, 2);
    let_go(cx, at);
    cx.simulate_keystrokes("cmd-shift-k");
    asked(cx);
    cx.simulate_input("mine");
    cx.simulate_keystrokes("enter");
    asked(cx);
    let quotes: Vec<String> = quotes_of(&ws, cx).into_iter().map(|(_, q)| q).collect();
    assert_eq!(quotes, ["two"]);
}

#[gpui::test]
fn text_drag_escape_cancels_without_an_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert_eq!(phase.0, None, "Escape cancels at once: {phase:?}");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_escape_settles_at_playful(cx: &mut TestAppContext) {
    text_drag_escape_settles(cx, crate::design::motion::Level::Playful);
}

#[gpui::test]
fn text_drag_escape_settles_at_gentle(cx: &mut TestAppContext) {
    text_drag_escape_settles(cx, crate::design::motion::Level::Gentle);
}

#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_springs_settle_while_the_pointer_rests(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    for _ in 0..60 {
        draw(cx, &ws, (1200., 800.));
        crate::clock::advance(std::time::Duration::from_millis(10));
    }
    draw(cx, &ws, (1200., 800.));
    assert!(
        !ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()
        }),
        "the springs settle while the pointer rests"
    );
}

#[gpui::test]
fn text_drag_escape_after_crossing_a_block_restores_exactly(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    let before = (body_text(&ws, cx, p1), body_text(&ws, cx, p2));
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_keystrokes("escape");
    for _ in 0..20 {
        draw(cx, &ws, (1200., 800.));
    }
    assert!(!text_drag_active(&ws, cx), "Escape ends the drag");
    assert_eq!(
        (body_text(&ws, cx, p1), body_text(&ws, cx, p2)),
        before,
        "Escape restores both paragraphs exactly"
    );
}

#[gpui::test]
#[gpui::test]
fn text_drag_release_outside_the_page_still_ends(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The pointer left the editor before the release; the window-level
    // listener, not a hitbox on the page, must end the drag.
    cx.simulate_mouse_up(
        point(px(-40.), px(-40.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "a release outside the page ends the drag"
    );
}

#[gpui::test]
fn text_drag_hard_break_target_still_drops(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_files(
        cx,
        &[(
            "hard.xml".to_owned(),
            "<title>Hard</title>\n<p>five six seven</p>\n<p>one two<br/>three four</p>\n"
                .to_owned(),
        )],
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[0];
    let (target, _) = blocks[1];
    assert!(
        body_text(&ws, cx, target).contains('\n'),
        "the target block owns a hard break"
    );
    select_text(&ws, cx, source, 0, 4);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, source, 1) + point(px(1.), px(6.));
    let at = caret_point(&ws, cx, target, 2) + point(px(4.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let target_pos = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a hard-break target still has a plain-text drop point");
    assert_eq!(target_pos.block, target);
    let broken = body_text(&ws, cx, target);
    assert!(
        target_pos.offset == 0
            || target_pos.offset == broken.len()
            || broken[..target_pos.offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || broken[target_pos.offset..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace),
        "the plain-text drop still snaps to a word edge: {target_pos:?}"
    );
    let expected = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut core = e.core.clone();
        core.move_range(
            (
                crate::editor::core::Pos::new(source, 0),
                crate::editor::core::Pos::new(source, 4),
            ),
            target_pos,
        )
        .expect("the move");
        core.text_of(target)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, target),
        expected,
        "the run lands in the broken paragraph"
    );
    crate::design::motion::set_test_level(None);
}

/// The paragraph as the held preview shows it, which is what a drop must leave.
#[track_caller]
fn held_paragraph(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) -> String {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, _, held, _) = e.text_drag_preview_texts_debug().expect("the preview");
        held.text
    })
}

#[gpui::test]
fn text_drag_release_over_the_gap_drops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The release lands on the carried words themselves, not on a plain
    // part of the paragraph.
    let shown = held_paragraph(&ws, cx);
    assert_eq!(shown, "one four five two three");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "the release dropped the run");
    assert_eq!(body_text(&ws, cx, block), shown);
}

#[gpui::test]
fn text_drag_lost_button_on_move_drops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // A move with no button held means the up was missed: end the drag.
    let shown = held_paragraph(&ws, cx);
    assert_eq!(shown, "one four five two three");
    cx.simulate_mouse_move(target, None, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "a buttonless move drops");
    assert_eq!(
        body_text(&ws, cx, block),
        shown,
        "the missed release still dropped at the last target"
    );
}

#[gpui::test]
fn text_drag_second_press_drops_a_stuck_run(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The pointerup never arrived; the next press ends the drag at its
    // current target instead of starting a second gesture.
    let shown = held_paragraph(&ws, cx);
    assert_eq!(shown, "one four five two three");
    cx.simulate_mouse_down(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "the second press ends the drag");
    assert_eq!(
        body_text(&ws, cx, block),
        shown,
        "the stuck run dropped at its last target"
    );
}

#[gpui::test]
fn text_drag_window_loss_cancels(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The platform's active-status change runs on the foreground executor
    // in the real app; call the same handler it invokes. (The test platform's
    // deactivate_window does not pump that executor.)
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| e.abandon_text_drag(cx));
        }
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "window loss cancels");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_autoscrolls_near_the_edge(cx: &mut TestAppContext) {
    let mut text = String::from("# N\n\n");
    for i in 0..80 {
        text.push_str(&format!("paragraph {i} has a few words to fill a line\n\n"));
    }
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (800., 600.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 4);
    draw(cx, &ws, (800., 600.));
    let before = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .scroll_px_offset_for_scrollbar()
            .y
    });
    let press = caret_point(&ws, cx, block, 1) + point(px(2.), px(6.));
    let bottom = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.page.viewport_bounds().bottom() - px(10.)
    });
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(press.x, bottom),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    for _ in 0..24 {
        draw(cx, &ws, (800., 600.));
    }
    let after = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .scroll_px_offset_for_scrollbar()
            .y
    });
    assert!(
        after != before,
        "the page scrolled under the pointer: {before:?} -> {after:?}"
    );
    cx.simulate_mouse_up(
        point(press.x, bottom),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (800., 600.));
}

#[gpui::test]
fn a_mouse_selection_drag_keeps_its_first_character(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nroom: you pass through it.\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 0) + point(px(1.), px(6.));
    let end = caret_point(&ws, cx, block, 22) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "room: you pass through");
}

#[gpui::test]
fn a_key_after_a_press_inside_a_selection_does_not_move_the_run(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    // A press inside the selection arms a move; a key before the mouse up
    // settles the click to a caret, so the shortcut cannot move the old run.
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_keystrokes("cmd-alt-down");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
}

#[gpui::test]
fn text_drag_touch_long_press_on_a_selection_moves_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    let arm = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .can_arm_debug(press)
    });
    // A real touch, held for the recognizer's long-press delay.
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert!(
        text_drag_active(&ws, cx),
        "a long press on a selection lifts it: {arm:?} {phase:?}"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, "one two three four five", "the run moved: {moved:?}");
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three");
}

#[gpui::test]
#[gpui::test]
fn text_drag_touch_cancel_returns_without_an_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(2),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(2),
        phase: gpui::TouchPhase::Cancelled,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "touch cancel ends the drag");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_touch_long_press_on_unselected_text_still_selects_a_word(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "unselected text gets a word selection, not a lift"
    );
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two");
}

/// A retarget mid-glide carries the ink on from the painted value: the words keep their place and
/// their fade across the seam instead of flashing back to full ink.
/// F7: Back while holding cancels the drag and consumes the step; it does
/// not leave the editor (QA case 14).
#[gpui::test]
fn text_drag_back_while_holding_cancels_and_keeps_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "Back cancels the held drag");
    let (view, current) = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    assert_eq!(view, crate::app::View::Doc, "Back does not leave the note");
    assert!(current.is_some(), "the note is still open");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release after Back makes no edit"
    );
}

#[gpui::test]
fn android_back_while_holding_with_empty_history_stays_in_the_note(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    let (block, press) = hold_a_phone_run(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.android_back_step(window, cx), BackStep::Library);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Doc, "Back leaves the note a held drag is in");
        assert!(
            w.nav.peek(Dir::Back, |_| true).is_none(),
            "the consumed Back added a history entry"
        );
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release after Back made an edit"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Android QA 4 + nav audit finding 4: with the note's Connections sheet still set, Android
/// Back from Tensions returns to the Graph it was opened from, in one step. It must not be
/// consumed as closing an invisible layer.
#[gpui::test]
fn android_back_returns_from_tensions_to_the_graph_in_one_step(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.gx_open(Mode::Graph, cx);
        w.gx_set_mode(Mode::Tensions, cx);
    });
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.gx.mode, Mode::Tensions, "the Tensions page is open");
        assert_eq!(w.nav.here(), Some(&Place::Tensions));
        assert_eq!(
            w.nav.peek(Dir::Back, |_| true).cloned(),
            Some(Place::Graph),
            "Tensions is a page of its own"
        );
        assert_eq!(
            w.android_back_step(window, cx),
            BackStep::History,
            "the note's sheet is no layer on Tensions"
        );
        w.android_back(window, cx);
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!((w.view, w.gx.mode), (View::Graph, Mode::Graph));
    });
    ws.update(cx, |w, _| w.gx.note_connections = false);
}

#[gpui::test]
fn android_back_while_holding_with_history_stays_in_the_note(cx: &mut TestAppContext) {
    use crate::nav_history::BackStep;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_two_notes(cx);
    // A second note puts the first one behind it in the history.
    let second = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("another note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&second, window, cx));
    draw(cx, &ws, (390., 844.));
    let (block, press) = hold_a_phone_run(&ws, cx);
    let before = body_text(&ws, cx, block);
    let behind = ws.read_with(cx, |w, _| {
        w.nav.peek(crate::nav_history::Dir::Back, |_| true).cloned()
    });
    assert!(behind.is_some(), "opening the note left a place behind it");
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::History);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Doc, "Back stepped out of a held note");
        assert_eq!(
            w.nav.peek(crate::nav_history::Dir::Back, |_| true).cloned(),
            behind,
            "the consumed Back spent the history entry"
        );
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "the release made an edit"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn android_back_while_holding_closes_no_layer(cx: &mut TestAppContext) {
    use crate::nav_history::BackStep;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    let (block, press) = hold_a_phone_run(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.doc_menu = true;
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(w.doc_menu, "Back closed the layer instead of the drag");
        assert_eq!(w.view, View::Doc, "Back left the note");
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release under the layer made an edit"
    );
    ws.update_in(cx, |w, window, cx| {
        w.android_back(window, cx);
        assert!(!w.doc_menu, "the next Back closes the layer");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// QA F3: Esc, Cmd+Z, then the same drag again on a fresh note. The second
/// drag must land where the first would have (before "matters").
#[gpui::test]
fn text_drag_f3_escape_undo_then_the_same_drag_on_a_fresh_note(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    const P1: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.";
    const P2: &str = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.";
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{P1}\n\n{P2}\n"));
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run_at = text.find("Habits are").expect("the run");
    let matters = text.find("matters").expect("the target word");
    let run = "Habits are".len();
    // The clean move's result, from the document itself.
    let want = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut probe = delu_doc::editor::core::Core::new(e.core.doc.clone());
        probe
            .move_range(
                (
                    delu_doc::editor::core::Pos::new(p2, run_at),
                    delu_doc::editor::core::Pos::new(p2, run_at + run),
                ),
                delu_doc::editor::core::Pos::new(p2, matters),
            )
            .expect("the clean move");
        probe.text_of(p2).expect("the paragraph").text.clone()
    });
    let press = caret_point(&ws, cx, p2, run_at + 2) + point(px(1.), px(6.));
    let target = caret_point(&ws, cx, p2, matters) + point(px(-1.), px(6.));
    select_text(&ws, cx, p2, run_at, run_at + run);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the first drag is held");
    // Esc, release, undo, exactly as the QA ran them (no frame in between).
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_keystrokes("cmd-z");
    // A click in the paragraph, then the same drag again.
    let click = caret_point(&ws, cx, p2, text.find("course").expect("a click spot"));
    cx.simulate_mouse_down(click, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(click, gpui::MouseButton::Left, gpui::Modifiers::none());
    select_text(&ws, cx, p2, run_at, run_at + run);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, p2),
        want,
        "the second drag lands where the first would"
    );
    crate::design::motion::set_test_level(None);
}

/// A release that never arrived must not hold the drawer forever: a fresh press proves the old
/// finger is gone, so the next close can settle.
#[gpui::test]
fn a_lost_drag_does_not_hold_the_next_close(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 1.);

    // The gesture died with its listener: a claimed drag is left behind, with no release.
    ws.update(cx, |w, _| {
        let f = &mut w.mobile.drawer_flow;
        assert!(f.drag_by(60., 0., 320., gpui::TouchPhase::Started));
        assert!(f.drag_by(-30., 0., 320., gpui::TouchPhase::Moved));
        assert!(f.has_drag());
    });
    // A press on the drawer or the scrim proves the previous gesture is over.
    let drawer = cx.debug_bounds("mobile-drawer").expect("the drawer");
    cx.simulate_click(
        point(drawer.left() + px(20.), drawer.top() + px(20.)),
        gpui::Modifiers::none(),
    );
    ws.update(cx, |w, _| w.mobile.drawer = false);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.mobile.drawer_flow.p(), 0., "the close lands");
        assert!(!w.mobile.drawer_flow.has_drag(), "the phantom drag is gone");
    });
    crate::design::motion::freeze(None);
}

/// The copy follows a pointer in the middle of the column and stays inside
/// the editor viewport; it is not parked in the window's top-right corner.
#[gpui::test]
fn text_drag_floating_copy_stays_in_the_column(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\nsix seven eight\n";
    let (ws, cx, _, _, _) = v4_hold_cross(
        cx,
        "float-column",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let middle = point(px(700.), px(100.));
    cx.simulate_mouse_move(
        middle,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    plain_frame(cx);
    let bounds = cx
        .debug_bounds("text-drag-carry")
        .expect("the floating copy is painted while off slot");
    assert!(
        bounds.contains(&middle),
        "the copy follows the mid-column pointer: {bounds:?} vs {middle:?}"
    );
    let view = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .viewport_bounds()
    });
    assert!(
        bounds.left() >= view.left()
            && bounds.right() <= view.right()
            && bounds.top() >= view.top()
            && bounds.bottom() <= view.bottom(),
        "the copy stays inside the editor: {bounds:?} in {view:?}"
    );
    motion::set_test_level(None);
}

/// Slice 4 follow-up: a cross-block drop must keep both sidecar notes live.
/// The core map alone is not enough: the reader's cards and quotes must agree.
#[gpui::test]
fn text_drag_cross_drop_keeps_both_notes_live(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "one two");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    select_words(&ws, cx, "six seven");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("mine", cx));
        w.reader_note_submit(cx);
    });
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    let before_shape = ws.read_with(cx, |w, _| shape_of(w));
    let before_cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    assert_eq!(before_shape.2, 0, "no note detaches before the drag");

    let source = block_with_text(&ws, cx, "one two");
    let target = block_with_text(&ws, cx, "six seven");
    let at = body_text(&ws, cx, source).find("one two").expect("the run");
    select_text(&ws, cx, source, at, at + "one two".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let slot = body_text(&ws, cx, target).find("six").expect("the slot");
    let aim = caret_point(&ws, cx, target, slot) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1440., 900.));
    let shape = ws.read_with(cx, |w, _| shape_of(w));
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    assert_eq!(shape.2, 0, "the cross drop detaches no note: {shape:?}");
    assert_eq!(cards, before_cards, "both margin cards stay live");
    assert!(
        !body_text(&ws, cx, target).contains("  "),
        "the moved run joins the target once"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// A note in a paragraph the move never touches must stay open: the mirror's
/// diff must not detach it while a run travels between two other paragraphs.
#[gpui::test]
fn text_drag_keeps_an_unrelated_paragraph_note_open(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nsix note seven eight\n\nnine ten eleven\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "note seven");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("mine", cx));
        w.reader_note_submit(cx);
    });
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    let before_quotes = quotes_of(&ws, cx);
    let before_shape = ws.read_with(cx, |w, _| shape_of(w));
    assert_eq!(before_shape.2, 0, "no note is detached before the drag");

    let source = block_with_text(&ws, cx, "one two");
    let target = block_with_text(&ws, cx, "nine ten");
    let at = body_text(&ws, cx, source)
        .find("one two")
        .expect("the moved run");
    select_text(&ws, cx, source, at, at + "one two".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let slot = body_text(&ws, cx, target)
        .find("nine")
        .expect("the target word");
    let aim = caret_point(&ws, cx, target, slot) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1440., 900.));
    let middle = block_with_text(&ws, cx, "six note seven eight");
    assert_eq!(
        body_text(&ws, cx, middle),
        "six note seven eight",
        "the paragraph between source and target survives"
    );
    let after = ws.read_with(cx, |w, _| shape_of(w));
    assert_eq!(after.2, 0, "the untouched note stays open: {after:?}");
    assert_eq!(after.1, before_shape.1, "the margin card stays live");
    assert_eq!(
        quotes_of(&ws, cx),
        before_quotes,
        "the untouched note keeps its quote"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The phone drag hides the keyboard once, at the first move past the home slop, and the
/// held run survives the inset collapsing as the keyboard leaves: the slot and the held text
/// are unchanged by the resize, and the drop lands on the shown slot.
#[gpui::test]
fn phone_text_drag_hides_the_keyboard_once_and_the_drop_survives_the_inset_change(
    cx: &mut TestAppContext,
) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let line = "alpha bravo charlie delta echo foxtrot golf hotel india";
    let (ws, cx) = open_with_text(
        cx,
        &format!("# N\n\n{line}\n\nsecond paragraph follows here\n"),
    );
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let run_at = line.find("bravo").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "bravo".len());
    draw(cx, &ws, (390., 844.));
    let _ = crate::editor::take_keyboard_dismissals();
    let _ = crate::editor::view::take_keyboard_requests();
    let press = caret_point(&ws, cx, block, run_at + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the long press holds the run");
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "the lift itself keeps the keyboard up: a home release must not pay for a hide"
    );
    // The first move past the home slop (8 px) hides it, exactly once.
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: press + point(px(20.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        1,
        "the first move past the home slop hides the keyboard"
    );
    // Aim at the start of "golf" in the stable paragraph, as the v4 phone cases do.
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the preview");
    let stable_at = stable.text.find("golf").expect("golf in the stable text");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "once per drag: later moves do not hide it again"
    );
    let shown = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_debug()
        })
        .expect("the held preview");
    let held_text = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the held text");
    // The keyboard leaving collapses the inset mid-drag: nothing about the held run moves.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        text_drag_active(&ws, cx),
        "the drag survives the viewport resize"
    );
    let after_inset = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_debug()
        })
        .expect("the held preview after the inset change");
    assert_eq!(
        after_inset, shown,
        "the shown slot does not move with the inset"
    );
    let _ = crate::editor::view::take_keyboard_requests();
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    assert!(!text_drag_active(&ws, cx), "the release drops the run");
    assert_eq!(
        body_text(&ws, cx, block),
        held_text,
        "the drop lands on the shown slot: held == dropped"
    );
    assert!(
        !body_text(&ws, cx, block).contains("alpha bravo"),
        "the run left its place"
    );
    assert_eq!(
        crate::editor::view::take_keyboard_requests(),
        0,
        "the drop asks for no keyboard: the focus restore must not re-show it"
    );
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "still exactly the one hide from the first move"
    );
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "one undo restores the paragraph"
    );
    // The way back is the standing one: a tap in the text asks for the keyboard again.
    let text = cx.debug_bounds("page-text").expect("the text column");
    cx.simulate_click(text.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::view::take_keyboard_requests(),
        1,
        "a tap in the text brings the keyboard back"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::freeze(None);
    motion::set_test_level(None);
}

/// A release inside the home slop is a home drop that edits nothing, so the keyboard it never
/// hid stays up throughout.
#[gpui::test]
fn phone_text_drag_release_inside_the_slop_keeps_the_keyboard_up(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let line = "alpha bravo charlie delta echo foxtrot golf hotel india";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{line}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let run_at = line.find("bravo").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "bravo".len());
    draw(cx, &ws, (390., 844.));
    let _ = crate::editor::take_keyboard_dismissals();
    let press = caret_point(&ws, cx, block, run_at + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: press + point(px(4.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "inside the slop the keyboard stays up"
    );
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: press + point(px(4.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "a home release edits nothing"
    );
    assert_eq!(crate::editor::take_keyboard_dismissals(), 0);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::freeze(None);
    motion::set_test_level(None);
}

/// With no soft keyboard up (already hidden, or a hardware keyboard), a full phone drag fires
/// no dismissal at all — the gate is the inset, not the width or the pointer.
#[gpui::test]
fn phone_text_drag_with_the_keyboard_already_down_never_dismisses_it(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(0.);
    let line = "alpha bravo charlie delta echo foxtrot golf hotel india";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{line}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let run_at = line.find("bravo").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "bravo".len());
    draw(cx, &ws, (390., 844.));
    let _ = crate::editor::take_keyboard_dismissals();
    let press = caret_point(&ws, cx, block, run_at + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: press + point(px(20.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "no soft keyboard up: no dismissal call"
    );
    let held_text = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the held text");
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: press + point(px(20.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, block), held_text, "the drag still lands");
    assert_eq!(crate::editor::take_keyboard_dismissals(), 0);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::freeze(None);
    motion::set_test_level(None);
}

/// Esc after the hide cancels with no edit and the pre-lift selection back, and asks for no
/// keyboard on the way out.
#[gpui::test]
fn phone_text_drag_escape_after_the_hide_keeps_the_keyboard_down(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let line = "alpha bravo charlie delta echo foxtrot golf hotel india";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{line}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let run_at = line.find("bravo").expect("the run");
    select_text(&ws, cx, block, run_at, run_at + "bravo".len());
    draw(cx, &ws, (390., 844.));
    let _ = crate::editor::take_keyboard_dismissals();
    let press = caret_point(&ws, cx, block, run_at + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: press + point(px(20.), px(0.)),
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        1,
        "the hide fired"
    );
    let _ = crate::editor::view::take_keyboard_requests();
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(!text_drag_active(&ws, cx), "Esc cancels the held drag");
    assert_eq!(body_text(&ws, cx, block), line, "no edit on cancel");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(
            e.core.sel,
            crate::editor::core::Selection {
                anchor: crate::editor::core::Pos::new(block, run_at),
                head: crate::editor::core::Pos::new(block, run_at + "bravo".len()),
            },
            "the pre-lift selection is restored"
        );
    });
    assert_eq!(
        crate::editor::view::take_keyboard_requests(),
        0,
        "cancel asks for no keyboard"
    );
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "no second hide"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The cross-paragraph path hides once too, and its slot and frames survive the inset change
/// mid-drag (the cross half of the same-block spec test).
#[gpui::test]
fn phone_cross_drag_hides_the_keyboard_once_and_survives_the_inset_change(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    crate::delu_mobile::set_keyboard(320.);
    let _ = crate::editor::take_keyboard_dismissals();
    let note = "# N\n\none two three four\n\n## Heading words here\n";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "kbd-cross",
        note,
        "one two",
        "two",
        "Heading",
        "words",
        390.,
    );
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        1,
        "the cross drag hides the keyboard once, on the move past the slop"
    );
    let (frames_before, slot_before, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_debug()
        })
        .expect("the held cross preview");
    assert_eq!(
        slot_before.map(|p| p.block),
        Some(target),
        "the slot is the target"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 900.));
    assert!(
        text_drag_active(&ws, cx),
        "the cross drag survives the inset change"
    );
    let (frames_after, slot_after, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_debug()
        })
        .expect("the held cross preview after the inset change");
    assert_eq!(
        slot_after, slot_before,
        "the cross slot does not move with the inset"
    );
    assert_eq!(frames_after, frames_before, "the held frames are unchanged");
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (390., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop lands in the heading"
    );
    assert!(
        !body_text(&ws, cx, source).contains("two"),
        "the source closes up"
    );
    assert_eq!(
        crate::editor::take_keyboard_dismissals(),
        0,
        "no second hide at the drop"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}
