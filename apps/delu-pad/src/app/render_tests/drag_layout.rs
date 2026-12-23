//! Drag slots, gaps, multi-block carries and the QA 71/73 landing matrix.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    QA71_TALENT, QA73_TALENT, body_text, caret_point, draw, open_with_text, painted_glyphs,
    painted_rows, scroll_top, select_across, select_text, text_blocks,
};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

#[gpui::test]
fn text_drag_multi_block_undo_restores_the_source_break(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three\n\nNobody is born seeing better\n\nseven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, a_len) = blocks[0];
    let (b, _) = blocks[1];
    let (t, _) = blocks[2];
    let before = text_blocks(&ws, cx);
    select_across(&ws, cx, (a, a_len), (b, 2));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    let target = caret_point(&ws, cx, t, 6);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(text_blocks(&ws, cx), before, "one undo restores the blocks");
    let indices = |text: &str| {
        text.char_indices()
            .map(|(i, _)| i)
            .collect::<std::collections::HashSet<_>>()
    };
    for (id, text) in [
        (a, "one two three"),
        (b, "Nobody is born seeing better"),
        (t, "seven eight nine ten"),
    ] {
        let painted = painted_glyphs(&ws, cx, id)
            .into_iter()
            .map(|(i, _)| i)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(painted, indices(text), "painted glyphs restored the block");
    }
}

/// A multi-block drop must leave the editor focused: one cmd-Z then undoes
/// the move even if the pointer-up moved focus off the note (QA 75 N35).
#[gpui::test]
fn text_drag_multi_block_drop_restores_focus_for_one_undo(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three\n\nNobody is born seeing better\n\nseven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, a_len) = blocks[0];
    let (b, _) = blocks[1];
    let (t, _) = blocks[2];
    let before = text_blocks(&ws, cx);
    select_across(&ws, cx, (a, a_len), (b, 2));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    // Far enough down that the run, picked up on its second line, goes above the last paragraph.
    let pointer = caret_point(&ws, cx, t, 6) + point(px(0.), px(60.));
    let stale = cx.update(|window, cx| {
        let h = cx.focus_handle();
        window.focus(&h, cx);
        h
    });
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // The pointer-up moved focus off the note in QA 75: model it just before
    // the release, so the drop has to restore the editor itself.
    cx.update(|window, cx| {
        window.focus(&stale, cx);
    });
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, _| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .focus
                .is_focused(window)
        })
    });
    assert!(focused, "the editor owns focus right after the drop");
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(text_blocks(&ws, cx), before, "one undo restores the move");
    crate::design::motion::set_test_level(None);
}

/// QA 75 N36: X5 empties P2, so the first frame after the drop must measure
/// that paragraph at one empty row, not keep the three rows it had while the
/// run was held. The band cleared only after another click in the web build.
#[gpui::test]
fn text_drag_multi_block_drop_leaves_no_blank_band(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nWhen an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a whole course on this.\n\nI am my own small experiment.\n\nCan anyone really learn?\n\nI think anyone, but I notice I am arguing with myself and have not worked out which of us is right.\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[1];
    let (b, _) = blocks[2];
    let (t, _) = blocks[4];
    assert!(painted_rows(&ws, cx, a).len() >= 3, "the source wraps");
    select_across(&ws, cx, (a, 0), (b, 1));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    let pointer = caret_point(&ws, cx, t, 6);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    let ids: Vec<_> = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .units()
            .into_iter()
            .map(|u| u.id)
            .collect()
    });
    assert_ne!(
        ids.get(2),
        Some(&a),
        "the fully moved source paragraph left its place, as itself"
    );
    assert!(
        text_blocks(&ws, cx).iter().all(|(_, len)| *len > 0),
        "a move left an empty paragraph behind"
    );
    // The first frame after the drop, with no other click: every paragraph starts one
    // paragraph gap under the last row of the one above it.
    draw(cx, &ws, (1200., 800.));
    let rows: Vec<_> = text_blocks(&ws, cx)
        .into_iter()
        .map(|(id, _)| painted_rows(&ws, cx, id))
        .collect();
    let gaps: Vec<f32> = rows
        .windows(2)
        .map(|pair| {
            let above = pair[0].last().expect("the paragraph above is painted");
            let below = pair[1].first().expect("the paragraph below is painted");
            f32::from(below.2 - above.2)
        })
        .collect();
    assert!(gaps.len() >= 3, "the page's paragraphs: {rows:?}");
    assert!(
        gaps.iter().all(|gap| (gap - gaps[0]).abs() < 1.),
        "a blank band between paragraphs: {gaps:?}"
    );
}

#[gpui::test]
fn qa73_drop_at_350_687_without_a_draw_lands_in_p5(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA73_TALENT);
    // QA loads at the browser's default size, then sets 1440x900 after load.
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p5, _) = blocks[4];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(px(600.), px(560.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // No draw between the events: the cached rows still hold the first gap.
    let pointer = point(px(350.), px(687.));
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(target.block, p5, "QA's (350, 687) is P5 in the held layout");
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, p5).starts_with("built "),
        "the run lands at P5's start: {:?}",
        body_text(&ws, cx, p5)
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa73_drop_at_905_640_without_a_draw_lands_in_p4(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA73_TALENT);
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p4, _) = blocks[3];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(px(700.), px(560.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // No draw between the events: the cached rows still hold the first gap.
    let pointer = point(px(905.), px(640.));
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(target.block, p4, "QA's (905, 640) is P4 in the held layout");
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, p4).ends_with(" built"),
        "the run lands at P4's end: {:?}",
        body_text(&ws, cx, p4)
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa71_release_at_p5_start_lands_in_p5(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA71_TALENT);
    draw(cx, &ws, (1440., 1400.));
    // QA sets the viewport after load: change it again before the drag.
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 1400.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p5, _) = blocks[4];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the whole word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 1400.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    // QA's (350, 687) is the start of P5 in its 1440 layout; this worktree
    // lays the note out a few rows differently, so take it from painted text.
    let pointer = caret_point(&ws, cx, p5, 0) + point(px(0.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 1400.));
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(
        target.block, p5,
        "the gap and the target are in paragraph 5"
    );
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(
        body_text(&ws, cx, p5).starts_with("built "),
        "the drop lands at the start of paragraph 5: {:?}",
        body_text(&ws, cx, p5)
    );
    crate::design::motion::set_test_level(None);
}

/// A neighbour writes the look between the painted word under the pointer and
/// the drop that answers it. The drop must still be the edge of that word and
/// the gap must still open at it.
#[gpui::test]
/// Same-block drag, slot with room after it: the carried words are painted
/// at the opening's own place (on the slot's row, right of the slot word),
/// and the paragraph tail follows the carried last word. A pointer anchor
/// put the run `grab_in_word` left of the slot and the tail could not follow.
/// Same-block drag at a row-end slot: the opening starts after the row's last
/// glyph (`position_for` would move it to the next row's start), and the
/// carried run takes the same rows the drop will.
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_horizontal_move_does_not_scroll(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five\n\nsecond paragraph six seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let row = caret_point(&ws, cx, b, 0);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let before = scroll_top(&ws, cx);
    for i in 0..16 {
        let x = row.x + px(i as f32 * 12.);
        let target = point(x, row.y + px(6.));
        cx.simulate_mouse_move(
            target,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1200., 800.));
        assert_eq!(
            scroll_top(&ws, cx),
            before,
            "a horizontal move never scrolls"
        );
    }
}

/// No held text drag must not look up a block's page row: the lookup scans every page row, and
/// a table cell is never a row, so it ran the whole document per cell per frame on the scroll
/// path (plan §14 follow-up). Counts lookups, never times.
#[gpui::test]
fn a_table_draw_without_a_text_drag_looks_up_no_page_rows(cx: &mut TestAppContext) {
    let mut text = String::from("# N\n\n| a | b |\n|---|---|\n| c | d |\n\n");
    for i in 0..400 {
        text.push_str(&format!("paragraph {i} with a few words on the page\n\n"));
    }
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.cache
                .borrow()
                .iter()
                .any(|(id, _)| e.core.text_of(*id).is_some_and(|t| t.text == "c"))
        }),
        "the table's cells were drawn"
    );
    let _ = crate::editor::take_row_lookups();
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1200., 800.));
    let lookups = crate::editor::take_row_lookups();
    assert_eq!(
        lookups, 0,
        "with no text drag the drag paint shift must not resolve a page row"
    );
}

/// A block drag drop shows the same "Moved · Undo" toast (design-notes 11.6: "Dropping
/// shows Moved · Undo"), and its Undo puts the blocks back.
#[gpui::test]
fn block_drag_drop_shows_moved_undo_toast_that_undoes_the_move(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three\n\nsix seven eight\n");
    draw(cx, &ws, (1200., 800.));
    let order = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        text_blocks(ws, cx)
            .iter()
            .map(|(id, _)| body_text(ws, cx, *id))
            .collect::<Vec<_>>()
    };
    let before = order(&ws, cx);
    assert_eq!(before.len(), 2, "two paragraphs: {before:?}");
    let (first, _) = text_blocks(&ws, cx)[0];
    let (second, second_len) = text_blocks(&ws, cx)[1];
    // The handle paints for the hovered block, as a resting pointer leaves it.
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.hover = Some(first);
            e.typing = false;
            cx.notify();
        });
    });
    draw(cx, &ws, (1200., 800.));
    let handle = cx
        .debug_bounds("block-handle")
        .expect("the handle is drawn");
    // The grip half of the handle (its left 21 px is the plus, which opens the add menu).
    let grip = handle.origin + gpui::point(px(32.), px(13.));
    // Past the second paragraph: the drop probe rides `pointer - grab` (the press sits
    // on the first line now), so landing the pointer 10 px into the neighbour's line
    // probes its upper half and drops back in the original slot.
    let target = caret_point(&ws, cx, second, second_len) + point(px(20.), px(34.));
    cx.simulate_mouse_down(grip, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let after = order(&ws, cx);
    assert_ne!(after, before, "the block moved: {before:?} -> {after:?}");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Moved"),
        "the block drop shows the Moved toast: {titles:?}"
    );
    let clicked = ws.update_in(cx, |_, window, cx| {
        crate::design::toast::click_action(window, cx, "Undo")
    });
    assert!(clicked, "the Moved toast offers Undo");
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        order(&ws, cx),
        before,
        "the toast's Undo puts the blocks back"
    );
    crate::design::motion::set_test_level(None);
}

/// The first column draws the table's left border: its words still have the room every other
/// column's have, so "Column 1" does not break where "Column 2" fits.
#[gpui::test]
fn a_tables_first_column_has_the_room_of_the_others(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\n| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n| a | b | c |\n",
    );
    draw(cx, &ws, (1200., 800.));
    let widths = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        e.core
            .units()
            .iter()
            .filter(|u| u.scope.is_some())
            .take(3)
            .map(|u| cache.get(&u.id).expect("a header cell").bounds.size.width)
            .collect::<Vec<_>>()
    });
    assert_eq!(widths[0], widths[1], "{widths:?}");
}
