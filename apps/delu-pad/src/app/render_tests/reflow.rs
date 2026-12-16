//! Animated re-wrap, resize, cached margins and ink fades.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    REFLOW_NOTE, assert_rewrap_fades, body_text, cancel_reflow, caret_point, column_and_fade, draw,
    forced_frame, frame, open_reflow_note, open_with_text, painted_glyphs_at, plain_frame,
    reflow_state, select_text, settle_open, text_block, text_drag_active, v4_hold_cross,
};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};

/// (units gliding, the largest painted offset, the largest row shift).
fn reflow_paint(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (usize, f32, f32) {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_paint_debug())
            .unwrap_or((0, 0., 0.))
    })
}

/// The owner's sidebar landing: the slide runs as before, and when the room lands the text's new
/// wrap is registered and every word glides from its old place to the new one over several
/// frames, never in one; the state is gone the frame it lands.
#[gpui::test]
fn the_sidebar_landing_reflows_the_words(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        sidebar_landing_at(cx, width);
    }
}

fn sidebar_landing_at(cx: &mut TestAppContext, width: f32) {
    let (ws, cx) = open_reflow_note(cx, width);
    eprintln!(
        "landing start {width}: switch {}",
        crate::design::motion::reflow_animates()
    );
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut landed = false;
    for ms in (0..=336).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        if !crate::delu_mobile::metrics::sidebar_moving() {
            landed = true;
            break;
        }
    }
    assert!(landed, "{width}: the sidebar did not land");
    let (_, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        change.is_some() && blocks > 0 && units > 0 && by > 1.,
        "{width}: the landing registered no word glide: change {change:?}, rows {blocks}, units {units}, offset {by:.1} px"
    );
    // The frame the width changed paints its start; the frames after it step the legs.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    let mut last = by;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (active, _, _, _) = reflow_state(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "{width}: the glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
        if !active {
            break;
        }
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0,
        "{width}: the glide never landed: {blocks} rows kept"
    );
    assert!(
        moved_frames >= 3,
        "{width}: the glide took {moved_frames} frames"
    );
    crate::design::motion::freeze(None);
}

/// A window width step: the column's place and width change at once; the words keep their painted
/// place on that frame and glide to the new layout, ending exactly at it (at 1440 and 1000).
#[gpui::test]
fn a_window_width_step_glides_the_rewrap(cx: &mut TestAppContext) {
    for (from, to) in [(1440., 1000.), (1000., 1440.)] {
        window_width_step(cx, from, to);
    }
}

fn window_width_step(cx: &mut TestAppContext, from: f32, to: f32) {
    let (ws, cx) = open_reflow_note(cx, from);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (to, 900.));
    let (_, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        change.is_some() && blocks > 0 && units > 0 && by > 1.,
        "{from}->{to}: the step registered no word glide: change {change:?}, rows {blocks}, units {units}, offset {by:.1} px"
    );
    let mut last = by;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "{from}->{to}: the glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0,
        "{from}->{to}: the glide never landed"
    );
    assert!(
        moved_frames >= 3,
        "{from}->{to}: the glide took {moved_frames} frames"
    );
    crate::design::motion::freeze(None);
}

/// A drag of the window's edge in steps inside the settle window: the first step glides,
/// the next ones snap to the live wrap with no glide table and no frame asked for (the
/// owner's glitching text), and one settled step after a still window glides exactly once.
#[gpui::test]
fn a_continuous_resize_snaps_until_the_width_settles(cx: &mut TestAppContext) {
    let (ws, cx) = open_reflow_note(cx, 1440.);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1380., 900.));
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        by > 1. && units > 0,
        "the burst's first step lost its glide: {units} units, {by:.1} px"
    );
    for (step, width) in [1300., 1200., 1100., 1000.].into_iter().enumerate() {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(
            16 * (step as u64 + 1),
        )));
        draw(cx, &ws, (width, 900.));
        let (active, blocks, change, _) = reflow_state(&ws, cx);
        let (units, by, _) = reflow_paint(&ws, cx);
        assert!(
            !active && blocks == 0 && change.is_none() && units == 0 && by == 0.,
            "the step to {width} restarted a glide inside the stream: {change:?}, {units} units, {by:.1} px"
        );
    }
    // One settled step after a still window: a single frame paints the glide's start, and
    // the frames after it land exactly once, asking for nothing at rest.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(264)));
    cx.simulate_resize(size(px(1440.), px(900.)));
    frame(&ws, cx);
    let (_, blocks, change, _) = reflow_state(&ws, cx);
    let (units, _, _) = reflow_paint(&ws, cx);
    assert!(
        change.is_some() && blocks > 0 && units > 0,
        "the settled step started no glide: {change:?}, {units} units"
    );
    // At the frozen start the legs paint their `from` places again (at 264 ms they are
    // already landed in value, though the table is still registered).
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    frame(&ws, cx);
    let (_, by, _) = reflow_paint(&ws, cx);
    assert!(by > 1., "the settled glide paints no offset: {by:.1} px");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    let mut last = by;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "the settled glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the settled glide never landed");
    assert!(
        moved_frames >= 3,
        "the settled glide took {moved_frames} frames"
    );
    crate::design::motion::freeze(None);
}

/// Motion off (and reduced motion): the new wrap is laid out and painted at once, with no glide
/// and no frame asked for.
#[gpui::test]
fn a_reflow_snaps_with_motion_off(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_reflow_note(cx, 1440.);
    draw(cx, &ws, (1000., 900.));
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none() && units == 0 && by == 0.,
        "Off animated the re-wrap: {change:?}, {units} units, {by:.1} px"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
}

fn open_reflow_note_with_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    width: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, text);
    crate::design::motion::set_reflow_for_test(true);
    ws.update(cx, |w, _cx| {
        w.sidebar_width = 800.;
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (width, 900.));
    draw(cx, &ws, (width, 900.));
    settle_open(&ws, cx);
    (ws, cx)
}

/// The re-wrap's own frame cost, measured and asserted against budgets below (debug
/// guardrails; the release frame is the budget). Run with
/// `cargo test -p delu-pad --bin delu-pad frame_cost_of_a_reflow -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_of_a_reflow(cx: &mut TestAppContext) {
    let long = REFLOW_NOTE.repeat(12);
    for (name, text) in [("this note", REFLOW_NOTE), ("a long note", long.as_str())] {
        for width in [1440., 1000.] {
            reflow_frame_cost(cx, name, text, width);
        }
    }
}

fn reflow_frame_cost(cx: &mut TestAppContext, name: &str, text: &str, width: f32) {
    let (ws, cx) = open_reflow_note_with_text(cx, text, width);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    // The layout frame that re-wraps, then the glides after it. Both clocks, per
    // `FrameClocks`: CPU for the honest cost, wall minimum so a blocking frame
    // still fails. The layout frame is the best of three alternating draws (the
    // first re-wraps cold; a load spike in any one draw is never the minimum).
    let other = if width == 1440. { 1000. } else { 1440. };
    let (mut layout_cpu, mut layout_wall) = (f64::INFINITY, f64::INFINITY);
    for w in [other, width, other] {
        let clocks = super::FrameClocks::start();
        draw(cx, &ws, (w, 900.));
        let (cpu, wall) = clocks.elapsed();
        layout_cpu = layout_cpu.min(cpu.as_secs_f64() * 1000.);
        layout_wall = layout_wall.min(wall.as_secs_f64() * 1000.);
    }
    let mut draws_cpu = Vec::new();
    let mut draws_wall = Vec::new();
    for step in 0..32u64 {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(step * 8)));
        let clocks = super::FrameClocks::start();
        frame(&ws, cx);
        let (cpu, wall) = clocks.elapsed();
        draws_cpu.push(cpu.as_secs_f64() * 1000.);
        draws_wall.push(wall.as_secs_f64() * 1000.);
    }
    draws_cpu.sort_by(|a, b| a.total_cmp(b));
    let p95 = draws_cpu[(draws_cpu.len() * 95 / 100).min(draws_cpu.len() - 1)];
    let glide_wall_min = draws_wall.iter().copied().fold(f64::INFINITY, f64::min);
    println!(
        "{name} at {width}: re-wrap layout cpu {layout_cpu:.2} ms wall {layout_wall:.2} ms; glide cpu frames median {:.2} ms, p95 {p95:.2} ms, max {:.2} ms, wall min {glide_wall_min:.2} ms",
        draws_cpu[draws_cpu.len() / 2],
        draws_cpu[draws_cpu.len() - 1]
    );
    crate::design::motion::freeze(None);
    // Budgets asserted (A16-08): a glide frame is one frame in release; debug
    // guardrails are ~3x the measured debug p95 (~80 ms) and layout (~500 ms cold).
    let (glide_budget, layout_budget) = if cfg!(debug_assertions) {
        (250.0, 2000.0)
    } else {
        (16.0, 1000.0)
    };
    assert!(
        p95 <= glide_budget && glide_wall_min <= glide_budget,
        "{name} at {width}: glide cpu p95 {p95:.2} ms, wall min {glide_wall_min:.2} ms is over the {glide_budget} ms budget"
    );
    assert!(
        layout_cpu <= layout_budget && layout_wall <= layout_budget,
        "{name} at {width}: layout cpu {layout_cpu:.2} ms, wall {layout_wall:.2} ms is over the {layout_budget} ms budget"
    );
}

// ===== QA 70: the re-wrap's cached margin, Esc, Off and its frame cost =====

/// The margin cards are a cached view of their own (`AnyView::cached`): the re-wrap must notify it
/// on every frame it moves the card column, or the cards freeze at the glide's first paint, over
/// the text after a load and past the window's right edge at 1280 (web QA 70 F1 and F4).
#[gpui::test]
fn a_width_change_moves_the_margin_cards_and_lands_them(cx: &mut TestAppContext) {
    let text = include_str!(
        "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let cards: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| format!("mn-card-{}", c.id))
            .collect()
    });
    assert!(
        cards.len() >= 2,
        "a margin note to follow the text: {cards:?}"
    );
    // older than the arrival drift (D3): this walk is the re-wrap, not an entrance
    ws.update(cx, |w, _| {
        for c in &mut w.reader.cards {
            c.at -= 10_000;
        }
    });
    crate::design::motion::set_reflow_for_test(true);
    // One frame at the window's current size, drawing both the editor and the page that holds the
    // margin; the painted bounds are the frame's.
    let one = |cx: &mut VisualTestContext| -> (gpui::Bounds<gpui::Pixels>, Vec<gpui::Bounds<gpui::Pixels>>) {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let text = window
                .debug_bounds("page-text")
                .expect("the text column is drawn");
            let cards = cards
                .iter()
                .map(|id| window.debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn")))
                .collect();
            (text, cards)
        })
    };
    let (rest_text, rest_cards) = one(cx);
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .reflow_cards_x())
            .abs()
            < px(0.5),
        "the cards are at rest before a change"
    );
    for (i, card) in rest_cards.iter().enumerate() {
        assert!(
            (card.left() - (rest_text.right() + px(52.))).abs() < px(1.),
            "card {i} sits in the margin at rest: {card:?} against the text {rest_text:?}"
        );
    }
    // The step: 1440 -> 1280 with the sidebar open. On the change frame the cards are clamped
    // to the window; the frames after it walk the column to the text's new right edge.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1280.), px(900.)));
    let (change_text, change_cards) = one(cx);
    assert!(
        (change_text.right() - rest_text.right()).abs() > px(10.),
        "the step changed the column: {rest_text:?} -> {change_text:?}"
    );
    // The window shrank under the old card column: on the glide's first frame it is clamped to
    // the pane's right edge rather than running past the window (web QA 72 N4).
    for (i, card) in change_cards.iter().enumerate() {
        assert!(
            card.right() <= px(1280.) + px(0.5),
            "card {i} runs past the window on the glide's first frame: {card:?}"
        );
    }
    let mut last: Vec<f32> = change_cards.iter().map(|b| f32::from(b.left())).collect();
    let state = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note").read(cx);
            (ed.follow_key(), f32::from(ed.reflow_cards_x()))
        })
    };
    let (mut last_key, mut last_cards_x) = state(cx);
    let mut moving_frames = 0;
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let (text, cards) = one(cx);
        let (key, cards_x) = state(cx);
        let mut moved = false;
        for (i, card) in cards.iter().enumerate() {
            let now = f32::from(card.left());
            assert!(
                now <= last[i] + 0.5,
                "card {i} went back at {ms} ms: {:.1} -> {now:.1}",
                last[i]
            );
            assert!(
                now >= f32::from(text.right()) - 0.5,
                "card {i} is over the text at {ms} ms: {card:?} against {text:?}"
            );
            assert!(
                card.right() <= px(1280.) + px(0.5),
                "card {i} runs past the window at {ms} ms: {card:?}"
            );
            moved |= last[i] - now > 0.5;
            last[i] = now;
        }
        if moved {
            moving_frames += 1;
            assert_ne!(
                key, last_key,
                "the cards moved at {ms} ms but the cached margin's key did not change"
            );
        }
        assert!(
            cards_x == last_cards_x || key != last_key,
            "the card column moved at {ms} ms without a notify"
        );
        last_key = key;
        last_cards_x = cards_x;
    }
    assert!(
        moving_frames >= 3,
        "the cards jumped instead of following the text: {moving_frames} moving frames"
    );
    let (end_text, end_cards) = one(cx);
    for (i, card) in end_cards.iter().enumerate() {
        assert!(
            (card.left() - (end_text.right() + px(52.))).abs() < px(1.),
            "card {i} did not land on the text's new right edge: {card:?} against {end_text:?}"
        );
        assert!(
            card.right() <= px(1280.) + px(0.5),
            "card {i} runs past the window at 1280: {card:?}"
        );
    }
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "the re-wrap never landed: {blocks} rows, {change:?}"
    );
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .reflow_cards_x())
            .abs()
            < px(0.5),
        "the cards' offset is still nonzero after the landing"
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// QA 70 F2: Esc still cancels a carried run while the re-wrap is in play. The width change a
/// drag can meet mid-carry makes the re-wrap stand down; Esc must still reach the drag and no
/// edit may land.
#[gpui::test]
fn text_drag_escape_cancels_with_the_rewrap_after_a_width_change(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    crate::design::motion::set_reflow_for_test(true);
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    // The 300 ms hold before a press inside a selection may lift it.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is carried");
    // A width change while the pointer is down: the re-wrap stands down and the layout re-wraps.
    draw(cx, &ws, (1000., 800.));
    assert!(text_drag_active(&ws, cx), "the run stays carried");
    cx.simulate_keystrokes("escape");
    let before = body_text(&ws, cx, block);
    let mut ended = false;
    for _ in 0..120 {
        draw(cx, &ws, (1000., 800.));
        if !text_drag_active(&ws, cx) {
            ended = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    assert!(ended, "Escape did not cancel the carried run");
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Escape left the paragraph as it was"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "Escape made no edit"
    );
    crate::design::motion::set_reflow_for_test(false);
}

/// Motion Off must snap a re-wrap that is already in flight: the level can change while a glide
/// is pending (the page reads `?motion=off` after its first frames, or Settings is switched), and
/// Off may never leave a painted offset or a pile-up (QA 70 F3).
#[gpui::test]
fn motion_off_drops_a_rewrap_already_in_flight(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_reflow_note(cx, 1440.);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        active && blocks > 0 && change.is_some(),
        "the step registered no glide: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    frame(&ws, cx);
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, shift) = reflow_paint(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none() && units == 0 && by == 0. && shift == 0.,
        "Off kept a glide alive: {blocks} rows, {change:?}, {units} units, {by:.1} px, shift {shift:.1}"
    );
    // The next frame is the still layout, not a resumed glide.
    frame(&ws, cx);
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the glide came back after Off");
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// The re-wrap's first frame paints every word at its old place, not at the paragraph's origin:
/// at frozen age zero the paint table is the old wrap (QA 70 F3's pile-ups). The new wrap is
/// painted in the following frames and lands exactly on the still layout.
#[gpui::test]
fn the_first_frame_of_a_rewrap_paints_the_old_wrap(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1200., 900.));
    let (block, _) = text_block(&ws, cx);
    let old = painted_glyphs_at(&ws, cx, block, (1200., 900.));
    let old: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        old.into_iter().collect();
    assert!(old.len() > 20, "the paragraph's glyphs are painted");
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(900.)));
    // Retried only while the frame paints short of the paragraph (a deferred layout
    // landing a frame late); at the frozen age the first frame that paints it is the capture.
    let mut entries = Vec::new();
    for _ in 0..100 {
        gpui::start_glyph_probe();
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        entries = gpui::take_glyph_probe();
        let painted = entries
            .iter()
            .filter(|e| e.0 == block.0 && e.4 != usize::MAX && old.contains_key(&e.4))
            .count();
        if painted > 20 {
            break;
        }
    }
    let mut checked = 0;
    for (tag, _, _, _, index, origin, ..) in entries {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(was) = old.get(&index) else {
            continue;
        };
        assert!(
            (f32::from(origin.x) - f32::from(was.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(was.origin.y)).abs() < 1.5,
            "glyph {index} jumped on the first frame: {was:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "the first frame painted the paragraph: {checked}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// With motion Off no re-wrap table exists at all: a width change paints the new wrap on its
/// first frame, at the same positions the still layout gives (QA 70 F3: Off must snap).
#[gpui::test]
fn motion_off_snaps_the_words_to_their_new_places(cx: &mut TestAppContext) {
    // The still layout at 1000: the reference the snap must match (the re-wrap is off here, the
    // default); then back to 1200 with Motion Off and the production switch on, and the step.
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1000., 900.));
    let (block, _) = text_block(&ws, cx);
    let settled = painted_glyphs_at(&ws, cx, block, (1000., 900.));
    let settled: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        settled.into_iter().collect();
    draw(cx, &ws, (1200., 900.));
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.simulate_resize(size(px(1000.), px(900.)));
    let mut entries = Vec::new();
    for _ in 0..100 {
        gpui::start_glyph_probe();
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        entries = gpui::take_glyph_probe();
        let painted = entries
            .iter()
            .filter(|e| e.0 == block.0 && e.4 != usize::MAX && settled.contains_key(&e.4))
            .count();
        if painted > 20 {
            break;
        }
    }
    let mut checked = 0;
    for (tag, _, _, _, index, origin, ..) in entries {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(want) = settled.get(&index) else {
            continue;
        };
        assert!(
            (f32::from(origin.x) - f32::from(want.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(want.origin.y)).abs() < 1.5,
            "Off painted glyph {index} away from its new place: {want:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(checked > 20, "Off painted the paragraph at once: {checked}");
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "Off registered a glide: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

// ===== QA 72: the first frame of a viewport change, Off's follow-up frame, and a held drag =====

/// The first frame of a viewport change paints the page where the last frame had it: the new
/// layout is in place, but every word keeps its painted place and the glide starts from there.
/// The note's opening fade must not restart with the resize: its start lives with the window,
/// not the cached editor's element state (web QA 72 N1's dimmed, shifted first frame).
#[gpui::test]
fn a_viewport_change_paints_its_first_frame_where_the_last_one_was(cx: &mut TestAppContext) {
    let text = include_str!(
        "../../../../../platforms/web/delu-demo/Essays/A street is a room without a ceiling.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // The opening fade runs on the real clock; let it finish before freezing.
    std::thread::sleep(std::time::Duration::from_millis(250));
    draw(cx, &ws, (1440., 900.));
    let (block, _) = text_block(&ws, cx);
    let old = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let old: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        old.into_iter().collect();
    assert!(old.len() > 20, "the paragraph's glyphs are painted");
    let old_box = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    let arrive_start = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .expect("the note's opening fade has a start");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(900.)));
    // Every word still paints where the last frame painted it, over the new layout.
    // Retried only while the frame paints short of the paragraph (a deferred layout
    // landing a frame late); at the frozen age the first frame that paints it is the capture.
    let mut entries = Vec::new();
    for _ in 0..100 {
        gpui::start_glyph_probe();
        frame(&ws, cx);
        entries = gpui::take_glyph_probe();
        let painted = entries
            .iter()
            .filter(|e| e.0 == block.0 && e.4 != usize::MAX && old.contains_key(&e.4))
            .count();
        if painted > 20 {
            break;
        }
    }
    let new_box = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    assert!(
        (new_box.origin.x - (old_box.origin.x - px(32.))).abs() < px(0.5),
        "the change frame did not take the new column: {old_box:?} -> {new_box:?}"
    );
    let mut checked = 0;
    for (tag, _, _, _, index, origin, ..) in entries {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(was) = old.get(&index) else { continue };
        assert!(
            (f32::from(origin.x) - f32::from(was.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(was.origin.y)).abs() < 1.5,
            "glyph {index} jumped on the change frame: {was:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "the change frame painted the paragraph: {checked}"
    );
    // The opening fade kept the start it had: it is settled, not a 0.35 first frame.
    let start_now = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .expect("the note's opening fade has a start");
    assert_eq!(
        start_now, arrive_start,
        "the resize restarted the opening fade"
    );
    let opacity = crate::design::motion::note_arrive_frame(start_now).opacity;
    assert!(
        (opacity - 1.).abs() < 0.01,
        "the first frame after the resize dimmed the note: {opacity}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// On the frame a viewport change invalidates the editor's cached view it renders before the
/// measured wrapper reports, so the page's own viewport (the window, not the window less the
/// sidebar) must not be the fallback: the workspace records the pane width for that frame, and
/// the column lays out for it instead of 100 px to the right (web QA 72 N1).
#[gpui::test]
fn a_frame_without_a_measured_width_lays_out_for_the_pane(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1440., 900.));
    crate::delu_mobile::metrics::set_pane_w(640.);
    let width = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .debug_pane_width()
    });
    assert_eq!(width, 640., "the page viewport stood in for the pane");
}

/// A viewport change at a level with no glide still asks for the frame after it, so a frame
/// that laid out from the pre-resize width cannot keep the old narrow page (web QA 72 N5's
/// stale Off load).
#[gpui::test]
fn a_viewport_change_lays_out_even_with_no_motion(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1000., 900.));
    draw(cx, &ws, (1000., 900.));
    let narrow = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    cx.simulate_resize(size(px(1440.), px(900.)));
    frame(&ws, cx);
    // The resize frame asks for the one after it, at every level; the browser's loop delivers
    // it, and this test does the same. Off must not stay on the narrow layout (web QA 72 N5).
    let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(ran >= 1, "the resize frame asked for no follow-up");
    cx.update(|window, cx| {
        ws.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
    });
    let wide = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    assert!(
        (wide.origin.x - (narrow.origin.x + px(32.))).abs() < px(0.5),
        "the follow-up frame did not lay out at 1440: {narrow:?} -> {wide:?}"
    );
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "Off animated the resize: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// A held text drag owns the paint: a width change while the pointer is down re-wraps the words
/// but asks for no glide frame and applies no word offset, before and after the resize
/// (web QA 72 N3, QA 70 F2's stand-down).
#[gpui::test]
fn a_held_text_drag_never_starts_a_rewrap_glide(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    crate::design::motion::set_reflow_for_test(true);
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    // The 300 ms hold before a press inside a selection may lift it.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is carried");
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |e, _| e.reflow_requests_take());
        }
    });
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(800.)));
    for ms in [0u64, 8, 16, 32, 64, 120] {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        assert!(text_drag_active(&ws, cx), "the run stopped at {ms} ms");
        let (active, blocks, change, column) = reflow_state(&ws, cx);
        let (units, by, shift) = reflow_paint(&ws, cx);
        assert!(
            !active
                && blocks == 0
                && change.is_none()
                && units == 0
                && by == 0.
                && shift == 0.
                && column == 0.,
            "the re-wrap moved under the drag at {ms} ms: active {active}, {blocks} rows, {change:?}, {units} units, {by:.1} px, shift {shift:.1}, column {column:?}"
        );
    }
    let requests = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_requests_take())
            .unwrap_or(0)
    });
    assert_eq!(
        requests, 0,
        "the re-wrap asked for {requests} glide frames while held"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

// ===== QA 74: the first change after a load, Off's forced frame, the cold frame, a held drag =====
//
// The web's ResizeObserver asks for one frame with cached views re-rendered
// (`force_render`, vendor/zed/crates/gpui_web/src/window.rs), and a tab the compositor is not
// driving sends no other: QA 74 measured 0 frames in 6 s without a driver. These walk that one
// forced frame, without delivering the next-frame callbacks a test's loop would.

/// The first change after a load lands on the new layout and the note keeps its fade: the page
/// lays out for the pane on the frame the resize draws, and the words reach their new places on
/// the frames a frame loop delivers (web QA 74 N1). Nothing restarts the opening fade.
#[gpui::test]
fn a_first_change_after_a_load_lands_the_new_column_and_keeps_the_note_opaque(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    // The note opened before the clock was pinned: its fade is done by the change.
    std::thread::sleep(std::time::Duration::from_millis(200));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    forced_frame(cx, &ws, (1440., 900.));
    let (wide, _) = column_and_fade(&ws, cx);
    forced_frame(cx, &ws, (1000., 900.));
    let (landed, opacity) = column_and_fade(&ws, cx);
    assert_ne!(
        wide.origin.x, landed.origin.x,
        "the walk needs a column that moves"
    );
    assert_eq!(
        landed.origin.x,
        px(314.),
        "the change frame kept the wide pane: {landed:?}"
    );
    assert!(
        landed.origin.x + landed.size.width <= px(1000.),
        "the change frame lays the column out inside the window: {landed:?}"
    );
    assert!(
        (opacity - 1.).abs() < 0.01,
        "the first frame after the load restarted the note's fade: {opacity}"
    );
    // The frames a browser's loop delivers walk the words to the new places and land them.
    let mut landed_frames = 0;
    for ms in (0..=200).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        draw(cx, &ws, (1000., 900.));
        let (active, blocks, change, column) = reflow_state(&ws, cx);
        let _ = active;
        let _ = blocks;
        if change.is_none() && column == 0. {
            landed_frames += 1;
            break;
        }
    }
    assert!(
        landed_frames > 0,
        "the re-wrap never landed after the change"
    );
    let (_, landed_opacity) = column_and_fade(&ws, cx);
    assert!(
        (landed_opacity - 1.).abs() < 0.01,
        "the note dimmed under the landed change: {landed_opacity}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// A settled re-wrap asks for nothing: a change that only moves the text column (1440 to 1280
/// both hold the 620 column, no sidebar) registers uniform x legs for the move, lands on the
/// real clock, and ten idle frames after it ask for no frame and leave no table behind — a leg
/// with nothing to carry must not keep `frame` saying moving (web QA 74's follow-up: 10 draws a
/// second on an idle page after a resize).
#[gpui::test]
fn a_settled_rewrap_asks_for_no_frames(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    crate::design::motion::set_reflow_for_test(true);
    // No sidebar: 1440 and 1280 then share the 620 column and only its place moves.
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // The settled precondition: forget the open's change timing, so the resize below is
    // one settled step and not a follow-up inside the open's stream window.
    cancel_reflow(&ws, cx);
    cx.simulate_resize(size(px(1280.), px(900.)));
    frame(&ws, cx);
    let (_, _, change, _) = reflow_state(&ws, cx);
    assert!(
        change == Some((620., 620.)),
        "a column-only move registers a (width, width) change for the uniform x legs: {change:?}"
    );
    // The glide's frames, on the real clock (the legs age in real time in the app too).
    std::thread::sleep(std::time::Duration::from_millis(250));
    frame(&ws, cx);
    let (active, blocks, change, column) = reflow_state(&ws, cx);
    let legs = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_legs_debug())
            .unwrap_or((0, 0, 0, 0))
    });
    assert!(
        !active && blocks == 0 && change.is_none() && column == 0.,
        "the settled change never cleared: active {active}, {blocks} rows, change {change:?}, column {column:?}, legs (units, waiting, calls, moving) {legs:?}"
    );
    // Ten idle frames, nothing else changing. The glide's own requests are taken first: the walk
    // above is what they were for.
    ws.read_with(cx, |w, cx| {
        if let Some(editor) = &w.editor {
            editor.read(cx).reflow_requests_take();
        }
    });
    let mut requests = 0;
    for tick in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        requests += ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_requests_take())
                .unwrap_or(0)
        });
        let (active, blocks, _, column) = reflow_state(&ws, cx);
        assert!(
            !active && blocks == 0 && column == 0.,
            "idle tick {tick} (callbacks {ran}): the settled re-wrap is still moving: active {active}, {blocks} rows, column {column:?}"
        );
    }
    assert_eq!(requests, 0, "a settled re-wrap asked for {requests} frames");
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// At Off a viewport change lands on its own forced frame: cached views are re-rendered, the page
/// takes the new pane, and no follow-up frame is asked for (web QA 74 N5). The widths share a
/// margin shape, so the margin has nothing to re-render and the frame asked for is the page's.
#[gpui::test]
fn a_viewport_change_at_off_lands_on_its_forced_frame_with_no_follow_up(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    // No sidebar: the walk is about the page's own frame. An open sidebar beside a narrow window
    // makes the app widen the window (a docked page's minimum), a frame request of its own.
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let wide = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");

    forced_frame(cx, &ws, (1280., 900.));
    let landed = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    assert_ne!(
        landed.origin.x, wide.origin.x,
        "the page kept the wide pane"
    );
    assert!(
        landed.origin.x + landed.size.width <= px(1280.),
        "the forced frame did not lay out for the new window: {landed:?}"
    );
    // The page asked for no frame after it. Other chrome (the loading cover's fade, a slide) runs
    // on the real clock and may ask for its own frames at any time, so the count is the re-wrap's:
    // the viewport-change request this removed went through the window, and the web probe's
    // `followup_requested` is what watches that one (web QA 74 N5).
    let (active, blocks, change, column) = reflow_state(&ws, cx);
    let requests = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_requests_take())
            .unwrap_or(0)
    });
    assert!(
        !active && blocks == 0 && change.is_none() && column == 0. && requests == 0,
        "the resize frame started a re-wrap: active {active}, {blocks} rows, change {change:?}, column {column:?}, {requests} frame requests"
    );
    // A second frame paints the same layout: the forced frame was the landed frame.
    draw(cx, &ws, (1280., 900.));
    let settled = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    assert_eq!(
        settled.origin.x, landed.origin.x,
        "the layout moved after the forced frame"
    );
    crate::design::motion::set_test_level(None);
}

/// The cold frame: a page opened, then its first resize at Off. It lays out and shapes only what
/// is on screen, inside one frame's budget (web QA 74 N6). One cold frame cannot be re-timed
/// warm, so the scenario runs five times at five widths the process has not shaped this note
/// at, and the minimum of the five is the cold frame's intrinsic cost (`FrameClocks`): a
/// fixed per-frame cost raises every repetition. The wall minimum is the same assert on the
/// wall clock, so a cold frame that blocks instead of working still fails.
#[gpui::test]
fn a_cold_open_and_first_resize_at_off_stays_inside_one_frame(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let mut cpu_ms: Vec<f64> = Vec::new();
    let mut wall_ms: Vec<f64> = Vec::new();
    for width in [1000., 1100., 900., 1200., 1300.] {
        let (ws, cx) = open_with_text(cx, REFLOW_NOTE.repeat(6).as_str());
        let _load = forced_frame(cx, &ws, (1440., 900.));
        let (cpu, wall) = forced_frame(cx, &ws, (width, 900.));
        cpu_ms.push(cpu);
        wall_ms.push(wall);
    }
    crate::design::motion::set_test_level(None);
    let cpu_min = cpu_ms.iter().copied().fold(f64::INFINITY, f64::min);
    let wall_min = wall_ms.iter().copied().fold(f64::INFINITY, f64::min);
    println!("cold forced frames at Off: cpu {cpu_ms:?} ms, wall {wall_ms:?} ms");
    // The line is unchanged: the release web budget (8.3 ms) plus room for a debug build,
    // and it still catches the 68 to 167 ms these frames cost before (web QA 74 N6). A
    // single wall sample read 50.7 ms for a 1.9 ms frame in the loaded gate run; the
    // minimum over five cold repetitions reads the frame, not the scheduler.
    assert!(
        cpu_min < 40.0 && wall_min < 40.0,
        "the cold forced frame is over a 120 Hz frame even uncontended \
         (best cpu {cpu_min:.2} ms, best wall {wall_min:.2} ms of cpu {cpu_ms:?}, wall {wall_ms:?})"
    );
}

/// A block taller than the page paints the rows under the viewport mask only, and the layout
/// keeps the whole map: the caret, IME, find, Vim and `apply_reveal` still answer an offset
/// outside the window, which is the invariant the window may not take away. Phase 2 of
/// `docs/plans/note-page-element.md`.
#[gpui::test]
fn a_tall_paragraph_paints_the_viewports_rows_and_keeps_the_whole_map(cx: &mut TestAppContext) {
    let line = "the page lays its rows out twice a frame when nothing measures them. ";
    let (ws, cx) = open_with_text(cx, &format!("# Tall\n\n{}\n", line.repeat(400)));
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    // Into the middle of the block: its top is above the viewport, its end below it.
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.page.scroll_by(px(1200.));
                cx.notify();
            });
        }
    });
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the paragraph was laid out");
        let view = e.page.viewport_bounds();
        let rows = &l.rows;
        assert!(
            l.total_rows > 80,
            "the paragraph is tall: {} rows",
            l.total_rows
        );
        let win = l.window.expect("the page windows a tall block");
        assert!(
            win.count > 0 && win.count < l.total_rows,
            "{win:?} of {}",
            l.total_rows
        );
        // Phase 2b: the built map is the window's rows plus the page's overdraw; the painted
        // range is the mask's rows inside them.
        assert!(l.rows.len() >= win.count, "the built rows cover the window");
        assert!(
            l.rows.len() < l.total_rows,
            "the map is a slice, not the block"
        );
        assert_eq!(l.window_range(), win.first..win.first + win.count);
        assert!(win.first > 0, "the top of the block is above the window");
        // The painted range is the mask's rows; the built range may start above it (the
        // page's overdraw) and end below it.
        let paint_start = win.first - l.first_row;
        let paint_end = paint_start + win.count;
        assert!(
            l.bounds.top() + rows[paint_start].y + rows[paint_start].h > view.top(),
            "the first painted row shows"
        );
        assert!(
            l.bounds.top() + rows[paint_end - 1].y < view.bottom(),
            "the last painted row shows"
        );
        // Off the window the row is virtual; a plain paragraph's rows are exact: offset 0 is
        // the block's first row, above the viewport, not clamped into the window
        // (`apply_reveal` scrolls from this y).
        let at = l.position_for(0);
        assert!(
            (at.y - l.bounds.top()).abs() < px(0.05),
            "off-window position moved: {at:?} vs {:?}",
            l.bounds.top()
        );
        assert!(at.y < view.top(), "offset 0 was clamped into the window");
        // The row lookup and the built rows agree: every window row's start maps to it.
        for r in rows.iter() {
            for offset in [r.range.start, r.range.end.saturating_sub(1)] {
                let at = l.position_for(offset);
                assert!(
                    (at.y - (l.bounds.top() + r.y + r.base_dy)).abs() < px(0.05),
                    "offset {offset} drew at {at:?}, row {} at {:?}",
                    r.hard,
                    l.bounds.top() + r.y
                );
            }
        }
        // A selection over the whole block paints the visible rows only.
        let rects = l.rects_for(0..len);
        assert!(!rects.is_empty());
        assert!(
            rects
                .iter()
                .all(|r| r.bottom() > view.top() - px(1.) && r.top() < view.bottom() + px(1.)),
            "a selection rect outside the window was painted"
        );
    });
}

/// A phone note at rest asks for no frames of its own. The emulator measured 57 fps with a note
/// open and nothing changing (CONSTITUTION Article 2: no work at rest), so the walk this pins is
/// the phone's own: open a note at 390 x 844 under a finger, raise the keyboard over it as a tap
/// into the text does, focus the note and put the caret in its body, then leave it — the keyboard
/// goes and the caret's blink stops with the focus, as it does when the finger leaves the note.
/// The open's fades and any glide then land on the real clock (the app's legs age in real time
/// too), and ten more ticks of the frame clock with nothing else changing must run no next-frame
/// callback the page asked for and no re-wrap request.
///
/// The caret's blink is deliberately not in the walk: it is a 10 s animation of its own, and the
/// emulator's app drew twice a second while it ran and then nothing (measured 8 Dec 2026).
#[gpui::test]
fn a_settled_phone_note_asks_for_no_frames(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(0.);
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (390., 844.));
    // The keyboard comes up over the open note, as it does when the note is tapped into on a
    // phone: the page lays out again at the shorter height.
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    // The note is focused with the caret in its body and the keyboard up: the state the emulator
    // showed drawing at rest.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let end = e.core.text_of(block).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    // Left alone: the keyboard goes, the window loses the focus (so the blink's next half breaks
    // off), and the open's fade and any glide land.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, cx| {
        window.blur(cx);
        window.refresh();
    });
    draw(cx, &ws, (390., 844.));
    std::thread::sleep(std::time::Duration::from_millis(600));
    draw(cx, &ws, (390., 844.));
    // Frames still owed by the settle itself, bounded: the walk below starts from rest.
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    ws.read_with(cx, |w, cx| {
        if let Some(editor) = &w.editor {
            editor.read(cx).reflow_requests_take();
        }
    });
    let mut reflow = 0;
    for tick in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let state = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_debug())
                .unwrap_or((false, 0, None, gpui::px(0.), std::time::Duration::ZERO))
        });
        reflow += ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_requests_take())
                .unwrap_or(0)
        });
        assert_eq!(
            ran, 0,
            "idle tick {tick}: the page asked for a frame (re-wrap {state:?})"
        );
    }
    assert_eq!(reflow, 0, "the settled re-wrap asked for {reflow} frames");
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The fade law itself: full on either row, gone between them, never rising away from a row.
#[test]
fn an_ink_fade_is_full_on_its_rows_and_gone_between_them() {
    use crate::design::motion::ink_fade;
    let row = 31.;
    assert_eq!(ink_fade(0., 0., 31., row), 1., "full on the old row");
    assert_eq!(ink_fade(31., 0., 31., row), 1., "full on the new row");
    assert_eq!(ink_fade(0., 0., 0., row), 1., "a word that keeps its row");
    let mid = ink_fade(15.5, 0., 31., row);
    assert!(mid <= 0.05, "halfway between two rows: {mid}");
    assert!(
        [8., 12., 15.5, 18., 23.]
            .into_iter()
            .map(|y| ink_fade(y, 0., 31., row))
            .collect::<Vec<_>>()
            .windows(2)
            .all(|w| w[0] >= w[1]),
        "the ink only falls as a word leaves a row"
    );
    let quarter = ink_fade(7.75, 0., 31., row);
    assert!((0.04..=0.06).contains(&quarter), "a quarter row: {quarter}");
}

#[gpui::test]
fn a_rewrap_fades_line_changing_words_by_position(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (ws, cx) = open_reflow_note(cx, 1440.);
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    for ms in [0u64, 16, 32, 48, 80, 120, 152] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        assert_rewrap_fades(&ws, cx, ms);
    }
    // The glides land on time on the table: nothing left, no ink under one.
    motion::freeze(Some(std::time::Duration::from_millis(168)));
    frame(&ws, cx);
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the fade table outlived its 160 ms");
    // Off draws the new wrap at once: no table, so no ink under 1.
    motion::set_test_level(Some(motion::Level::Off));
    draw(cx, &ws, (1440., 900.));
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "Off kept a fade table");
    motion::set_test_level(None);
    motion::freeze(None);
}

// ===== Per-glyph stream re-wrap (variant G, docs/plans/glyph-flow.md slice 1) =====

fn stream_glyphs_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<crate::editor::text::GlyphPaint> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_glyphs_debug(block))
            .unwrap_or_default()
    })
}

fn stream_words_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(
    std::ops::Range<usize>,
    gpui::Point<gpui::Pixels>,
    f32,
    f32,
    f32,
    f32,
    f32,
)> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_units_debug(block))
            .unwrap_or_default()
    })
}

type OriginMap = std::collections::HashMap<usize, (f32, f32)>;

fn origin_map(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) -> OriginMap {
    painted_glyphs_at(ws, cx, block, size)
        .into_iter()
        .map(|(i, b)| (i, (f32::from(b.origin.x), f32::from(b.origin.y))))
        .collect()
}

fn median_f(mut v: Vec<f32>) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// Painted glyph places in paragraph coordinates: the window origin of a glyph's word is the
/// median probe-minus-table offset over that word's glyphs (the greedy wrap can differ from
/// the laid wrap by a row for a word, which a per-word origin absorbs).
fn para_points(glyphs: &[crate::editor::text::GlyphPaint], map: &OriginMap) -> OriginMap {
    let mut by_unit: std::collections::HashMap<usize, Vec<(f32, f32)>> =
        std::collections::HashMap::new();
    for g in glyphs {
        if let Some(p) = map.get(&g.range.start) {
            by_unit.entry(g.unit).or_default().push((
                p.0 - (f32::from(g.laid_at.x) + f32::from(g.by.x)),
                p.1 - (f32::from(g.laid_at.y) + f32::from(g.by.y)),
            ));
        }
    }
    assert!(
        !by_unit.is_empty(),
        "no glyph of the table painted ({} glyphs, {} probed)",
        glyphs.len(),
        map.len()
    );
    let origins: std::collections::HashMap<usize, (f32, f32)> = by_unit
        .iter()
        .map(|(u, offs)| {
            (
                *u,
                (
                    median_f(offs.iter().map(|o| o.0).collect()),
                    median_f(offs.iter().map(|o| o.1).collect()),
                ),
            )
        })
        .collect();
    let mut out = OriginMap::new();
    for g in glyphs {
        if let (Some(p), Some(o)) = (map.get(&g.range.start), origins.get(&g.unit)) {
            out.insert(g.range.start, (p.0 - o.0, p.1 - o.1));
        }
    }
    out
}

fn dist_seg(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 < 1e-6 {
        0.
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0., 1.)
    };
    let (qx, qy) = (a.0 + dx * t, a.1 + dy * t);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

/// The §3 limits on one frozen sample; returns true when a line-changing word's glyphs
/// spread past their shaped distance (the positive control: G painted, B cannot).
#[allow(clippy::too_many_arguments)]
fn assert_stream_sample(
    label: &str,
    glyphs: &[crate::editor::text::GlyphPaint],
    words: &[(
        std::ops::Range<usize>,
        gpui::Point<gpui::Pixels>,
        f32,
        f32,
        f32,
        f32,
        f32,
    )],
    para: &OriginMap,
    rest: &OriginMap,
    lh: f32,
    exempt_seen: &mut std::collections::HashMap<(usize, usize), u32>,
) -> bool {
    let mut exempt_now: Vec<(usize, usize)> = Vec::new();
    assert!(!glyphs.is_empty(), "{label}: the stream table never built");
    let mut spread_seen = false;
    let line_changing = |g: &crate::editor::text::GlyphPaint| {
        (f32::from(g.to_at.y) - f32::from(g.from_at.y)).abs() >= 0.5
    };
    for g in glyphs {
        let Some(p) = para.get(&g.range.start) else {
            continue;
        };
        let from = (f32::from(g.from_at.x), f32::from(g.from_at.y));
        let to = (f32::from(g.to_at.x), f32::from(g.to_at.y));
        if !line_changing(g) {
            continue;
        }
        // L3 bounds, in the folded space the legs now run in: the column move is inside
        // `from_at`/`edge_from`, so the corridor's own x extent (its start, its target, its
        // two edges and the up-corridor's 0) is the bound, not the bare column width.
        let xmax = g.edge_from.max(g.edge_to).max(from.0).max(to.0);
        let xmin = g.edge_from.min(g.edge_to).min(from.0).min(to.0).min(0.);
        assert!(
            p.0 >= xmin - 1.5 && p.0 <= xmax + 1.5,
            "{label}: glyph {:?} past its corridor at {p:?} (x {xmin}..{xmax})",
            g.range
        );
        assert!(
            p.1 >= from.1.min(to.1) - 1.5 && p.1 <= from.1.max(to.1) + 1.5,
            "{label}: glyph {:?} off its rows at {p:?}",
            g.range
        );
        // L1 on-path: the painted place sits on the stream polyline, and within 2.5 px of
        // the recomputed stream point for the word leg's current offset.
        let dip = (lh * 0.5).min((to.1 - from.1).abs() * 0.5);
        let pts = if to.1 > from.1 {
            [
                from,
                (from.0, from.1 + dip),
                (g.edge_from, from.1 + dip),
                (g.edge_to, to.1 - dip),
                (to.0, to.1 - dip),
                to,
            ]
        } else {
            [
                from,
                (from.0, from.1 - dip),
                (0., from.1 - dip),
                (0., to.1 + dip),
                (to.0, to.1 + dip),
                to,
            ]
        };
        let dpath = (0..5)
            .map(|i| dist_seg(*p, pts[i], pts[i + 1]))
            .fold(f32::MAX, f32::min);
        assert!(
            dpath <= 1.5,
            "{label}: glyph {:?} {dpath:.2} px off its stream path at {p:?}",
            g.range
        );
        if let Some(w) = words.get(g.unit) {
            let word_delta = (
                f32::from(g.from_word.x) - (to.0 - f32::from(g.dx)),
                f32::from(g.from_word.y) - to.1,
            );
            let word_remaining = (
                f32::from(g.laid_at.x) + f32::from(w.1.x) - to.0,
                f32::from(g.laid_at.y) + f32::from(w.1.y) - to.1,
            );
            let len2 = word_delta.0 * word_delta.0 + word_delta.1 * word_delta.1;
            let frac = if len2 < 0.25 {
                0.
            } else {
                ((word_remaining.0 * word_delta.0 + word_remaining.1 * word_delta.1) / len2)
                    .clamp(0., 1.)
            };
            let remaining = ((from.0 - to.0) * frac, (from.1 - to.1) * frac);
            let expect = crate::design::motion::stream_point(
                from,
                to,
                remaining,
                g.edge_from,
                g.edge_to,
                lh,
            );
            let d = ((p.0 - expect.0).powi(2) + (p.1 - expect.1).powi(2)).sqrt();
            assert!(
                d <= 2.5,
                "{label}: glyph {:?} {d:.2} px from its stream point {expect:?} at {p:?}",
                g.range
            );
        }
        // L2 ink (slice 1b): stream_ink at the painted y — full on a row, the 0.40
        // corridor floor beyond ¼ row (probe y noise moves the fade a little, hence
        // the tolerance).
        let expected = crate::design::motion::stream_ink(p.1, from.1, to.1, lh);
        assert!(
            (g.opacity - expected).abs() <= 0.12,
            "{label}: glyph {:?} ink {} vs stream_ink {expected:.3} at y {:.1}",
            g.range,
            g.opacity,
            p.1
        );
    }
    // L4/L5 on consecutive clusters of one word.
    for pair in glyphs.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.unit != b.unit {
            continue;
        }
        let (Some(pa), Some(pb), Some(ra), Some(rb)) = (
            para.get(&a.range.start),
            para.get(&b.range.start),
            rest.get(&a.range.start),
            rest.get(&b.range.start),
        ) else {
            continue;
        };
        let rest_gap = (rb.0 - ra.0).abs();
        if line_changing(a) || line_changing(b) {
            // Positive control (every pair, rest guard or not): a word glide keeps
            // neighbours at their shaped distance all glide; the stream path moves
            // them through it (neighbours converge toward the wrap, then re-separate
            // on the return leg), so mid-glide distance departs from shaped by >25%.
            let ta = (
                f32::from(a.laid_at.x) + f32::from(a.by.x),
                f32::from(a.laid_at.y) + f32::from(a.by.y),
            );
            let tb = (
                f32::from(b.laid_at.x) + f32::from(b.by.x),
                f32::from(b.laid_at.y) + f32::from(b.by.y),
            );
            let tdist = ((tb.0 - ta.0).powi(2) + (tb.1 - ta.1).powi(2)).sqrt();
            let shaped0 = (f32::from(b.dx) - f32::from(a.dx)).abs();
            if shaped0 > 1. && (tdist - shaped0).abs() > 0.25 * shaped0 {
                spread_seen = true;
            }
        }
        if rest_gap <= 1. || (rb.1 - ra.1).abs() > 1. {
            continue;
        }
        if line_changing(a) || line_changing(b) {
            // L4/spread read the table's painted places (laid + by): the stream geometry
            // itself. The probe adds the laid line's own advance differences (the greedy
            // wrap and the laid wrap break a word differently), which are not the path's.
            let ta = (
                f32::from(a.laid_at.x) + f32::from(a.by.x),
                f32::from(a.laid_at.y) + f32::from(a.by.y),
            );
            let tb = (
                f32::from(b.laid_at.x) + f32::from(b.by.x),
                f32::from(b.laid_at.y) + f32::from(b.by.y),
            );
            let tdist = ((tb.0 - ta.0).powi(2) + (tb.1 - ta.1).powi(2)).sqrt();
            let shaped = (f32::from(b.dx) - f32::from(a.dx)).abs();
            let shaped = if shaped > 1. { shaped } else { rest_gap };
            // L4 (slice 1b): the 0.15× bound binds glyphs on their rows (ink ≥0.95);
            // corridor glyphs at the 0.40 floor are exempt (L1/L9 police them).
            if a.opacity > 0.95 && b.opacity > 0.95 && tdist < 0.15 * shaped - 0.5 {
                // Corner exemption (spec L4): both glyphs within one shaped advance of
                // a shared corridor corner point, never fully coincident, at most 2
                // consecutive samples per pair (bookkept below across samples).
                let (fy, ty) = (f32::from(a.from_at.y), f32::from(a.to_at.y));
                let dip = (lh * 0.5).min((ty - fy).abs() * 0.5);
                let corners = if ty > fy {
                    [(a.edge_from, fy + dip), (a.edge_to, ty - dip)]
                } else {
                    [(0., fy - dip), (0., ty + dip)]
                };
                let near = |p: (f32, f32), c: (f32, f32)| {
                    ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt() <= shaped
                };
                assert!(
                    line_changing(a)
                        && line_changing(b)
                        && corners.iter().any(|c| near(ta, *c) && near(tb, *c)),
                    "{label}: coincident ink {:?}..{:?} at {tdist:.2} px \
                     (shaped {shaped:.1}, rest {rest_gap:.1}), not at a shared corner",
                    a.range,
                    b.range
                );
                assert!(
                    tdist >= 0.05 * shaped - 0.5,
                    "{label}: glyphs {:?}..{:?} fully coincident at the corner ({tdist:.2} px)",
                    a.range,
                    b.range
                );
                exempt_now.push((a.range.start, b.range.start));
            }
        } else {
            assert!(
                pb.0 > pa.0,
                "{label}: same-row glyphs {:?}..{:?} out of order",
                a.range,
                b.range
            );
            let ratio = (pb.0 - pa.0) / rest_gap;
            assert!(
                (0.90..=1.15).contains(&ratio),
                "{label}: same-row gap {:?}..{:?} is {ratio:.2}x shaped",
                a.range,
                b.range
            );
        }
    }
    exempt_seen.retain(|k, _| exempt_now.contains(k));
    for k in exempt_now {
        let n = exempt_seen.entry(k).or_insert(0);
        *n += 1;
        assert!(
            *n <= 2,
            "{label}: pair {k:?} exempt at the corner for {n} consecutive samples"
        );
    }
    spread_seen
}

const STREAM_TEXT: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard \
about themselves at the age of nine. Somebody in the class could do horses. Everybody else \
concluded that drawing was a thing you either had or did not have, and went off to be good \
at something else. Talent is a rumour you heard about yourself at the age of nine, and \
everybody else in the class concluded that drawing was a thing you either had or did not.";

type StreamWords = Vec<(
    std::ops::Range<usize>,
    gpui::Point<gpui::Pixels>,
    f32,
    f32,
    f32,
    f32,
    f32,
)>;
type StreamSamples = Vec<(
    u64,
    OriginMap,
    Vec<crate::editor::text::GlyphPaint>,
    StreamWords,
)>;

/// Open `STREAM_TEXT` at `from_w`, resize to `to_w`, and capture the frozen-clock samples
/// plus the landed rest map and per-cluster rest advances. Resets the motion clock and
/// touch mode before returning; the returned data is pure, so callers assert offline.
fn collect_stream_samples(
    cx: &mut TestAppContext,
    from_w: f32,
    to_w: f32,
    to_h: f32,
) -> (
    StreamSamples,
    OriginMap,
    std::collections::HashMap<usize, f32>,
) {
    use crate::design::motion;
    let (ws, cx, block) = if to_w < 600. {
        // Phone width opens in touch mode from the start (the desktop shell does not
        // paint the editor there if touch is toggled on mid-session).
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        let (ws, cx) = open_with_text(cx, STREAM_TEXT);
        motion::set_reflow_for_test(true);
        draw(cx, &ws, (from_w, to_h));
        draw(cx, &ws, (from_w, to_h));
        settle_open(&ws, cx);
        let (block, _) = text_block(&ws, cx);
        (ws, cx, block)
    } else {
        let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, from_w);
        let (block, _) = text_block(&ws, cx);
        (ws, cx, block)
    };
    // Land any glide the open registered, in real time: a frozen-clock entry surviving
    // into the resize would seed glyphs from mid-flight places of an unrelated glide.
    motion::freeze(None);
    for _ in 0..500 {
        frame(&ws, cx);
        if reflow_state(&ws, cx).1 == 0 {
            break;
        }
    }
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (to_w, to_h));
    let mut samples = Vec::new();
    for ms in [0u64, 16, 32, 48, 80, 120, 152] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let map = origin_map(&ws, cx, block, (to_w, to_h));
        let glyphs = stream_glyphs_of(&ws, cx, block);
        let words = stream_words_of(&ws, cx, block);
        assert!(
            !map.is_empty(),
            "{from_w}->{to_w} at {ms} ms: glyph probe empty ({} table glyphs)",
            glyphs.len()
        );
        samples.push((ms, map, glyphs, words));
    }
    motion::freeze(Some(std::time::Duration::from_millis(168)));
    frame(&ws, cx);
    let mut rest = OriginMap::new();
    let mut advances: std::collections::HashMap<usize, f32> = std::collections::HashMap::new();
    for (index, bounds) in painted_glyphs_at(&ws, cx, block, (to_w, to_h)) {
        advances.insert(index, f32::from(bounds.size.width));
        rest.insert(
            index,
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
        );
    }
    assert!(
        !rest.is_empty(),
        "{from_w}->{to_w}: the landed frame painted nothing"
    );
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0,
        "{from_w}->{to_w}: the stream table outlived its glide"
    );
    assert!(
        stream_glyphs_of(&ws, cx, block).is_empty(),
        "{from_w}->{to_w}: glyph entries survived landing"
    );
    motion::freeze(None);
    if to_w < 600. {
        cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    }
    (samples, rest, advances)
}

fn stream_resize_case(cx: &mut TestAppContext, from_w: f32, to_w: f32, to_h: f32) {
    let (samples, rest, advances) = collect_stream_samples(cx, from_w, to_w, to_h);
    let mut spread = false;
    let mut exempt_seen: std::collections::HashMap<(usize, usize), u32> = Default::default();
    for (ms, map, glyphs, words) in &samples {
        let lh = words.first().map_or(31., |w| w.5);
        let para = para_points(glyphs, map);
        spread |= assert_stream_sample(
            &format!("{from_w}->{to_w} at {ms} ms"),
            glyphs,
            words,
            &para,
            &rest,
            lh,
            &mut exempt_seen,
        );
        assert_no_full_ink_crossing(
            &format!("{from_w}->{to_w} at {ms} ms"),
            glyphs,
            lh,
            &advances,
        );
    }
    assert!(
        spread,
        "{from_w}->{to_w}: no line-changing word's glyphs departed from shaped distance mid-glide: G never painted"
    );
}

/// L9 (spec §3a, slice 1b): no moving line-changing glyph at `opacity > 0.45` overlaps a
/// resting glyph's ink box (advance wide, baseline-split 0.45/0.15 row tall, >0.5 px on
/// both axes). Resting = painted place (`laid + by`, paragraph coordinates) equals the
/// rest place (`to_at`) within 1 px. Returns the number of faded (≤0.45) crossings seen,
/// the positive control that the corridor crossings the fade exists for do occur.
fn assert_no_full_ink_crossing(
    label: &str,
    glyphs: &[crate::editor::text::GlyphPaint],
    lh: f32,
    advances: &std::collections::HashMap<usize, f32>,
) -> usize {
    let placed = |g: &crate::editor::text::GlyphPaint| {
        (
            f32::from(g.laid_at.x) + f32::from(g.by.x),
            f32::from(g.laid_at.y) + f32::from(g.by.y),
        )
    };
    let at_rest = |g: &crate::editor::text::GlyphPaint| {
        let p = placed(g);
        (p.0 - f32::from(g.to_at.x)).abs() <= 1. && (p.1 - f32::from(g.to_at.y)).abs() <= 1.
    };
    let advance = |g: &crate::editor::text::GlyphPaint| {
        advances
            .get(&g.range.start)
            .copied()
            .filter(|a| *a > 0.5)
            .unwrap_or(8.)
    };
    let ink_box = |x: f32, y: f32, adv: f32| (x, x + adv, y - 0.45 * lh, y + 0.15 * lh);
    let overlaps = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| {
        a.1.min(b.1) - a.0.max(b.0) > 0.5 && a.3.min(b.3) - a.2.max(b.2) > 0.5
    };
    let resting: Vec<(std::ops::Range<usize>, (f32, f32, f32, f32))> = glyphs
        .iter()
        .filter(|g| at_rest(g))
        .map(|g| {
            (
                g.range.clone(),
                ink_box(f32::from(g.to_at.x), f32::from(g.to_at.y), advance(g)),
            )
        })
        .collect();
    let mut faded_crossings = 0usize;
    let mut checked = 0usize;
    for g in glyphs {
        let line_changing = (f32::from(g.to_at.y) - f32::from(g.from_at.y)).abs() >= 0.5;
        if !line_changing || at_rest(g) {
            continue;
        }
        let p = placed(g);
        let movers = ink_box(p.0, p.1, advance(g));
        for (range, rest_box) in &resting {
            if *range == g.range || !overlaps(movers, *rest_box) {
                continue;
            }
            if g.opacity > 0.45 {
                panic!(
                    "{label}: glyph {:?} at opacity {:.2} sits on resting glyph {range:?} \
                     (painted {:.1},{:.1})",
                    g.range, g.opacity, p.0, p.1
                );
            }
            faded_crossings += 1;
        }
        checked += 1;
    }
    assert!(checked > 0, "{label}: L9 checked no moving glyph");
    faded_crossings
}

/// Slice 1b (spec §3a/L9): streaming letters never sit on still-placed words at full
/// ink. Resize at desktop and phone width; the corridor crossings the 0.40 floor
/// exists for must actually occur (positive control), or the fade could pass vacuously.
#[gpui::test]
fn a_no_streaming_glyph_at_full_ink_sits_on_resting_ink(cx: &mut TestAppContext) {
    let mut faded_crossings = 0usize;
    for (from_w, to_w, to_h) in [(1440., 1000., 900.), (500., 390., 844.)] {
        let (samples, _rest, advances) = collect_stream_samples(cx, from_w, to_w, to_h);
        for (ms, _map, glyphs, words) in &samples {
            let lh = words.first().map_or(31., |w| w.5);
            faded_crossings += assert_no_full_ink_crossing(
                &format!("{from_w}->{to_w} at {ms} ms"),
                glyphs,
                lh,
                &advances,
            );
        }
    }
    assert!(
        faded_crossings > 0,
        "no faded corridor crossing occurred: the 0.40 floor was never exercised"
    );
}

#[gpui::test]
fn a_resize_streams_line_changers_along_the_text_path_and_lands(cx: &mut TestAppContext) {
    stream_resize_case(cx, 1440., 1000., 900.);
    stream_resize_case(cx, 1000., 1440., 900.);
    stream_resize_case(cx, 500., 390., 844.);
}

/// A settled step retargets a glide still in flight without a jump: the second width
/// lands just past the stream window (150 ms) while the first glide (160 ms) still
/// flies, so it retargets instead of snapping, and every glyph seeds from where the
/// sample painted it.
#[gpui::test]
fn a_settled_step_restreams_without_a_jump(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    motion::freeze(Some(std::time::Duration::from_millis(152)));
    frame(&ws, cx);
    let before_glyphs = stream_glyphs_of(&ws, cx, block);
    assert!(
        !before_glyphs.is_empty(),
        "no stream table before the retarget"
    );
    let before: std::collections::HashMap<usize, (f32, f32)> = before_glyphs
        .iter()
        .map(|g| {
            (
                g.range.start,
                (
                    f32::from(g.laid_at.x) + f32::from(g.by.x),
                    f32::from(g.laid_at.y) + f32::from(g.by.y),
                ),
            )
        })
        .collect();
    draw(cx, &ws, (700., 900.));
    let after_glyphs = stream_glyphs_of(&ws, cx, block);
    assert!(
        !after_glyphs.is_empty(),
        "no stream table after the retarget"
    );
    // No jump, in window space: the legs run in paragraph coordinates with the column move
    // folded in, so across a retarget every glyph's seed shifts by the same column delta
    // (the para-space translation between the two layouts) and by nothing per-glyph.
    let mut checked = 0;
    let mut shift: Option<(f32, f32)> = None;
    for g in &after_glyphs {
        if let Some(p) = before.get(&g.range.start) {
            let d = (f32::from(g.from_at.x) - p.0, f32::from(g.from_at.y) - p.1);
            match shift {
                None => shift = Some(d),
                Some(s) => assert!(
                    (d.0 - s.0).abs() <= 1.0 && (d.1 - s.1).abs() <= 1.0,
                    "glyph {:?} seed moved {d:?} against the shared retarget shift {s:?}",
                    g.range
                ),
            }
            checked += 1;
        }
    }
    assert!(
        checked > 50,
        "only {checked} glyphs carried over the retarget"
    );
    motion::freeze(Some(std::time::Duration::from_millis(152 + 176)));
    frame(&ws, cx);
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the restreamed glide never landed");
    motion::freeze(None);
}

#[gpui::test]
fn a_motion_off_builds_no_stream_table(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "Off kept re-wrap state: {change:?}"
    );
    assert!(
        stream_glyphs_of(&ws, cx, block).is_empty(),
        "Off built a stream table"
    );
    let rest = origin_map(&ws, cx, block, (1000., 900.));
    let again = origin_map(&ws, cx, block, (1000., 900.));
    assert_eq!(rest, again, "Off did not paint the rest layout at once");
    // Off drag half (test 12): a same-paragraph drag builds no glyph entries
    // and no word legs, and the held frame is the dropped frame at once.
    let sb = STREAM_TEXT.find("Somebody").expect("somebody");
    select_text(&ws, cx, block, sb, sb + "Somebody".len());
    draw(cx, &ws, (1000., 900.));
    let press = caret_point(&ws, cx, block, sb + 2) + point(px(1.), px(6.));
    let aim = caret_point(&ws, cx, block, STREAM_TEXT.len() - 1) + point(px(1.), px(6.));
    lift_and_move_drag(cx, press, aim, false);
    draw(cx, &ws, (1000., 900.));
    assert!(
        drag_glyphs_of(&ws, cx, block).is_empty(),
        "Off built a drag stream table"
    );
    assert!(
        drag_words_of(&ws, cx, block).is_empty(),
        "Off kept preview word legs"
    );
    let held_off = origin_map(&ws, cx, block, (1000., 900.));
    let preview_plain = drag_preview_plain(&ws, cx).expect("the held preview");
    release_drag(cx, press, aim, false);
    draw(cx, &ws, (1000., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        preview_plain,
        "Off: the drop is the held text"
    );
    let dropped_off = origin_map(&ws, cx, block, (1000., 900.));
    assert_eq!(
        held_off.len(),
        dropped_off.len(),
        "Off: glyph counts differ"
    );
    for (index, p) in &held_off {
        let dropped = dropped_off
            .get(index)
            .unwrap_or_else(|| panic!("Off: held glyph {index} was not dropped"));
        assert!(
            (p.0 - dropped.0).abs() <= 0.5 && (p.1 - dropped.1).abs() <= 0.5,
            "Off: held glyph {index} at {p:?} dropped at {dropped:?}"
        );
    }
    motion::set_test_level(Some(motion::Level::Gentle));
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(std::time::Duration::from_millis(48)));
    frame(&ws, cx);
    let glyphs = stream_glyphs_of(&ws, cx, block);
    assert!(!glyphs.is_empty(), "Gentle built no stream table");
    let map = origin_map(&ws, cx, block, (1440., 900.));
    let words = stream_words_of(&ws, cx, block);
    let lh = words.first().map_or(31., |w| w.5);
    motion::freeze(Some(std::time::Duration::from_millis(120)));
    frame(&ws, cx);
    let rest_gentle = origin_map(&ws, cx, block, (1440., 900.));
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the Gentle glide outlived 110 ms");
    let para = para_points(&glyphs, &map);
    let mut exempt_seen: std::collections::HashMap<(usize, usize), u32> = Default::default();
    assert_stream_sample(
        "gentle at 48 ms",
        &glyphs,
        &words,
        &para,
        &rest_gentle,
        lh,
        &mut exempt_seen,
    );
    motion::set_test_level(None);
    motion::freeze(None);
}

/// Test 12's cross-drag half: at Motion Off a cross-paragraph drag builds no
/// stream glyphs and no word legs in either held block, and the drop lands.
#[gpui::test]
fn a_motion_off_cross_drag_builds_no_stream_table(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nfive six seven eight\n";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "stream-off-cross",
        note,
        "one two",
        "two",
        "five six",
        "seven",
        1440.,
    );
    assert!(
        drag_glyphs_of(&ws, cx, source).is_empty(),
        "Off built source stream glyphs"
    );
    assert!(
        drag_glyphs_of(&ws, cx, target).is_empty(),
        "Off built target stream glyphs"
    );
    assert!(
        drag_words_of(&ws, cx, source).is_empty() && drag_words_of(&ws, cx, target).is_empty(),
        "Off kept cross preview word legs"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the Off cross drop lands in the target"
    );
    assert!(
        !body_text(&ws, cx, source).contains("two"),
        "the Off cross drop closes the source"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn a_resize_selection_sits_on_the_streamed_glyphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, STREAM_TEXT.len());
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    motion::freeze(Some(std::time::Duration::from_millis(48)));
    frame(&ws, cx);
    let glyphs = stream_glyphs_of(&ws, cx, block);
    assert!(
        glyphs
            .iter()
            .any(|g| (f32::from(g.to_at.y) - f32::from(g.from_at.y)).abs() >= 0.5),
        "no line-changing glyph mid-resize to carry the selection"
    );
    crate::editor::text::deco_probe::start();
    let map = origin_map(&ws, cx, block, (1000., 900.));
    let deco = crate::editor::text::deco_probe::take();
    let mut checked = 0;
    for (id, kind, range, bounds, _) in &deco {
        if *id != block.0 || *kind != "selection" {
            continue;
        }
        let Some(p) = map.get(&range.start) else {
            continue;
        };
        let inside = p.0 >= f32::from(bounds.left()) - 2.
            && p.0 <= f32::from(bounds.right()) + 2.
            && p.1 >= f32::from(bounds.top()) - 2.
            && p.1 <= f32::from(bounds.bottom()) + 2.;
        assert!(
            inside,
            "selection piece {:?} at ({:.1},{:.1})-({:.1},{:.1}) misses its glyph at {p:?}",
            range,
            f32::from(bounds.left()),
            f32::from(bounds.top()),
            f32::from(bounds.right()),
            f32::from(bounds.bottom())
        );
        checked += 1;
    }
    assert!(
        checked > 10,
        "only {checked} selection pieces sat on streamed glyphs"
    );
    motion::freeze(None);
}

// ===== Per-glyph stream held preview (variant G, docs/plans/glyph-flow.md slice 2) =====

fn drag_glyphs_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<crate::editor::text::GlyphPaint> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).text_drag_flow_glyphs_debug(block))
            .unwrap_or_default()
    })
}

fn drag_words_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> StreamWords {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).text_drag_preview_units_debug(block))
            .unwrap_or_default()
    })
}

fn drag_preview_plain(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, _)| text.plain_text())
    })
}

/// Lift the selection under `press` and move the pointer to `aim` (mouse on
/// desktop widths, long-press touch at phone width).
fn lift_and_move_drag(
    cx: &mut VisualTestContext,
    press: gpui::Point<gpui::Pixels>,
    aim: gpui::Point<gpui::Pixels>,
    phone: bool,
) {
    if phone {
        cx.simulate_event(gpui::LongPressEvent {
            phase: gpui::TouchPhase::Started,
            start_position: press,
            position: press,
        });
        cx.simulate_event(gpui::LongPressEvent {
            phase: gpui::TouchPhase::Moved,
            start_position: press,
            position: aim,
        });
    } else {
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        // The 300 ms hold before a press inside a selection may lift it.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        // The 300 ms hold before a press inside a selection may lift it.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    }
}

fn move_drag_pointer(
    cx: &mut VisualTestContext,
    press: gpui::Point<gpui::Pixels>,
    aim: gpui::Point<gpui::Pixels>,
    phone: bool,
) {
    if phone {
        cx.simulate_event(gpui::LongPressEvent {
            phase: gpui::TouchPhase::Moved,
            start_position: press,
            position: aim,
        });
    } else {
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    }
}

fn release_drag(
    cx: &mut VisualTestContext,
    press: gpui::Point<gpui::Pixels>,
    aim: gpui::Point<gpui::Pixels>,
    phone: bool,
) {
    if phone {
        cx.simulate_event(gpui::LongPressEvent {
            phase: gpui::TouchPhase::Ended,
            start_position: press,
            position: aim,
        });
    } else {
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    }
}

/// Open STREAM_TEXT at `width` (touch mode from the start at phone width),
/// select "Somebody" and hold it at the paragraph end under the frozen clock.
/// Returns the workspace, context, block and the frozen held samples.
fn hold_somebody_at_end(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    delu_doc::model::BlockId,
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
    StreamSamples,
) {
    use crate::design::motion;
    let phone = width < 600.;
    let (ws, cx) = if phone {
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        let (ws, cx) = open_with_text(cx, STREAM_TEXT);
        motion::set_reflow_for_test(true);
        draw(cx, &ws, (width, height));
        draw(cx, &ws, (width, height));
        settle_open(&ws, cx);
        (ws, cx)
    } else {
        open_reflow_note_with_text(cx, STREAM_TEXT, width)
    };
    let (block, _) = text_block(&ws, cx);
    let sb = STREAM_TEXT.find("Somebody").expect("somebody");
    select_text(&ws, cx, block, sb, sb + "Somebody".len());
    draw(cx, &ws, (width, height));
    let press = caret_point(&ws, cx, block, sb + 2) + point(px(1.), px(6.));
    let aim = caret_point(&ws, cx, block, STREAM_TEXT.len() - 1) + point(px(1.), px(6.));
    motion::freeze(Some(std::time::Duration::ZERO));
    lift_and_move_drag(cx, press, aim, phone);
    draw(cx, &ws, (width, height));
    assert!(text_drag_active(&ws, cx), "{width}: the drag never lifted");
    let mut samples = Vec::new();
    for ms in [0u64, 16, 32, 48, 80, 120, 152] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let map = origin_map(&ws, cx, block, (width, height));
        let glyphs = drag_glyphs_of(&ws, cx, block);
        let words = drag_words_of(&ws, cx, block);
        assert!(
            !map.is_empty(),
            "{width} at {ms} ms: glyph probe empty ({} table glyphs)",
            glyphs.len()
        );
        samples.push((ms, map, glyphs, words));
    }
    (ws, cx, block, press, aim, samples)
}

#[gpui::test]
fn a_same_paragraph_drag_streams_its_glyphs_and_lands(cx: &mut TestAppContext) {
    use crate::design::motion;
    for (width, height) in [(1440., 900.), (390., 844.)] {
        motion::set_test_level(Some(motion::Level::Playful));
        let (ws, cx, block, press, aim, samples) = hold_somebody_at_end(cx, width, height);
        let preview_plain = drag_preview_plain(&ws, cx).expect("the held preview");
        // The held glide lands on the preview layout itself: the painted map
        // at 168 ms is the dropped map (held == dropped).
        motion::freeze(Some(std::time::Duration::from_millis(168)));
        frame(&ws, cx);
        let held_landed = origin_map(&ws, cx, block, (width, height));
        // Drop: the landing glides home under the same clock and lands exact.
        release_drag(cx, press, aim, width < 600.);
        draw(cx, &ws, (width, height));
        assert_eq!(
            body_text(&ws, cx, block),
            preview_plain,
            "{width}: the drop is the held text"
        );
        motion::freeze(Some(std::time::Duration::from_millis(168 + 168)));
        frame(&ws, cx);
        let mut rest = OriginMap::new();
        let mut advances: std::collections::HashMap<usize, f32> = std::collections::HashMap::new();
        for (index, bounds) in painted_glyphs_at(&ws, cx, block, (width, height)) {
            advances.insert(index, f32::from(bounds.size.width));
            rest.insert(
                index,
                (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            );
        }
        assert!(
            !rest.is_empty(),
            "{width}: the landed frame painted nothing"
        );
        assert!(
            drag_glyphs_of(&ws, cx, block).is_empty(),
            "{width}: glyph entries survived the landing"
        );
        assert_eq!(
            held_landed.len(),
            rest.len(),
            "{width}: held and dropped paint different glyph counts"
        );
        for (index, p) in &held_landed {
            let dropped = rest
                .get(index)
                .unwrap_or_else(|| panic!("{width}: held glyph {index} was not dropped"));
            assert!(
                (p.0 - dropped.0).abs() <= 0.5 && (p.1 - dropped.1).abs() <= 0.5,
                "{width}: held glyph {index} at {p:?} dropped at {dropped:?}"
            );
        }
        let mut spread = false;
        let mut exempt_seen: std::collections::HashMap<(usize, usize), u32> = Default::default();
        for (ms, map, glyphs, words) in &samples {
            let lh = words.first().map_or(31., |w| w.5);
            let para = para_points(glyphs, map);
            spread |= assert_stream_sample(
                &format!("drag {width} at {ms} ms"),
                glyphs,
                words,
                &para,
                &rest,
                lh,
                &mut exempt_seen,
            );
            assert_no_full_ink_crossing(&format!("drag {width} at {ms} ms"), glyphs, lh, &advances);
        }
        assert!(
            spread,
            "{width}: no glyphs departed from shaped distance mid-drag: G never painted"
        );
        motion::freeze(None);
        motion::set_test_level(None);
        if width < 600. {
            cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
        }
    }
}

/// Regression for the owner's "either" frame (spec §1.5/test 7): in a
/// same-paragraph drag every glyph seeds from its own word's painted place —
/// never from a previous slot's entry matched by (range, unit), which bound
/// "either"'s glyphs to other words' start places while neighbours slid.
#[gpui::test]
fn a_same_paragraph_drag_paints_either_with_its_word(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    let (_ws, cx, _block, press, aim, samples) = hold_somebody_at_end(cx, 1440., 900.);
    let (_, _, glyphs, words) = &samples[0];
    assert!(!words.is_empty(), "the preview glide painted no words");
    assert!(!glyphs.is_empty(), "the preview glide built no glyph table");
    for g in glyphs {
        let Some((_, word_by, _)) = words.get(g.unit).map(|w| ((), w.1, ())) else {
            panic!("glyph {:?} names missing word unit {}", g.range, g.unit);
        };
        let expect = g.laid_at + word_by;
        assert!(
            (f32::from(g.from_at.x - expect.x)).abs() < 0.01
                && (f32::from(g.from_at.y - expect.y)).abs() < 0.01,
            "glyph {:?} seeded from ({:.1},{:.1}), its word paints from ({:.1},{:.1})",
            g.range,
            f32::from(g.from_at.x),
            f32::from(g.from_at.y),
            f32::from(expect.x),
            f32::from(expect.y)
        );
    }
    let either_doc = STREAM_TEXT.find("either").expect("either");
    let either_preview = either_doc - "Somebody ".len();
    let either_word = words
        .iter()
        .enumerate()
        .find(|(_, w)| w.0.contains(&either_preview))
        .map(|(i, w)| (i, w.clone()))
        .expect("either's word unit");
    for g in glyphs.iter().filter(|g| g.unit == either_word.0) {
        assert_eq!(
            (g.by.x, g.by.y),
            (either_word.1.1.x, either_word.1.1.y),
            "either glyph {:?} does not carry its word's offset",
            g.range
        );
    }
    release_drag(cx, press, aim, false);
    motion::freeze(None);
    motion::set_test_level(None);
}

/// One glyph's stable identity across preview slots: its word's text, which
/// occurrence of that word it belongs to, and its ordinal inside the word.
/// (Byte ranges shift when the run moves; word identity does not.)
fn glyph_identity(
    glyphs: &[crate::editor::text::GlyphPaint],
    words: &StreamWords,
    preview_plain: &str,
    seeded: bool,
) -> std::collections::HashMap<(String, usize, usize), (f32, f32)> {
    let word_of_unit: Vec<String> = words
        .iter()
        .map(|w| {
            preview_plain
                .get(w.0.clone())
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .collect();
    let mut occurrence: Vec<usize> = Vec::with_capacity(words.len());
    let mut counts: std::collections::HashMap<&str, usize> = Default::default();
    for w in &word_of_unit {
        let n = counts.entry(w.as_str()).or_insert(0);
        occurrence.push(*n);
        *n += 1;
    }
    let mut ordinals: std::collections::HashMap<usize, usize> = Default::default();
    let mut out = std::collections::HashMap::new();
    for g in glyphs {
        let ordinal = ordinals.entry(g.unit).or_insert(0);
        let key = (
            word_of_unit.get(g.unit).cloned().unwrap_or_default(),
            occurrence.get(g.unit).copied().unwrap_or(0),
            *ordinal,
        );
        if word_of_unit.get(g.unit).is_some_and(|w| w.is_empty()) {
            // Space-only units merge and split as the run's seam space moves;
            // they have no stable occurrence identity to carry over.
            continue;
        }
        *ordinal += 1;
        let place = if seeded {
            (f32::from(g.from_at.x), f32::from(g.from_at.y))
        } else {
            (
                f32::from(g.laid_at.x) + f32::from(g.by.x),
                f32::from(g.laid_at.y) + f32::from(g.by.y),
            )
        };
        out.insert(key, place);
    }
    out
}

/// Spec §1.5/test 8: across successive held slots (including a reversal) no
/// glyph's seeded place jumps from where the last sample painted it (L7),
/// and every glyph still seeds from its own word (test 7's invariant).
#[gpui::test]
fn a_held_preview_retargets_across_slots_without_a_glyph_jump(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    let sb = STREAM_TEXT.find("Somebody").expect("somebody");
    select_text(&ws, cx, block, sb, sb + "Somebody".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, sb + 2) + point(px(1.), px(6.));
    let horses = STREAM_TEXT.find("horses").expect("horses");
    let aim_horses = caret_point(&ws, cx, block, horses) + point(px(1.), px(6.));
    let aim_end = caret_point(&ws, cx, block, STREAM_TEXT.len() - 1) + point(px(1.), px(6.));
    let class_at = STREAM_TEXT.find("class").expect("class");
    let aim_class = caret_point(&ws, cx, block, class_at) + point(px(1.), px(6.));
    motion::freeze(Some(std::time::Duration::ZERO));
    lift_and_move_drag(cx, press, aim_horses, false);
    draw(cx, &ws, (1440., 900.));
    motion::hold_frame_clock();
    let slot1 = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_stable_slot_debug()
    });
    let mut previous: Option<std::collections::HashMap<(String, usize, usize), (f32, f32)>> = None;
    let mut checked_total = 0usize;
    let mut previous_ms = 0u64;
    for (ms, aim, label, retarget) in [
        (48u64, aim_horses, "first slot, mid-glide", false),
        (48, aim_end, "second slot (same clock)", true),
        (96, aim_end, "second slot, later", false),
        (96, aim_class, "reversal slot (same clock)", true),
    ] {
        if retarget {
            move_drag_pointer(cx, press, aim, false);
            plain_frame(cx);
        }
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        // A same-clock retarget sample reads the registering frame itself: an
        // extra tick would stamp the new legs at the frozen age and step them
        // a whole glide-age past the seed.
        if !(retarget && ms == previous_ms) {
            motion::advance_frame_clock(std::time::Duration::from_millis(3));
            frame(&ws, cx);
        }
        previous_ms = ms;
        let glyphs = drag_glyphs_of(&ws, cx, block);
        let words = drag_words_of(&ws, cx, block);
        assert!(!glyphs.is_empty(), "{label}: no glyph table");
        let preview_plain = drag_preview_plain(&ws, cx).expect("the held preview");
        let painted = glyph_identity(&glyphs, &words, &preview_plain, false);
        let seeded = glyph_identity(&glyphs, &words, &preview_plain, true);
        if retarget && let Some(prev) = &previous {
            let mut checked = 0usize;
            // L7: the new seed (`from_at`) and the painted origin at the
            // retarget frame are both within 1 px of the last painted place:
            // glyphs inherit the word leg's progress fraction, so at the seed
            // frame the stream point is exactly the seed.
            for (key, p) in &seeded {
                if let Some(q) = prev.get(key) {
                    let d = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
                    assert!(
                        d <= 1.0,
                        "{label}: glyph {key:?} seeded {d:.2} px from its last painted place"
                    );
                    checked += 1;
                }
            }
            for (key, p) in &painted {
                if let Some(q) = prev.get(key) {
                    let d = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
                    assert!(
                        d <= 1.0,
                        "{label}: glyph {key:?} jumped {d:.2} px at the retarget"
                    );
                }
            }
            assert!(checked > 50, "{label}: only {checked} glyphs carried over");
            checked_total += checked;
        }
        previous = Some(painted);
    }
    assert!(
        checked_total > 150,
        "retargets checked only {checked_total} glyphs"
    );
    let slot_end = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_stable_slot_debug()
    });
    assert_ne!(slot1, slot_end, "the slot never moved");
    release_drag(cx, press, aim_class, false);
    motion::freeze(None);
    motion::set_test_level(None);
    motion::release_frame_clock();
}

/// Spec test 14 (drag half): mid-stream, the carried run's tint and a margin
/// mark's underline sit on the streamed glyphs they belong to, split per
/// glyph where the glyphs part (the resize half is
/// `a_resize_selection_sits_on_the_streamed_glyphs`).
#[gpui::test]
fn a_drag_marks_sit_on_the_streamed_glyphs(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Playful));
    let (ws, cx, block, press, aim, samples) = hold_somebody_at_end(cx, 1440., 900.);
    let (_, _, glyphs, _) = &samples[3]; // 48 ms: line-changers mid-edge
    assert!(
        glyphs
            .iter()
            .any(|g| (f32::from(g.to_at.y) - f32::from(g.from_at.y)).abs() >= 0.5),
        "no line-changing glyph mid-drag to carry the marks"
    );
    motion::freeze(Some(std::time::Duration::from_millis(48)));
    frame(&ws, cx);
    let every_doc = STREAM_TEXT.find("Everybody").expect("everybody");
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(
                block.0,
                vec![Mark {
                    ann: "stream-mark".into(),
                    range: every_doc..every_doc + "Everybody".len(),
                    kind: Kind::Comment,
                    quote: "Everybody".into(),
                    at: 0,
                    uncertain: false,
                }],
            );
            cx.notify();
        });
    });
    let _ = crate::editor::text::take_tint_probe();
    crate::editor::text::deco_probe::start();
    let map = origin_map(&ws, cx, block, (1440., 900.));
    let deco = crate::editor::text::deco_probe::take();
    let tint = crate::editor::text::take_tint_probe();
    let inside = |range: &std::ops::Range<usize>, bounds: &gpui::Bounds<gpui::Pixels>| {
        let Some(p) = map.get(&range.start) else {
            return false;
        };
        p.0 >= f32::from(bounds.left()) - 2.
            && p.0 <= f32::from(bounds.right()) + 2.
            && p.1 >= f32::from(bounds.top()) - 2.
            && p.1 <= f32::from(bounds.bottom()) + 2.
    };
    let mut tint_checked = 0;
    for (id, range, bounds) in &tint {
        if *id != block.0 || !inside(range, bounds) {
            continue;
        }
        tint_checked += 1;
    }
    assert!(
        tint_checked > 3,
        "only {tint_checked} carried-tint pieces sat on streamed glyphs"
    );
    let mut mark_checked = 0;
    for (id, kind, range, bounds, _) in &deco {
        if *id != block.0 || *kind != "mark" {
            continue;
        }
        assert!(
            inside(range, bounds),
            "mark piece {range:?} misses its glyph"
        );
        mark_checked += 1;
    }
    assert!(
        mark_checked > 3,
        "only {mark_checked} margin-mark pieces sat on streamed glyphs"
    );
    release_drag(cx, press, aim, false);
    motion::freeze(None);
    motion::set_test_level(None);
}

// ===== Per-glyph stream speculative drag tables (variant G, slice 3) =====

fn reflow_glyphs_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<crate::editor::text::GlyphPaint> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).text_drag_reflow_glyphs_debug(block))
            .unwrap_or_default()
    })
}

/// The speculative tables' word units in the stream assertions' shape:
/// (range, offset, ink, row left, row arrived on, row height, laid y).
fn reflow_words_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> StreamWords {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).text_drag_units_debug(block))
            .unwrap_or_default()
            .into_iter()
            .map(|(range, by, opacity, base_y, to_y, lh)| {
                (range, by, opacity, base_y, to_y, lh, base_y)
            })
            .collect()
    })
}

fn rest_map_and_advances(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) -> (OriginMap, std::collections::HashMap<usize, f32>) {
    let mut rest = OriginMap::new();
    let mut advances = std::collections::HashMap::new();
    for (index, bounds) in painted_glyphs_at(ws, cx, block, size) {
        advances.insert(index, f32::from(bounds.size.width));
        rest.insert(
            index,
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
        );
    }
    (rest, advances)
}

/// Spec test 9: a target gap's words stream into the gap rows on the corridor
/// path (L1 against the gap layout's from/to), and closing the gap streams
/// them back to the plain layout (L8).
#[gpui::test]
fn a_target_gap_streams_open_and_closed(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    // Land any glide the open registered, in real time, so the plain layout
    // captured here is the wrap the closing gap must return to.
    for _ in 0..500 {
        frame(&ws, cx);
        if !reflow_state(&ws, cx).0 {
            break;
        }
    }
    draw(cx, &ws, (1440., 900.));
    let (rest, advances) = rest_map_and_advances(&ws, cx, block, (1440., 900.));
    assert!(!rest.is_empty(), "the plain layout painted nothing");
    let sb = STREAM_TEXT.find("Somebody").expect("somebody");
    motion::freeze(Some(std::time::Duration::ZERO));
    let opened = ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, _| e.text_drag_gap_for_test(block, sb))
    });
    assert!(opened, "the gap never opened");
    draw(cx, &ws, (1440., 900.));
    let mut samples = Vec::new();
    for ms in [0u64, 16, 48, 96, 160, 280] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let glyphs = reflow_glyphs_of(&ws, cx, block);
        assert!(!glyphs.is_empty(), "gap at {ms} ms: no glyph table");
        samples.push((
            ms,
            origin_map(&ws, cx, block, (1440., 900.)),
            glyphs,
            reflow_words_of(&ws, cx, block),
        ));
    }
    // Pointer leaves: the closing gap streams back to the plain layout.
    let closed = ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, _| e.text_drag_gap_close_for_test(block))
    });
    assert!(closed, "the gap never closed");
    draw(cx, &ws, (1440., 900.));
    let mut close_samples = Vec::new();
    for ms in [296u64, 360, 480, 640] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        close_samples.push((
            ms,
            origin_map(&ws, cx, block, (1440., 900.)),
            reflow_glyphs_of(&ws, cx, block),
            reflow_words_of(&ws, cx, block),
        ));
    }
    motion::freeze(Some(std::time::Duration::from_millis(280 + 470)));
    frame(&ws, cx);
    let (landed, _) = rest_map_and_advances(&ws, cx, block, (1440., 900.));
    assert_eq!(
        landed.len(),
        rest.len(),
        "the closed gap paints other glyphs"
    );
    // Paragraph-relative: the column's own glide may still be settling
    // between the two captures, moving every glyph by the same offset.
    let first = *rest.keys().min().expect("the plain layout");
    let origin_rest = rest[&first];
    let origin_landed = landed[&first];
    for (index, p) in &landed {
        let plain = rest
            .get(index)
            .unwrap_or_else(|| panic!("closed-gap glyph {index} was not in the plain layout"));
        assert!(
            ((p.0 - origin_landed.0) - (plain.0 - origin_rest.0)).abs() <= 0.5
                && ((p.1 - origin_landed.1) - (plain.1 - origin_rest.1)).abs() <= 0.5,
            "closed-gap glyph {index} at {p:?}, plain layout at {plain:?}"
        );
    }
    assert!(
        reflow_glyphs_of(&ws, cx, block).is_empty(),
        "glyph entries survived the closing gap"
    );
    let mut spread = false;
    let mut exempt_seen: std::collections::HashMap<(usize, usize), u32> = Default::default();
    for (phase, phase_samples) in [("open", &samples), ("close", &close_samples)] {
        for (ms, map, glyphs, words) in phase_samples {
            if glyphs.is_empty() {
                continue;
            }
            let lh = words.first().map_or(31., |w| w.5);
            let para = para_points(glyphs, map);
            spread |= assert_stream_sample(
                &format!("gap {phase} at {ms} ms"),
                glyphs,
                words,
                &para,
                &rest,
                lh,
                &mut exempt_seen,
            );
            assert_no_full_ink_crossing(&format!("gap {phase} at {ms} ms"), glyphs, lh, &advances);
        }
    }
    assert!(
        spread,
        "no gap word's glyphs departed from shaped distance: G never painted"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// Slice 3's source half: the same-block speculative reflow streams the
/// closing words on the corridor path while the lifted run's glyphs stay
/// hidden (opacity 0), and the snapped target is the dropped layout.
#[gpui::test]
fn a_source_reflow_streams_and_hides_the_run(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    let (ws, cx) = open_reflow_note_with_text(cx, STREAM_TEXT, 1440.);
    let (block, _) = text_block(&ws, cx);
    let sb = STREAM_TEXT.find("Somebody").expect("somebody");
    let run = sb..sb + "Somebody".len();
    motion::freeze(Some(std::time::Duration::ZERO));
    let started = ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, _| {
            e.text_drag_reflow_for_test(block, run.clone(), STREAM_TEXT.len())
        })
    });
    assert!(started, "the source reflow never started");
    draw(cx, &ws, (1440., 900.));
    let mut samples = Vec::new();
    for ms in [0u64, 16, 48, 96, 160, 280] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let glyphs = reflow_glyphs_of(&ws, cx, block);
        assert!(!glyphs.is_empty(), "reflow at {ms} ms: no glyph table");
        let hidden = glyphs
            .iter()
            .filter(|g| run.start <= g.range.start && g.range.end <= run.end)
            .count();
        assert!(
            hidden > 3,
            "reflow at {ms} ms: run glyphs missing ({hidden})"
        );
        for g in glyphs
            .iter()
            .filter(|g| run.start <= g.range.start && g.range.end <= run.end)
        {
            assert_eq!(
                g.opacity, 0.,
                "reflow at {ms} ms: run glyph {:?} paints at opacity {}",
                g.range, g.opacity
            );
        }
        samples.push((
            ms,
            origin_map(&ws, cx, block, (1440., 900.)),
            glyphs,
            reflow_words_of(&ws, cx, block),
        ));
    }
    // The 450 ms deadline snaps every spring to the target layout.
    motion::freeze(Some(std::time::Duration::from_millis(470)));
    frame(&ws, cx);
    let (rest, advances) = rest_map_and_advances(&ws, cx, block, (1440., 900.));
    let mut spread = false;
    let mut exempt_seen: std::collections::HashMap<(usize, usize), u32> = Default::default();
    for (ms, map, glyphs, words) in &samples {
        let lh = words.first().map_or(31., |w| w.5);
        let para = para_points(glyphs, map);
        spread |= assert_stream_sample(
            &format!("source reflow at {ms} ms"),
            glyphs,
            words,
            &para,
            &rest,
            lh,
            &mut exempt_seen,
        );
        assert_no_full_ink_crossing(&format!("source reflow at {ms} ms"), glyphs, lh, &advances);
    }
    assert!(
        spread,
        "no source word's glyphs departed from shaped distance: G never painted"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The stream registration and glide-frame cost (spec Section 5), measured not asserted. Run
/// with `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo test --release -p delu-pad --bin
/// delu-pad stream_frame_cost -- --ignored --nocapture`; the profile override only lets GPUI's
/// debug-gated test probe compile, this bench times plain draws. LTR streams glyphs; the RTL
/// long note keeps the word glide (B) in the same binary (its shaping differs, so that delta
/// is indicative). The same LTR long note at motion Off registers nothing, so its layout frame
/// bounds the registration addition from above (the G delta includes word registration too).
/// The layout frame is the best of five alternating-width draws on both clocks
/// (`FrameClocks`; registration runs on every draw, so the best excludes
/// shaping-cache misses and load spikes, and a blocking draw fails the wall
/// minimum), and the glide loop runs twice with the second run reported (the
/// first warms caches).
#[gpui::test]
#[ignore = "wall-clock bench: run with --release --ignored --nocapture"]
fn stream_frame_cost(cx: &mut TestAppContext) {
    use crate::design::motion;
    let arabic = "العلم هو القوة التي تغير العالم من حولنا كل يوم بصمت وحكمة واتساق كبير. ";
    let long_ltr = REFLOW_NOTE.repeat(12);
    let long_rtl = arabic.repeat(120);
    let many = format!("{}\n\n", STREAM_TEXT).repeat(240);
    for (name, text, height) in [
        ("LTR stream (G)", long_ltr.as_str(), 900.),
        (
            "LTR long note, motion Off (no registration)",
            long_ltr.as_str(),
            900.,
        ),
        ("RTL word glide (B)", long_rtl.as_str(), 900.),
        ("240 visible blocks (G)", many.as_str(), 20000.),
    ] {
        if name.contains("motion Off") {
            motion::set_test_level(Some(motion::Level::Off));
        }
        let (ws, cx) = if height == 900. {
            open_reflow_note_with_text(cx, text, 1440.)
        } else {
            let (ws, cx) = open_with_text(cx, text);
            crate::design::motion::set_reflow_for_test(true);
            draw(cx, &ws, (1440., height));
            draw(cx, &ws, (1440., height));
            settle_open(&ws, cx);
            (ws, cx)
        };
        motion::freeze(Some(std::time::Duration::ZERO));
        let (mut layout_cpu, mut layout_wall) = (f64::INFINITY, f64::INFINITY);
        for w in [1000., 1440., 1000., 1440., 1000.] {
            cancel_reflow(&ws, cx);
            let clocks = super::FrameClocks::start();
            draw(cx, &ws, (w, height));
            let (cpu, wall) = clocks.elapsed();
            layout_cpu = layout_cpu.min(cpu.as_secs_f64() * 1000.);
            layout_wall = layout_wall.min(wall.as_secs_f64() * 1000.);
            motion::freeze(Some(std::time::Duration::ZERO));
        }
        let registered = reflow_state(&ws, cx).1;
        let mut draws_cpu = Vec::new();
        let mut draws_wall = Vec::new();
        for _ in 0..2 {
            draws_cpu.clear();
            draws_wall.clear();
            for step in 0..32u64 {
                motion::freeze(Some(std::time::Duration::from_millis(step * 8)));
                let clocks = super::FrameClocks::start();
                frame(&ws, cx);
                let (cpu, wall) = clocks.elapsed();
                draws_cpu.push(cpu.as_secs_f64() * 1000.);
                draws_wall.push(wall.as_secs_f64() * 1000.);
            }
        }
        draws_cpu.sort_by(|a, b| a.total_cmp(b));
        let p50 = draws_cpu[draws_cpu.len() / 2];
        let p95 = draws_cpu[(draws_cpu.len() * 95 / 100).min(draws_cpu.len() - 1)];
        let glide_wall_min = draws_wall.iter().copied().fold(f64::INFINITY, f64::min);
        println!(
            "{name}: {registered} registered blocks, rewrap layout cpu {layout_cpu:.2} ms \
             wall {layout_wall:.2} ms, glide cpu frames p50 {p50:.2} ms p95 {p95:.2} ms, \
             wall min {glide_wall_min:.2} ms (release harness)"
        );
        motion::set_test_level(None);
        motion::freeze(None);
        // Budgets asserted (A16-08), as in `reflow_frame_cost`: debug guardrails
        // with wide headroom over this bench's cold first draws.
        let (glide_budget, layout_budget) = if cfg!(debug_assertions) {
            (500.0, 3000.0)
        } else {
            (16.0, 1000.0)
        };
        assert!(
            p95 <= glide_budget && glide_wall_min <= glide_budget,
            "{name}: glide cpu p95 {p95:.2} ms, wall min {glide_wall_min:.2} ms is over the {glide_budget} ms budget"
        );
        assert!(
            layout_cpu <= layout_budget && layout_wall <= layout_budget,
            "{name}: layout cpu {layout_cpu:.2} ms, wall {layout_wall:.2} ms is over the {layout_budget} ms budget"
        );
    }
}

/// Isolated stream-registration cost (spec Section 5 gate): only the work B never does —
/// `build_flow_glyphs` plus its first `expand_flow`, timed per paragraph in
/// `ReflowAnim::paragraph` under `cfg(test)` — summed over the long note's registered
/// paragraphs per draw. Cold: 20 fresh opens at distinct widths (shaping cache cold per
/// width). Warm: 20 alternating-width draws on one workspace. Run with
/// `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo test --release -p delu-pad --bin
/// delu-pad stream_registration_cost -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --release --ignored --nocapture"]
fn stream_registration_cost(cx: &mut TestAppContext) {
    use crate::design::motion;
    use crate::editor::take_stream_reg_times;
    fn summarize(label: &str, samples_ms: &[f64], paragraphs: usize) {
        let mut sorted = samples_ms.to_vec();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let best = sorted[0];
        let median = sorted[sorted.len() / 2];
        let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
        println!(
            "{label}: {paragraphs} paragraphs/draw, registration best {best:.3} ms \
             median {median:.3} ms p95 {p95:.3} ms (n={})",
            samples_ms.len()
        );
        // Budget asserted (A16-08): summed registration per draw; debug is a
        // catastrophe guardrail only, release is the spec gate's neighbourhood.
        // The assert is on the best of the 20 draws, not the median: the recorder
        // in `ReflowAnim::paragraph` times each paragraph on the wall clock (a
        // paragraph's registration is tens of microseconds, below where a
        // thread-CPU clock's accounting granularity is trustworthy), so a median
        // here reads scheduler preemptions during the draw. The best draw is the
        // least preempted one, and fixed added registration work raises it too;
        // median and p95 stay printed as the distribution's shape.
        let budget = if cfg!(debug_assertions) {
            5000.0
        } else {
            100.0
        };
        assert!(
            best <= budget,
            "{label}: registration best {best:.3} ms (median {median:.3} ms p95 {p95:.3} ms) over the {budget} ms budget"
        );
    }
    fn draw_reg(cx: &mut VisualTestContext, ws: &Entity<Workspace>, w: f32) -> (f64, usize) {
        let _ = take_stream_reg_times();
        crate::design::motion::freeze(Some(std::time::Duration::ZERO));
        cancel_reflow(ws, cx);
        draw(cx, ws, (w, 900.));
        let times = take_stream_reg_times();
        (
            times.iter().map(|t| t.as_secs_f64() * 1000.).sum(),
            times.len(),
        )
    }
    let long = REFLOW_NOTE.repeat(12);
    let mut cold = Vec::new();
    let mut cold_paras = 0;
    for i in 0..20u32 {
        let (ws, cx) = open_reflow_note_with_text(cx, &long, 1440.);
        let (ms, paras) = draw_reg(cx, &ws, 1000. + i as f32 * 7.);
        cold_paras = paras;
        cold.push(ms);
        motion::freeze(None);
    }
    summarize("cold (20 fresh opens)", &cold, cold_paras);
    let (ws, cx) = open_reflow_note_with_text(cx, &long, 1440.);
    let mut warm = Vec::new();
    let mut warm_paras = 0;
    for i in 0..20u32 {
        let w = if i % 2 == 0 { 1000. } else { 1440. };
        let (ms, paras) = draw_reg(cx, &ws, w);
        warm_paras = paras;
        warm.push(ms);
    }
    summarize("warm (20 alternating draws)", &warm, warm_paras);
    motion::freeze(None);
}

/// F01 (desktop audit): at 800, 1024 and 1100 wide the title and the body share one left
/// edge, and no body glyph runs past the pane's right inset. The guest still that prompted
/// this froze the reflow glide mid-flight; the settled layout is what must hold.
#[gpui::test]
fn title_and_body_share_an_edge_at_narrow_widths(cx: &mut TestAppContext) {
    // A sibling test may leave the motion clock frozen mid-glide; this asserts the settled
    // layout, so pin every cold-open glide at its landed age BEFORE the note opens (a leg
    // begun before the freeze keeps its real age, which is what made a freeze-after-open
    // read mid-glide whatever the frozen age) and hold the legs' first-paint clock, stepped
    // by hand below: no frame's age depends on wall time or on how fast the machine drew
    // the last one. Each width opens fresh (a cold layout, as in production at that window
    // size) rather than resizing in place.
    crate::design::motion::freeze(Some(std::time::Duration::from_secs(2)));
    crate::design::motion::hold_frame_clock();
    crate::design::motion::set_reflow_for_test(false);
    crate::design::motion::set_test_level(None);
    let text = "# A street is a room without a ceiling\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings, and it has furniture, or it ought to. It has a door, which is a place to come in.\n\n- Somebody should learn how to be a room with a ceiling again\n- The rain kept off the people standing under the awnings\n";
    for (w, h) in [(800., 600.), (1024., 768.), (1100., 750.)] {
        let (ws, cx) = open_with_text(cx, text);
        let (body, _) = text_block(&ws, cx);
        let title = crate::editor::core::TITLE;
        // Settle first: a cold open glides (the sidebar landing, the title's travel, the
        // stream-in), so probe frame by frame until title and body agree (bounded by
        // frames, not wall time: each step advances the harness clock and the held
        // first-paint clock past every leg's first-paint guard), then assert for good.
        let mut settled = None;
        for _ in 0..40 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(16));
            crate::design::motion::advance_frame_clock(std::time::Duration::from_millis(16));
            gpui::start_glyph_probe();
            draw(cx, &ws, (w, h));
            let taken = gpui::take_glyph_probe();
            // Last paint of a glyph wins (a resize frame may paint the column twice),
            // at the editor's own size for the block: other surfaces paint the same
            // blocks' glyphs in UI text (the catalogue lists the title, the status bar
            // repeats it), and which of them painted last must not stand in for the
            // editor's rows. The editor sets a block at its largest size on screen.
            let mut own: std::collections::HashMap<u64, f32> = std::collections::HashMap::new();
            for (tag, _, _, size, index, ..) in &taken {
                if *index != usize::MAX {
                    let e = own.entry(*tag).or_insert(0.);
                    *e = e.max(f32::from(*size));
                }
            }
            let mut by_index: std::collections::HashMap<(u64, usize), (f32, f32)> =
                std::collections::HashMap::new();
            for (tag, _, _, size, index, origin, advance, ..) in &taken {
                if *index != usize::MAX && own.get(tag) == Some(&f32::from(*size)) {
                    by_index.insert((*tag, *index), (f32::from(origin.x), f32::from(*advance)));
                }
            }
            let min_x = |block: u64| {
                by_index
                    .iter()
                    .filter(|((tag, _), _)| *tag == block)
                    .map(|(_, (x, _))| *x)
                    .min_by(f32::total_cmp)
            };
            if let (Some(title_x), Some(body_x)) = (min_x(title.0), min_x(body.0))
                && (title_x - body_x).abs() <= 1.5
            {
                let body_right = by_index
                    .iter()
                    .filter(|((tag, _), _)| *tag == body.0)
                    .map(|(_, (x, adv))| x + adv)
                    .max_by(f32::total_cmp)
                    .expect("body");
                settled = Some((title_x, body_x, body_right));
                break;
            }
        }
        let (title_x, body_x, body_right) =
            settled.unwrap_or_else(|| panic!("{w}x{h}: title and body never settled to one edge"));
        assert!(
            (title_x - body_x).abs() <= 1.5,
            "{w}x{h}: title at {title_x} but body at {body_x}"
        );
        assert!(
            body_right <= w - 16.,
            "{w}x{h}: body runs to {body_right}, past the pane"
        );
    }
    crate::design::motion::release_frame_clock();
    crate::design::motion::freeze(None);
}

/// The resize pile-up, fixed in one coordinate space: on a 1100 -> 800 window resize every
/// block streams from where it was last painted (the column move folded into the legs once,
/// block heights from this change's deltas alone) and paints on every frame — no two blocks'
/// painted bounds overlap on any frame, no glyph whose last place is inside the new pane is
/// ever dropped (the old first frame dropped the heading and the in-pane glyphs of the blocks
/// that changed), and the landed frame is the settled layout. Glyphs whose last place is past
/// the new pane's right edge start off-pane and stream in; the canvas clips them until then.
#[gpui::test]
fn a_resize_streams_without_piling_or_dropping_blocks(cx: &mut TestAppContext) {
    let text = "# A street is a room without a ceiling\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings, and it has furniture, or it ought to. It has a door, which is a place to come in, and it has a floor, which is the pavement. A room is somewhere you are allowed to do nothing in, and to stay there.\n\n## What makes a room\n\nA room is somewhere you are allowed to do nothing in for a while. People stand and have a conversation there, and leave their bags on the floor. It is not a room: you pass through it. Most new streets are wide and empty, and they are often very good at being somewhere you cannot stay.\n\nThe bench test is whether you stop. I tried the bench test on my own walk to the station, and most streets failed it completely.\n";
    let (ws, cx) = open_reflow_note_with_text(cx, text, 1100.);
    let blocks: Vec<u64> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("note").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| u.text && u.id != crate::editor::core::TITLE)
            .map(|u| u.id.0)
            .collect()
    });
    type GlyphMap = std::collections::BTreeMap<
        u64,
        std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>>,
    >;
    fn capture(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) -> GlyphMap {
        gpui::start_glyph_probe();
        draw(cx, ws, size);
        let mut by_tag: GlyphMap = std::collections::BTreeMap::new();
        for (tag, _, _, _, index, origin, advance, lh, ..) in gpui::take_glyph_probe() {
            if index != usize::MAX {
                by_tag
                    .entry(tag)
                    .or_default()
                    .insert(index, gpui::Bounds::new(origin, gpui::size(advance, lh)));
            }
        }
        by_tag
    }
    fn bounds_of(
        glyphs: &std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>>,
    ) -> (f32, f32, f32, f32) {
        (
            glyphs
                .values()
                .map(|b| f32::from(b.left()))
                .fold(f32::MAX, f32::min),
            glyphs
                .values()
                .map(|b| f32::from(b.right()))
                .fold(0f32, f32::max),
            glyphs
                .values()
                .map(|b| f32::from(b.top()))
                .fold(f32::MAX, f32::min),
            glyphs
                .values()
                .map(|b| f32::from(b.bottom()))
                .fold(0f32, f32::max),
        )
    }
    // Land on the real clock (the frozen clock stops leg ages where they were set), then the
    // reference captures below read plain layouts, not mid-glide paint.
    fn settle_real(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
        crate::design::motion::freeze(None);
        draw(cx, ws, size);
        for _ in 0..100 {
            if reflow_state(ws, cx).1 == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            frame(ws, cx);
        }
    }
    // The last-painted places at 1100: glyphs inside the 800x900 pane must never vanish.
    // Both references settle on the real clock first: a frozen clock captures mid-glide paint,
    // not the layout the stream starts from.
    settle_real(&ws, cx, (1100., 900.));
    let at1100 = capture(&ws, cx, (1100., 900.));
    let in_pane_old: std::collections::BTreeMap<u64, Vec<usize>> = blocks
        .iter()
        .map(|id| {
            let idx = at1100
                .get(id)
                .map(|g| {
                    g.iter()
                        .filter(|(_, b)| {
                            f32::from(b.right()) <= 800. && f32::from(b.bottom()) <= 900.
                        })
                        .map(|(ix, _)| *ix)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            (*id, idx)
        })
        .collect();
    // The settled layout at 800: what the landed frame must equal, glyphs complete.
    settle_real(&ws, cx, (800., 900.));
    let settled = capture(&ws, cx, (800., 900.));
    let checked_blocks: Vec<u64> = blocks
        .iter()
        .copied()
        .filter(|id| settled.get(id).is_some_and(|g| g.len() >= 10))
        .collect();
    assert!(
        checked_blocks.len() >= 3,
        "the settled reference paints too few blocks: {checked_blocks:?}"
    );
    // Back to 1100 settled (real clock, so no glide is in flight), then the step under test.
    settle_real(&ws, cx, (1100., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (800., 900.));
    let mut saw_stream = false;
    let mut joined: std::collections::HashSet<u64> = std::collections::HashSet::new();
    for ms in [0u64, 16, 32, 48, 80, 120, 160] {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let got = capture(&ws, cx, (800., 900.));
        let (active, _, _, _) = reflow_state(&ws, cx);
        saw_stream |= active;
        let mut rows: Vec<(u64, (f32, f32, f32, f32))> = Vec::new();
        for id in &checked_blocks {
            // A block below the old fold joins when the page walk reaches it at the new
            // heights (a frame or two after the change); from then on it paints every frame.
            let Some(glyphs) = got.get(id).filter(|g| !g.is_empty()) else {
                assert!(
                    !joined.contains(id),
                    "{ms} ms: block {id} vanished mid-stream after joining"
                );
                assert!(
                    in_pane_old[id].is_empty(),
                    "{ms} ms: block {id} painted nothing mid-stream"
                );
                continue;
            };
            joined.insert(*id);
            // Completeness of the paint tables, every frame until landing: each glyph last
            // painted inside the pane has a live stream entry (or, on the word table, a unit)
            // with ink. Probe-painted completeness mid-stream is not asserted glyph by glyph:
            // the paint walk culls where the greedy wrap and GPUI's wrap boundaries disagree
            // (absorbed per word by the stream tests above) and where a corridor runs past
            // the pane edge — both leave the table, and the landed probe frame, intact.
            if ms < 160 {
                let stream = stream_glyphs_of(&ws, cx, delu_doc::model::BlockId(*id));
                let units = if stream.is_empty() {
                    ws.read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .map(|e| e.read(cx).reflow_units_debug(delu_doc::model::BlockId(*id)))
                            .unwrap_or_default()
                    })
                } else {
                    Vec::new()
                };
                for ix in &in_pane_old[id] {
                    let live = if stream.is_empty() {
                        units.iter().any(|u| u.0.contains(ix))
                    } else {
                        stream
                            .iter()
                            .any(|g| g.range.start == *ix && g.opacity > 0.)
                    };
                    assert!(
                        live,
                        "{ms} ms: block {id} glyph {ix} has no live stream/word entry mid-stream"
                    );
                }
            }
            rows.push((*id, bounds_of(glyphs)));
        }
        // No full-ink glyph of one block over a glyph of the next: corridor glyphs cross
        // the leading between rows at the 0.40 floor by design (L9), and the greedy/GPUI
        // wrap-boundary divergence shifts a few glyphs' walk places — union bounds can
        // therefore touch mid-stream without any full-ink overlap.
        let mut opacity_of = |id: u64, ix: usize| -> f32 {
            stream_glyphs_of(&ws, cx, delu_doc::model::BlockId(id))
                .iter()
                .find(|g| g.range.start == ix)
                .map_or(1., |g| g.opacity)
        };
        for w in rows.windows(2) {
            let (id_a, id_b) = (w[0].0, w[1].0);
            for (ix, ba) in &got[&id_a] {
                if opacity_of(id_a, *ix) <= 0.45 {
                    continue;
                }
                for (jx, bb) in &got[&id_b] {
                    if opacity_of(id_b, *jx) <= 0.45 {
                        continue;
                    }
                    let overlap = f32::from(ba.right()).min(f32::from(bb.right()))
                        - f32::from(ba.left()).max(f32::from(bb.left()));
                    let voverlap = f32::from(ba.bottom()).min(f32::from(bb.bottom()))
                        - f32::from(ba.top()).max(f32::from(bb.top()));
                    assert!(
                        overlap <= 0.5 || voverlap <= 0.5,
                        "{ms} ms: glyph {ix} of block {id_a} overlaps glyph {jx} of block {id_b} at full ink: {ba:?} vs {bb:?}"
                    );
                }
            }
        }
        if ms == 160 {
            for (id, b) in &rows {
                let want_glyphs = &settled[id];
                let want = bounds_of(want_glyphs);
                assert_eq!(
                    got[id].len(),
                    want_glyphs.len(),
                    "landed frame: block {id} glyph count differs from settled"
                );
                assert!(
                    (b.0 - want.0).abs() <= 1.5
                        && (b.1 - want.1).abs() <= 1.5
                        && (b.2 - want.2).abs() <= 1.5
                        && (b.3 - want.3).abs() <= 1.5,
                    "landed frame: block {id} bounds {b:?} differ from settled {want:?}"
                );
            }
        }
    }
    assert!(saw_stream, "the resize never streamed (no active frame)");
    assert_eq!(
        joined.len(),
        checked_blocks.len(),
        "not every block joined the stream: {joined:?} of {checked_blocks:?}"
    );
    crate::design::motion::freeze(None);
}
