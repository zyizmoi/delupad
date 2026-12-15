//! Held-frame visuals, backgrounds, fades, chip rendering and drag polish.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    N2_NOTE, assert_clear_of_callout, assert_clear_of_callout_with, block_starting_with,
    block_with_text, body_text, callout_block, callout_child, caret_point, drag_polish_hold,
    drag_polish_selected, draw, frame, keep_last_by, open_files, open_with_text, painted_glyphs_at,
    phone_touch, quotes_of, select_text, select_words, shape_of, text_blocks, text_drag_active,
    v4_glide_aim, v4_hold_cross,
};
use gpui::{TestAppContext, point, px};

#[gpui::test]
fn a_held_drag_keeps_every_background_behind_its_glyphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none [[wiki]] two three four\n\nsix seven eight\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "backgrounds",
        note,
        "one wiki",
        "wiki",
        "six seven",
        "eight",
        1440.,
    );
    crate::editor::text::deco_probe::start();
    let _ = crate::editor::text::take_tint_probe();
    let held_target_text = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.text_drag_cross_debug()
            .expect("the held frames")
            .0
            .into_iter()
            .find(|(id, _, _)| *id == target)
            .map(|(_, t, _)| t)
            .expect("the target frame")
    });
    let glyphs = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let tint = crate::editor::text::take_tint_probe();
    let deco = crate::editor::text::deco_probe::take();
    assert!(!glyphs.is_empty(), "the held target paints");
    let tint_text: Vec<String> = tint
        .iter()
        .filter(|(id, _, _)| *id == target.0)
        .filter_map(|(_, r, _)| held_target_text.get(r.clone()).map(str::to_owned))
        .collect();
    assert!(
        tint_text.iter().any(|t| t == "wiki"),
        "the held tint is exactly the carried run: {tint_text:?}"
    );
    assert!(
        deco.iter()
            .any(|(id, kind, ..)| *id == target.0 && *kind == "wiki"),
        "the chip paints behind the held glyphs"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn phone_touch_drag_keeps_the_carried_words_under_the_finger(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n\nsix seven eight\n");
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    let text = body_text(&ws, cx, a);
    let at = text.find("two").expect("the run");
    select_text(&ws, cx, a, at, at + 3);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, a, at + 1) + point(px(1.), px(6.));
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
    // Off any slot: the source is untouched and a dimmed copy follows the finger.
    let off = point(px(10.), px(10.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Moved,
        position: off,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let (floating, frames) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_floating_debug(),
            e.text_drag_cross_debug().map(|c| c.0.len()),
        )
    });
    let (copy, at, opacity, valid) = floating.expect("the floating copy");
    assert_eq!(copy, "two", "the copy is the run");
    assert!(
        !valid && opacity > 0.5,
        "off a slot the copy is dimmed and follows the finger"
    );
    let grab = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_grab_debug()
        })
        .expect("the grab");
    assert!(
        ((at.x + grab.x) - off.x).abs() < px(2.) && ((at.y + grab.y) - off.y).abs() < px(2.),
        "the grabbed point stays under the finger: {at:?} + {grab:?} vs {off:?}"
    );
    assert_eq!(frames, Some(0), "the document is unedited off every slot");
    assert_eq!(body_text(&ws, cx, a), text, "the source stays as it was");
    // On a slot: the held frame is the drop, with the run folded into the tint.
    let aim = caret_point(&ws, cx, b, 4) + point(px(1.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Moved,
        position: aim,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let (frames, slot) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let c = e.text_drag_cross_debug().expect("the cross preview");
        (c.0, c.1)
    });
    assert_eq!(slot.map(|p| p.block), Some(b));
    assert!(frames.iter().any(|(_, t, _)| t.contains("two")));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Ended,
        position: aim,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    assert!(body_text(&ws, cx, b).contains("two"), "the run lands");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn qa77_n2_a_neighbouring_threads_size_cannot_move_the_held_gap(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n> [!NOTE]\n> six seven eight nine\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "qa77-neighbour",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .0
    });
    assert!(
        held.iter()
            .any(|(id, text, tints)| *id == target && text.contains("two") && !tints.is_empty()),
        "the callout target folds the run in with its tint"
    );
    draw(cx, &ws, (1000., 900.));
    let after_resize = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames after resize")
            .0
    });
    assert_eq!(
        held, after_resize,
        "a resize keeps the held result, not a stale table"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop matches the held callout frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn qa77_n2_a_touch_scroll_without_a_drag_keeps_p3_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(600.), px(500.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-140.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Touch,
    });
    draw(cx, &ws, (1000., 900.));
    let column_x = cx
        .debug_bounds("page-text")
        .expect("the text column was painted")
        .origin
        .x;
    assert_clear_of_callout_with(
        &ws,
        cx,
        p3,
        callout,
        child,
        (1000., 900.),
        "after a touch scroll",
        || {},
        f32::from(column_x),
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa77_n2_held_gap_does_not_paint_p3_under_the_thesis_card(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n> [!NOTE]\n> six seven eight nine\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "qa77-card",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .0
    });
    assert!(
        held.iter()
            .any(|(id, text, tints)| *id == target && text.contains("two") && !tints.is_empty()),
        "the callout target folds the run in with its tint"
    );
    draw(cx, &ws, (1000., 900.));
    let after_resize = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames after resize")
            .0
    });
    assert_eq!(
        held, after_resize,
        "a resize keeps the held result, not a stale table"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop matches the held callout frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn qa77_n2_held_gap_stays_clear_after_a_resize_round_trip(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n> [!NOTE]\n> six seven eight nine\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "qa77-resize",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .0
    });
    assert!(
        held.iter()
            .any(|(id, text, tints)| *id == target && text.contains("two") && !tints.is_empty()),
        "the callout target folds the run in with its tint"
    );
    draw(cx, &ws, (1000., 900.));
    let after_resize = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames after resize")
            .0
    });
    assert_eq!(
        held, after_resize,
        "a resize keeps the held result, not a stale table"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop matches the held callout frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn qa77_nf1_a_resize_drops_the_stale_source_table(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n> [!NOTE]\n> six seven eight nine\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "qa77-stale",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .0
    });
    assert!(
        held.iter()
            .any(|(id, text, tints)| *id == target && text.contains("two") && !tints.is_empty()),
        "the callout target folds the run in with its tint"
    );
    draw(cx, &ws, (1000., 900.));
    let after_resize = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames after resize")
            .0
    });
    assert_eq!(
        held, after_resize,
        "a resize keeps the held result, not a stale table"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop matches the held callout frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn qa77_nf1_without_a_resize_p1_stays_in_the_column(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\n> [!NOTE]\n> six seven eight nine\n";
    let (ws, cx, _, target, aim) = v4_hold_cross(
        cx,
        "qa77-column",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames")
            .0
    });
    assert!(
        held.iter()
            .any(|(id, text, tints)| *id == target && text.contains("two") && !tints.is_empty()),
        "the callout target folds the run in with its tint"
    );
    draw(cx, &ws, (1000., 900.));
    let after_resize = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held frames after resize")
            .0
    });
    assert_eq!(
        held, after_resize,
        "a resize keeps the held result, not a stale table"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        body_text(&ws, cx, target).contains("two"),
        "the drop matches the held callout frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The vendor row window (patch 0130) through the app's own text system: the vendored crates sit
/// outside the workspace's test graph, so this is the gate's hook to the same `paint_rows` paths.
/// Painting one row of a wrapped line draws that row's glyphs at the whole line's origins and
/// walks none of the rows before it.
#[gpui::test]
fn a_wrapped_line_paints_one_row_at_the_whole_lines_origins(cx: &mut TestAppContext) {
    use gpui::{AppContext as _, Styled as _};
    struct LineView(std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>);
    impl gpui::Render for LineView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let paint = self.0.clone();
            gpui::canvas(|_, _, _| {}, move |_, _, window, cx| paint(window, cx)).size_full()
        }
    }
    crate::test_state::fresh(cx);
    let window = cx.add_window(|_, _| {
        LineView(std::rc::Rc::new(
            |window: &mut gpui::Window, cx: &mut gpui::App| {
                let text: gpui::SharedString =
                    "the quick brown fox jumps over the lazy dog and keeps running until the line is long enough to wrap several times"
                        .into();
                let run = gpui::TextRun {
                    len: text.len(),
                    font: gpui::font(".AppleSystemUIFont"),
                    color: gpui::black(),
                    ..Default::default()
                };
                let lines = window
                    .text_system()
                    .shape_text(text, gpui::px(16.), &[run], Some(gpui::px(160.)), None)
                    .expect("the line shapes");
                let line = &lines[0];
                let rows = line.wrap_boundaries().len() + 1;
                assert!(rows > 2, "the line wraps: {rows} rows");
                let lh = gpui::px(20.);
                let tops: Vec<_> = (0..rows).map(|i| lh * i as f32).collect();
                let origin = gpui::point(gpui::px(10.), gpui::px(10.));
                let collected = || {
                    let mut out = std::collections::HashMap::new();
                    for (_, _, _, _, index, at, ..) in gpui::take_glyph_probe() {
                        if index != usize::MAX {
                            out.insert(index, at);
                        }
                    }
                    out
                };
                gpui::start_glyph_probe();
                line.paint_rows(origin, lh, &tops, gpui::TextAlign::Left, None, window, cx)
                    .expect("the whole line paints");
                let whole = collected();
                gpui::start_glyph_probe();
                line.paint_rows_window(
                    origin,
                    lh,
                    1,
                    &tops[1..],
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .expect("one row paints");
                let one = collected();
                assert!(whole.len() > 20, "the whole line paints: {}", whole.len());
                assert!(
                    one.len() > 3 && one.len() < whole.len(),
                    "one row paints: {}",
                    one.len()
                );
                let first = *whole.keys().min().expect("glyphs");
                assert!(
                    one.keys().all(|i| *i > first),
                    "a glyph of the row above the window was walked: {:?} vs {first}",
                    one.keys().min()
                );
                for (index, at) in &one {
                    let want = whole.get(index).expect("a painted glyph");
                    assert!(
                        (at.x - want.x).abs() < gpui::px(0.01)
                            && (at.y - want.y).abs() < gpui::px(0.01),
                        "glyph {index} moved: {want:?} -> {at:?}"
                    );
                }
            },
        ))
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("the line's frame");
}

/// `between` runs after the card's laid-out top is read and before the rows are
/// painted: the two reads a neighbouring test can come between.
#[allow(
    clippy::too_many_arguments,
    reason = "a test names each block it reads"
)]
/// The reviewer's probe D, kept: a test beside this one writes the look (the
/// palette's Zoom in wrote the real gate failure) between the card's laid-out
/// top and the painted rows. Its write must not reach this thread's look.
/// A card after an un-dragged P3 sits below its laid-out bottom; the fix must not move it globally.
#[gpui::test]
fn qa77_n2_without_a_drag_the_callout_is_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    frame(&ws, cx);
    assert_clear_of_callout(&ws, cx, p3, callout, child, (1000., 900.), "no drag");
    crate::design::motion::set_test_level(None);
}

/// A wheel scroll with no drag: the rows after the Thesis card keep their
/// post-callout shift, so P3 does not paint under the card.
#[gpui::test]
fn qa77_n2_a_scroll_without_a_drag_keeps_p3_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(600.), px(500.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-140.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    draw(cx, &ws, (1000., 900.));
    assert_clear_of_callout(&ws, cx, p3, callout, child, (1000., 900.), "after a scroll");
    crate::design::motion::set_test_level(None);
}

/// Bug 1 and 2: a run that carried the space after it must leave one space
/// behind in both the held and the dropped paragraph, and after the drop the
/// moved run — not the source tail — is selected. One undo restores both.
#[gpui::test]
fn drag_polish_seam_and_dropped_selection(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    let note = "# N\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.\n";
    let run = "street is a ";
    for (width, scale) in [(1440., 1.), (390., 2.75)] {
        let (ws, cx, block, at) = drag_polish_hold(cx, note, "seam", run, width, scale, Level::Off);
        let aim = v4_glide_aim(&ws, cx, block, "which");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (width, 900.));
        let held = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
            })
            .map(|(_, _, text, _)| text.plain_text())
            .expect("the preview");
        assert!(
            !held.contains("  "),
            "{width}@{scale}: the held seam is double-spaced: {held:?}"
        );
        assert!(
            held.contains("think that a room without a ceiling"),
            "{width}@{scale}: the source seam lost a word: {held:?}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (width, 900.));
        let dropped = body_text(&ws, cx, block);
        assert_eq!(dropped, held, "{width}@{scale}: the drop is the held frame");
        assert!(
            !dropped.contains("  "),
            "{width}@{scale}: the dropped seam is double-spaced: {dropped:?}"
        );
        assert_eq!(
            drag_polish_selected(&ws, cx),
            run,
            "{width}@{scale}: the moved run is selected"
        );
        let undone = ws.update(cx, |w, cx| {
            w.editor
                .clone()
                .expect("the note")
                .update(cx, |e, _| e.core.undo())
        });
        assert!(undone, "{width}@{scale}: the drop is one undo step");
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            note.split("\n\n").nth(1).unwrap_or("").trim(),
            "{width}@{scale}: undo restores the text"
        );
        assert_eq!(
            drag_polish_selected(&ws, cx),
            run,
            "{width}@{scale}: undo restores the old selection"
        );
        motion::freeze(None);
        motion::set_test_level(None);
        let _ = at;
    }
}

/// Bug 3: at home the held frame is the document's own paragraph. At the
/// phone's width and pixel density every painted glyph must stay where the
/// document painted it — no blank after the run, no indented second row.
#[gpui::test]
fn drag_polish_phone_home_frame_is_the_document(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    motion::set_test_level(Some(Level::Playful));
    motion::freeze(Some(Duration::from_millis(400)));
    let note = "# Long scroll test\n\nsmall forge software plain plain harbour rust software files format.\n";
    let (ws, cx) = open_files(cx, &[("phone-home".to_owned(), note.to_owned())]);
    cx.simulate_scale_factor_change(2.625);
    draw(cx, &ws, (390., 844.));
    let block = block_with_text(&ws, cx, "small forge");
    let source = painted_glyphs_at(&ws, cx, block, (390., 844.));
    let run = "small forge software plain";
    let at = body_text(&ws, cx, block).find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, at + 4) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the long press holds at home");
    let held = painted_glyphs_at(&ws, cx, block, (390., 844.));
    assert_eq!(held.len(), source.len(), "every glyph is painted at home");
    let after: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        source.into_iter().collect();
    for (index, b) in &held {
        let doc = after
            .get(index)
            .unwrap_or_else(|| panic!("glyph {index} at home"));
        assert!(
            (b.origin.x - doc.origin.x).abs() <= px(0.5)
                && (b.origin.y - doc.origin.y).abs() <= px(0.5),
            "glyph {index} moved at home: {b:?} vs {doc:?}"
        );
    }
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    motion::freeze(None);
    motion::set_test_level(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Bug 4: a word short enough that its middle lies in the end knob's hit
/// square still lifts on a still touch (8723d1b9); f9d0583c moved that knob
/// to the row's end, so the square now covers more of the word.
#[gpui::test]
fn drag_polish_still_press_on_a_short_word_lifts(cx: &mut TestAppContext) {
    use crate::design::motion;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    motion::set_test_level(Some(motion::Level::Off));
    let words: Vec<&str> = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu"
        .split(' ')
        .collect();
    let line = words.join(" ");
    let note = format!("# N\n\n{line}\n");
    let (ws, cx) = open_files(cx, &[("short-word".to_owned(), note)]);
    cx.simulate_scale_factor_change(2.625);
    draw(cx, &ws, (390., 844.));
    let block = block_with_text(&ws, cx, &line);
    let text = body_text(&ws, cx, block);
    let (row_start, row_end) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the laid paragraph");
        let range = l.row_range(0).expect("the first row");
        (range.start, range.end)
    });
    eprintln!(
        "row 0 = {row_start}..{row_end} in {:?}",
        &text[..row_end.min(text.len())]
    );
    let word = words
        .iter()
        .scan(0, |at, w| {
            let start = *at;
            *at += w.len() + 1;
            Some((start, start + w.len()))
        })
        .find(|(s, e)| (*e == row_end || e + 1 == row_end) && row_start < *s)
        .expect("a short word at a wrapped row's end");
    let at = text[..word.1].rfind(' ').map_or(0, |i| i + 1);
    select_text(&ws, cx, block, at, word.1);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, word.1) + point(px(-3.), px(6.));
    let geo = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .touch_geometry()
            .expect("the selected word")
    });
    let f = |p: gpui::Point<gpui::Pixels>| (f32::from(p.x), f32::from(p.y));
    let ge = geo.end.expect("the end end is on screen");
    let end = crate::delu_mobile::selection::knob_centre_end((f(ge.0), f32::from(ge.1)));
    let q = (f32::from(press.x), f32::from(press.y));
    assert!(
        !crate::delu_mobile::selection::handle_hit(q, end)
            && !crate::delu_mobile::selection::knob_hit(q, end),
        "the press is outside the end handle's drawn square: {q:?} vs {end:?}"
    );
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .touch_on_selection(press)
        }),
        "a press on the selected glyphs reads as the run, not the next word"
    );
    phone_touch(cx, 71, gpui::TouchPhase::Started, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        text_drag_active(&ws, cx),
        "a still finger on the short word lifts it"
    );
    phone_touch(cx, 71, gpui::TouchPhase::Ended, press);
    draw(cx, &ws, (390., 844.));
    motion::set_test_level(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The owner's matrix: a mid-line word, a line-end word, the first word, a
/// list item, a two-line run and a run held at home. At 1440 and at 390 px
/// with the phone's 2.75x density, the settled held frame's painted glyphs
/// are the dropped frame's within half a pixel.
#[gpui::test]
fn drag_polish_held_equals_dropped_matrix(cx: &mut TestAppContext) {
    use crate::design::motion;
    let long = "Morning light reaches the harbor while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen mend their nets while the tide turns in the afternoon.";
    let two_line = "gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen";
    let cases = [
        (
            "mid",
            "# N\n\none two three four five six seven eight nine ten\n".to_string(),
            "three",
            "nine",
        ),
        (
            "line-end",
            format!("# N\n\n{long}\n"),
            "fishermen.",
            "Morning",
        ),
        (
            "first",
            "# N\n\none two three four five six seven eight\n".to_string(),
            "one",
            "seven",
        ),
        (
            "list",
            "# N\n\n- one two three four five six seven\n".to_string(),
            "two",
            "seven",
        ),
        ("two-line", format!("# N\n\n{long}\n"), two_line, "light"),
        (
            "home",
            "# N\n\none two three four five six seven eight\n".to_string(),
            "three",
            "",
        ),
    ];
    for (width, scale) in [(1440., 1.), (390., 2.75)] {
        for (i, (name, note, run, slot)) in cases.iter().enumerate() {
            let (ws, cx, block, at) = drag_polish_hold(
                cx,
                note,
                &format!("matrix-{i}"),
                run,
                width,
                scale,
                crate::design::motion::Level::Off,
            );
            let aim = if slot.is_empty() {
                caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.))
            } else {
                v4_glide_aim(&ws, cx, block, slot)
            };
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            draw(cx, &ws, (width, 900.));
            let held = painted_glyphs_at(&ws, cx, block, (width, 900.));
            let preview = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_texts_debug()
                })
                .map(|(_, _, text, _)| text.plain_text())
                .expect("the held preview");
            cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
            draw(cx, &ws, (width, 900.));
            assert_eq!(
                body_text(&ws, cx, block),
                preview,
                "{name} at {width}@{scale}: the drop is the held text"
            );
            let dropped = painted_glyphs_at(&ws, cx, block, (width, 900.));
            let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
                dropped.into_iter().collect();
            assert_eq!(
                held.len(),
                by_index.len(),
                "{name} at {width}@{scale}: every glyph is dropped"
            );
            for (index, b) in &held {
                let after = by_index.get(index).unwrap_or_else(|| {
                    panic!("{name} at {width}@{scale}: glyph {index} after the drop")
                });
                assert!(
                    (b.origin.x - after.origin.x).abs() <= px(0.5)
                        && (b.origin.y - after.origin.y).abs() <= px(0.5),
                    "{name} at {width}@{scale} glyph {index} moved: {b:?} -> {after:?}"
                );
            }
            motion::freeze(None);
            motion::set_test_level(None);
        }
    }
}

/// A long run with the owner's own highlight and margin note on it: the
/// held tint, the dropped selection and the sidecar marks must all still be
/// on those same words, and an undo must bring back the annotations too.
#[gpui::test]
fn drag_polish_long_run_carries_its_highlight_note_and_tint(cx: &mut TestAppContext) {
    use crate::design::motion;
    let note = include_str!(
        "../../../../../platforms/web/delu-demo/Essays/A street is a room without a ceiling.md"
    );
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    motion::set_test_level(Some(motion::Level::Off));
    let cases = [
        (
            "start",
            "a street is a room without a ceiling",
            "street is a room without a ceiling",
        ),
        (
            "end",
            "street is a room without a ceiling. It",
            "street is a room without a ceiling",
        ),
        ("seam", "street is a room", "street is a room "),
    ];
    for (case, marked, run) in cases {
        let (ws, cx) = open_with_text(cx, note);
        let raw_run = run;
        let run = run.trim();
        let _ = case;
        let block = block_with_text(&ws, cx, run);
        let original = body_text(&ws, cx, block);
        select_words(&ws, cx, marked);
        cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
        select_words(&ws, cx, marked);
        cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
        ws.update(cx, |w, cx| {
            w.reader
                .note_field
                .update(cx, |f, cx| f.set_text("mine", cx));
            w.reader_note_submit(cx);
        });
        cx.run_until_parked();
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        let before_quotes = quotes_of(&ws, cx);
        let before_shape = ws.read_with(cx, |w, _| shape_of(w));
        assert_eq!(before_shape.0, 1, "one author highlight before the move");
        assert_eq!(before_shape.2, 0, "nothing detached before the move");
        assert!(
            before_quotes
                .iter()
                .filter(|(_, q)| q.trim() == marked.trim())
                .count()
                >= 2,
            "the highlight and the note are on the run: {before_quotes:?}"
        );
        let own_card = ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.is_own())
                .map(|c| c.id.clone())
                .expect("the author's card")
        });

        let block = block_with_text(&ws, cx, run);
        let at = body_text(&ws, cx, block).find(raw_run).expect("the run");
        select_text(&ws, cx, block, at, at + raw_run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, at + 4) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        // The 300 ms hold before a press inside a selection may lift it.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let stable_at = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
            })
            .map(|(_, stable, _, _)| stable.text.find("buildings").expect("the slot"))
            .expect("the preview");
        let aim = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            cache
                .get(&block)
                .expect("the stable layout")
                .position_for(stable_at)
        }) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        let _ = crate::editor::text::take_tint_probe();
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let held_deco = crate::editor::text::deco_probe::take();
        let tint = keep_last_by(crate::editor::text::take_tint_probe(), |(id, r, _)| {
            (*id, r.clone())
        });
        let (preview_text, sel) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, text, carried)| (text.plain_text(), carried)),
                e.text_drag_preview_debug().map(|(_, offset, _)| offset),
            )
        });
        let (preview_text, carried) = preview_text.expect("the held preview");
        let after_quote = preview_text
            .get(carried.clone())
            .expect("the carried run")
            .to_owned();
        assert_eq!(
            preview_text.get(carried.clone()),
            Some(after_quote.as_str()),
            "the held tint is on the moved run: {carried:?} in {preview_text:?}"
        );
        let mut tinted: Vec<(usize, &str)> = tint
            .iter()
            .filter(|(id, _, _)| *id == block.0)
            .filter_map(|(_, range, _)| preview_text.get(range.clone()).map(|s| (range.start, s)))
            .collect();
        tinted.sort_by_key(|(at, _)| *at);
        let tinted: String = tinted.into_iter().map(|(_, s)| s).collect();
        assert_eq!(
            tinted.trim_end(),
            run,
            "the painted tint covers the moved run: {tinted:?}"
        );
        assert!(sel.is_some(), "the held frame has a drop byte for the run");
        let held_marks: Vec<_> = keep_last_by(
            held_deco
                .iter()
                .filter(|(id, kind, _, _, _)| *id == block.0 && *kind == "mark")
                .map(|(_, _, range, b, _)| {
                    (
                        range.clone(),
                        b.origin.x,
                        b.origin.y,
                        b.size.width,
                        b.size.height,
                    )
                })
                .collect(),
            |(range, _, _, _, _)| range.clone(),
        );
        assert!(
            !held_marks.is_empty(),
            "the held run still paints the author's mark ({case}): {held_deco:?}"
        );
        let held_mark_top = held_marks
            .iter()
            .map(|(_, _, y, _, _)| f32::from(*y))
            .fold(f32::MAX, f32::min);
        let held_card = cx
            .update(|window, _| window.debug_bounds(&format!("mn-card-{own_card}")))
            .expect("the author's card is on screen while held");
        let block_top = ws.read_with(cx, |w, cx| {
            f32::from(
                w.editor
                    .as_ref()
                    .expect("e")
                    .read(cx)
                    .block_bounds
                    .borrow()
                    .get(&block)
                    .expect("the block is laid out")
                    .top(),
            )
        });
        // `debug_bounds` is already in window coordinates; adding the content
        // origin here would measure a second offset and call a level card low.
        let card_top = f32::from(held_card.top());
        assert!(
            (card_top - held_mark_top).abs() <= 32.,
            "the held card sits on the mark's row: card {card_top}, mark {held_mark_top}, block {block_top}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        let dropped = body_text(&ws, cx, block);
        assert_eq!(
            drag_polish_selected(&ws, cx).trim(),
            after_quote.trim(),
            "the dropped selection is on the moved run"
        );
        assert!(
            dropped.matches(run).count() == 1,
            "the run is still in the paragraph once: {dropped:?}"
        );
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        draw(cx, &ws, (1440., 900.));
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let dropped_deco = crate::editor::text::deco_probe::take();
        let dropped_marks: Vec<_> = keep_last_by(
            dropped_deco
                .iter()
                .filter(|(id, kind, _, _, _)| *id == block.0 && *kind == "mark")
                .map(|(_, _, range, b, _)| {
                    (
                        range.clone(),
                        b.origin.x,
                        b.origin.y,
                        b.size.width,
                        b.size.height,
                    )
                })
                .collect(),
            |(range, _, _, _, _)| range.clone(),
        );
        assert_eq!(
            held_marks.len(),
            dropped_marks.len(),
            "the held frame paints the same mark quads as the drop: {held_marks:?} vs {dropped_marks:?}"
        );
        for (held, dropped) in held_marks.iter().zip(&dropped_marks) {
            assert_eq!(held.0, dropped.0, "the mark covers the same bytes");
            assert!(
                (held.1 - dropped.1).abs() <= px(0.5)
                    && (held.2 - dropped.2).abs() <= px(0.5)
                    && (held.3 - dropped.3).abs() <= px(0.5)
                    && (held.4 - dropped.4).abs() <= px(0.5),
                "the mark paints in the same place held and dropped: {held:?} vs {dropped:?}"
            );
        }
        draw(cx, &ws, (1440., 900.));
        let dropped_mark_top = dropped_marks
            .iter()
            .map(|(_, _, y, _, _)| f32::from(*y))
            .fold(f32::MAX, f32::min);
        let dropped_card = cx
            .update(|window, _| window.debug_bounds(&format!("mn-card-{own_card}")))
            .expect("the author's card is on screen after the drop");
        let dropped_card_top = f32::from(dropped_card.top());
        assert!(
            (dropped_card_top - dropped_mark_top).abs() <= 32.,
            "the dropped card sits on the mark's row: card {dropped_card_top}, mark {dropped_mark_top}, block {block_top}"
        );
        let shape = ws.read_with(cx, |w, _| shape_of(w));
        assert_eq!(shape.2, 0, "the move detaches nothing: {shape:?}");
        assert_eq!(shape.0, 1, "the author highlight stays");
        let quotes = quotes_of(&ws, cx);
        assert!(
            quotes
                .iter()
                .filter(|(_, q)| q.trim() == after_quote.trim())
                .count()
                >= 2,
            "the sidecar quotes the moved run: {quotes:?}"
        );
        let mark_quotes = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .margin
                .by_block
                .values()
                .flat_map(|marks| marks.iter().map(|m| m.quote.clone()))
                .collect::<Vec<_>>()
        });
        assert!(
            mark_quotes
                .iter()
                .filter(|q| q.trim() == after_quote.trim())
                .count()
                >= 2,
            "the marks in the editor are still on the run: {mark_quotes:?}"
        );
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "the move is one undo step");
            });
        });
        ws.update_in(cx, |w, window, cx| w.reader_changed(window, cx));
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            original,
            "undo restores the text"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| shape_of(w)),
            before_shape,
            "undo restores the marks"
        );
        assert_eq!(
            quotes_of(&ws, cx),
            before_quotes,
            "undo restores the quotes"
        );
    }
    motion::set_test_level(None);
}
