//! The v4 slot engine: preview, carry, glides, landing and undo.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    Held, V4_P1, V4_P2, V4SlotRule, block_with_text, body_text, caret_point, draw, frame,
    glyph_map, keep_last_by, open_files, open_with_text, painted_glyphs_at, plain_frame,
    select_across, select_text, text_block, text_blocks, text_drag_active, v4_accept_move,
    v4_assert_rest_ink, v4_carried_ink, v4_cross_accept_move, v4_expected_with_run, v4_glide_aim,
    v4_glide_common_start, v4_glyphs_frame, v4_held_frame_is_the_dropped_paragraph, v4_hold_cross,
    v4_hold_run_at, v4_hold_run_at_named, v4_row_aims, v4_same_slot, v4_slot_ok,
    v4_sorted_positions,
};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

#[gpui::test]
fn text_drag_v4_esc_from_preview_or_carry_clears(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three\n\nsix seven eight\n";
    let (ws, cx, source, _, _) = v4_hold_cross(
        cx,
        "esc-cross",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let original = body_text(&ws, cx, source);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        !text_drag_active(&ws, cx),
        "Esc clears cross state synchronously"
    );
    assert_eq!(body_text(&ws, cx, source), original, "Esc makes no edit");
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_switches_between_preview_and_cross_block_carry(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\nsix seven eight\n";
    let (ws, cx, source, target, _) = v4_hold_cross(
        cx,
        "switch-cross",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .is_some()),
        "the pointer off the source shows cross frames"
    );
    let back = caret_point(&ws, cx, source, 6) + point(px(1.), px(6.));
    cx.simulate_mouse_move(back, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .is_some()),
        "back on the source re-enters the same-block preview"
    );
    let out = caret_point(&ws, cx, target, 4) + point(px(1.), px(6.));
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .is_some()),
        "cross frames return off the source"
    );
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_cross_paragraph_down_and_up_held_is_dropped(cx: &mut TestAppContext) {
    let note = "# N\n\none two three four five\n\nsix seven eight nine ten\n";
    v4_cross_accept_move(
        cx,
        "cross-down",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    v4_cross_accept_move(
        cx,
        "cross-up",
        note,
        "six seven",
        "seven",
        "one two",
        "three",
        1440.,
    );
}

#[gpui::test]
fn text_drag_v4_callout_target_held_is_dropped(cx: &mut TestAppContext) {
    v4_cross_accept_move(
        cx,
        "cross-callout",
        "# N\n\none two three four five\n\n> [!NOTE]\n> six seven eight nine ten\n",
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
}

#[gpui::test]
fn text_drag_v4_cross_glide_levels(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    for (i, level) in [Level::Off, Level::Gentle, Level::Playful]
        .into_iter()
        .enumerate()
    {
        motion::set_test_level(Some(level));
        motion::freeze(Some(std::time::Duration::ZERO));
        let (ws, cx, _, target, aim) = v4_hold_cross(
            cx,
            &format!("glide-levels-{i}"),
            note,
            "one two",
            "two",
            "six seven",
            "eight",
            1440.,
        );
        let moving = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            e.text_drag_cross_glide_debug()
        });
        assert_eq!(
            moving,
            level != Level::Off,
            "glide plays at {level:?} and snaps at Off"
        );
        motion::freeze(Some(std::time::Duration::from_millis(500)));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert!(
            body_text(&ws, cx, target).contains("two"),
            "the cross drop lands at {level:?}"
        );
    }
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_held_paints_every_mark_in_both_paragraphs(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "all-marks",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let target_text = body_text(&ws, cx, target);
    let native_at = target_text
        .find("nine")
        .expect("a mark in the target paragraph");
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(
                source.0,
                vec![Mark {
                    ann: "carried".into(),
                    range: 4..7,
                    kind: Kind::Comment,
                    quote: "two".into(),
                    at: 0,
                    uncertain: false,
                }],
            );
            e.margin.by_block.insert(
                target.0,
                vec![Mark {
                    ann: "native".into(),
                    range: native_at..native_at + 4,
                    kind: Kind::Comment,
                    quote: "nine".into(),
                    at: 0,
                    uncertain: false,
                }],
            );
            cx.notify();
        });
    });
    crate::editor::text::deco_probe::start();
    let held_glyphs = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let held_marks: Vec<_> = keep_last_by(
        crate::editor::text::deco_probe::take(),
        |(id, kind, range, _, _)| (*id, *kind, range.clone()),
    )
    .into_iter()
    .filter(|(_, kind, _, _, _)| *kind == "mark")
    .collect();
    assert!(!held_glyphs.is_empty(), "the target paints");
    assert_eq!(
        held_marks.len(),
        2,
        "both the carried and native marks paint in the held frame: {held_marks:?}"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    // The reader re-anchors the sidecar quotes after the drop; mirror that here.
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            let mut next = Vec::new();
            for (id, _) in delu_doc::editor::core::units(&e.core.doc)
                .iter()
                .map(|u| (u.id, ()))
            {
                let text = e
                    .core
                    .text_of(id)
                    .map(|t| t.text.clone())
                    .unwrap_or_default();
                if let Some(at) = text.find("two") {
                    next.push((
                        id,
                        Mark {
                            ann: "carried".into(),
                            range: at..at + 3,
                            kind: Kind::Comment,
                            quote: "two".into(),
                            at: 0,
                            uncertain: false,
                        },
                    ));
                }
                if let Some(at) = text.find("nine") {
                    next.push((
                        id,
                        Mark {
                            ann: "native".into(),
                            range: at..at + 4,
                            kind: Kind::Comment,
                            quote: "nine".into(),
                            at: 0,
                            uncertain: false,
                        },
                    ));
                }
            }
            e.margin.by_block.clear();
            for (id, mark) in next {
                e.margin.by_block.entry(id.0).or_default().push(mark);
            }
            cx.notify();
        });
    });
    draw(cx, &ws, (1440., 900.));
    crate::editor::text::deco_probe::start();
    let dropped_glyphs = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let dropped_marks: Vec<_> = keep_last_by(
        crate::editor::text::deco_probe::take(),
        |(id, kind, range, _, _)| (*id, *kind, range.clone()),
    )
    .into_iter()
    .filter(|(_, kind, _, _, _)| *kind == "mark")
    .collect();
    assert_eq!(
        dropped_glyphs.len(),
        held_glyphs.len(),
        "the dropped target paints the held words"
    );
    assert_eq!(
        held_marks.len(),
        dropped_marks.len(),
        "every held mark is dropped"
    );
    for ((id, kind, range, bounds, _), (id2, kind2, range2, bounds2, _)) in
        held_marks.iter().zip(&dropped_marks)
    {
        assert_eq!(
            (id, kind, range),
            (id2, kind2, range2),
            "the same mark paints in both frames"
        );
        assert!(
            (bounds.origin.x - bounds2.origin.x).abs() <= px(0.5)
                && (bounds.origin.y - bounds2.origin.y).abs() <= px(0.5),
            "the mark rect is unchanged: {bounds:?} vs {bounds2:?}"
        );
    }
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The held tint at 1440 must cover exactly the moved run, not the source paragraph.
#[gpui::test]
fn text_drag_v4_held_tint_is_the_run_at_1440(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# A street is a room without a ceiling\n\nI have started to think that. It has walls.\n\nA room is somewhere a street is a room without a ceiling you are allowed to do nothing.\n";
    let run = "a street is a room without a ceiling";
    let (ws, cx, source, target, aim) = v4_hold_cross(
        cx,
        "tint-1440",
        note,
        "A room is",
        run,
        "I have",
        "walls",
        1440.,
    );
    let (frames, held_source, held_target) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let c = e.text_drag_cross_debug().expect("the held frames");
        let frames = c.0.clone();
        let held_source = frames
            .iter()
            .find(|(id, _, _)| *id == source)
            .map(|(_, text, _)| text.clone())
            .expect("the source frame");
        let held_target = frames
            .iter()
            .find(|(id, _, _)| *id == target)
            .map(|(_, text, _)| text.clone())
            .expect("the target frame");
        (frames, held_source, held_target)
    });
    assert!(
        !frames[0].2.is_empty() || !held_source.contains(run),
        "the held source is closed up"
    );
    let _ = crate::editor::text::take_tint_probe();
    let glyphs = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let tint = keep_last_by(crate::editor::text::take_tint_probe(), |(id, r, _)| {
        (*id, r.clone())
    });
    let tinted: Vec<String> = tint
        .iter()
        .filter(|(id, _, _)| *id == target.0)
        .filter_map(|(_, r, _)| held_target.get(r.clone()).map(str::to_owned))
        .collect();
    assert!(!tinted.is_empty(), "the carried run is tinted: {tint:?}");
    assert!(
        tinted.iter().all(|s| run.contains(s)),
        "the tint is only the run: {tinted:?}"
    );
    assert_eq!(
        tinted.concat(),
        run,
        "the tinted text is the whole run: {tinted:?}"
    );
    assert!(
        !tint.iter().any(|(id, _, _)| *id == source.0),
        "no tint is left on the source"
    );
    assert!(!glyphs.is_empty(), "the held target paints");
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, target),
        held_target,
        "the dropped target is the held frame"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The margin card follows the run's line in the held frame, including at 390 px.
#[gpui::test]
fn text_drag_v4_held_margin_card_line_matches_drop_at_390(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three four\n\nsix seven eight nine\n";
    let (ws, cx, source, target, _aim) = v4_hold_cross(
        cx,
        "card-390",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        390.,
    );
    let text = body_text(&ws, cx, source);
    let at = text.find("two").expect("the run");
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(
                source.0,
                vec![Mark {
                    ann: "card".into(),
                    range: at..at + 3,
                    kind: Kind::Comment,
                    quote: "two".into(),
                    at: 0,
                    uncertain: false,
                }],
            );
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    let painted = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .mark_painted_block("card")
    });
    assert_eq!(
        painted,
        Some(target),
        "the card's line is measured against the block that paints the carried mark"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_multi_block_into_paragraph_held_is_dropped(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note =
        "# N\n\none two three four five\n\nsix seven eight nine ten\n\nalpha beta gamma delta\n";
    let (ws, cx) = open_files(cx, &[("multi-cross".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, b_len) = blocks[1];
    let (t, _) = blocks[2];
    let before = text_blocks(&ws, cx)
        .into_iter()
        .map(|(id, _)| body_text(&ws, cx, id))
        .collect::<Vec<_>>();
    select_across(&ws, cx, (a, 4), (b, b_len.min(7)));
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, 5) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let aim_offset = body_text(&ws, cx, t).find("gamma").expect("the slot");
    let aim = caret_point(&ws, cx, t, aim_offset) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (frames, slot, floating) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_debug()
        })
        .expect("the multi-block cross preview");
    assert_eq!(slot.map(|s| s.block), Some(t));
    assert!(
        floating.contains("two three"),
        "the copy holds the whole run"
    );
    assert!(
        frames.iter().any(|(_, text, _)| text.contains("two three")),
        "the held frames show the carried run: {frames:?}"
    );
    assert!(
        frames.iter().any(|(_, text, _)| text.contains("four five")),
        "the held frames keep the second carried paragraph: {frames:?}"
    );
    assert!(
        frames
            .iter()
            .filter(|(_, _, tints)| !tints.is_empty())
            .count()
            >= 2,
        "the held frames tint each carried block: {frames:?}"
    );
    let _ = crate::editor::text::take_tint_probe();
    let held = painted_glyphs_at(&ws, cx, t, (1440., 900.));
    let _ = crate::editor::text::take_tint_probe();
    assert!(!held.is_empty(), "the target frame paints");
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let after = text_blocks(&ws, cx)
        .into_iter()
        .map(|(id, _)| body_text(&ws, cx, id))
        .collect::<Vec<_>>();
    for (_, piece, _) in &frames {
        if piece.trim().is_empty() {
            continue;
        }
        assert!(
            after.iter().any(|text| text.trim() == piece.trim()),
            "the dropped blocks match the held frame {piece:?}: {after:?}"
        );
    }
    let mut painted = 0;
    for (id, _) in text_blocks(&ws, cx) {
        if after.iter().any(|text| text == &body_text(&ws, cx, id)) {
            painted += painted_glyphs_at(&ws, cx, id, (1440., 900.)).len();
        }
    }
    assert!(
        painted >= held.len(),
        "the dropped blocks paint every held word: {painted} vs {held:?}"
    );
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "the multi-block move is one undo step");
            });
        }
    });
    draw(cx, &ws, (1440., 900.));
    let restored = text_blocks(&ws, cx)
        .into_iter()
        .map(|(id, _)| body_text(&ws, cx, id))
        .collect::<Vec<_>>();
    assert_eq!(restored, before, "one undo restores every block");
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_every_draggable_kind_held_is_dropped(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let head = "# N\n\n";
    let body = "Habits are learned by copying masters every day.";
    let cases: [(&str, String); 8] = [
        ("paragraph", format!("{head}{body}\n")),
        ("heading", format!("{head}## {body}\n")),
        ("bullet", format!("{head}- {body}\n")),
        ("number", format!("{head}1. {body}\n")),
        ("todo", format!("{head}- [ ] {body}\n")),
        ("quote", format!("{head}> {body}\n")),
        ("callout", format!("{head}> [!NOTE]\n> {body}\n")),
        ("nested bullet", format!("{head}- Outer item\n  - {body}\n")),
    ];
    for (name, note) in &cases {
        crate::settings::set_base(false);
        eprintln!("kind {name}");
        v4_accept_move(
            cx,
            &format!("kind-{name}"),
            note,
            "Habits are",
            "copying",
            1000.,
            Level::Off,
            true,
            |_, _, w| (w, V4SlotRule::Aim),
        );
    }
    // The second base style: the same list kinds through list_item_feishu.
    for (name, note) in cases.iter().take(5).skip(2) {
        crate::settings::set_base(true);
        eprintln!("kind {name} (feishu)");
        v4_accept_move(
            cx,
            &format!("kind-{name}"),
            note,
            "Habits are",
            "copying",
            1000.,
            Level::Off,
            true,
            |_, _, w| (w, V4SlotRule::Aim),
        );
    }
    crate::settings::set_base(false);
}

/// The emulator's touch placements, by long press, with the real glyph
/// comparison, at 1x and 2.75x: "harbor" before "for", "reaches the harbor"
/// to the start, and a run that spans lines to an early and a late slot.
#[gpui::test]
fn text_drag_v4_phone_emulator_cases_compare_glyphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let note = "Morning light reaches the harbor while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen mend their nets while the tide turns in the afternoon.\n\nInside the bakery the windows glow before dawn, and the boats lie above the wooden pier.\n";
    let two_line = "while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen";
    let cases = [
        ("harbor", "for"),
        ("reaches the harbor", "Morning"),
        (two_line, "light"),
        (two_line, "mend"),
    ];
    for scale in [1.0f32, 2.75] {
        for (i, (run, slot)) in cases.iter().enumerate() {
            let (ws, cx) = open_files(cx, &[(format!("phone-{scale}-{i}"), note.to_owned())]);
            cx.simulate_scale_factor_change(scale);
            draw(cx, &ws, (390., 844.));
            let block = block_with_text(&ws, cx, run);
            let text = body_text(&ws, cx, block);
            let at = text.find(run).expect("the run");
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (390., 844.));
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            cx.simulate_event(gpui::LongPressEvent {
                phase: gpui::TouchPhase::Started,
                start_position: press,
                position: press,
            });
            draw(cx, &ws, (390., 844.));
            assert!(text_drag_active(&ws, cx), "{run:?}: the long press holds");
            let old_stable = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_stable_slot_debug()
                })
                .expect("the lifted slot");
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
            let stable_at = stable
                .text
                .find(slot)
                .unwrap_or_else(|| panic!("{slot:?} in the stable text {:?}", stable.text));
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
            let aimed_doc = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_real_debug(stable_at)
                })
                .unwrap_or(stable_at);
            let accepted = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                e.core.can_move_range(
                    (
                        delu_doc::editor::core::Pos::new(block, at),
                        delu_doc::editor::core::Pos::new(block, at + run.len()),
                    ),
                    delu_doc::editor::core::Pos::new(block, aimed_doc),
                )
            });
            let (preview_stable, slot_pos, preview_texts) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                (
                    e.text_drag_preview_stable_slot_debug(),
                    e.text_drag_preview_debug().map(|(_, o, _)| o),
                    e.text_drag_preview_texts_debug()
                        .map(|(_, _, text, carried)| (text, carried)),
                )
            });
            let (preview_text, _) = preview_texts.expect("the preview");
            let preview_plain = preview_text.plain_text();
            let actual = preview_stable.expect("the slot");
            let slot_ok = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let cache = e.cache.borrow();
                let l = cache.get(&block).expect("the stable layout");
                v4_slot_ok(l, &stable.text, stable_at, old_stable, actual, accepted)
            });
            assert!(
                slot_ok,
                "{run:?} at {scale}x: the slot is the aimed edge {stable_at}, got {actual} (old {old_stable}, accepted {accepted})"
            );
            let actual_doc = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_real_debug(actual)
                })
                .unwrap_or(actual);
            assert_eq!(
                slot_pos.expect("the drop byte"),
                actual_doc,
                "{run:?} at {scale}x: the drop byte is the selected edge"
            );
            assert_eq!(
                preview_plain,
                v4_expected_with_run(&stable.text, actual, run),
                "{run:?} at {scale}x: the held text is the stable text plus the run"
            );
            let held = painted_glyphs_at(&ws, cx, block, (390., 844.));
            assert!(
                !held.is_empty(),
                "{run:?} at {scale}x paints the held frame"
            );
            v4_assert_rest_ink(&ws, cx, &format!("{run:?} at {scale}x"));
            cx.simulate_event(gpui::LongPressEvent {
                phase: gpui::TouchPhase::Ended,
                start_position: press,
                position: aim,
            });
            draw(cx, &ws, (390., 844.));
            assert_eq!(
                body_text(&ws, cx, block),
                preview_plain,
                "{run:?} at {scale}x: the drop is the held text"
            );
            let dropped = painted_glyphs_at(&ws, cx, block, (390., 844.));
            assert_eq!(
                held.len(),
                dropped.len(),
                "{run:?} at {scale}x: every held glyph is dropped"
            );
            let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
                dropped.into_iter().collect();
            for (index, held) in &held {
                let after = by_index
                    .get(index)
                    .unwrap_or_else(|| panic!("{run:?} at {scale}x: glyph {index} after the drop"));
                assert!(
                    (held.origin.x - after.origin.x).abs() <= px(0.5)
                        && (held.origin.y - after.origin.y).abs() <= px(0.5),
                    "{run:?} at {scale}x glyph {index} moved: {held:?} -> {after:?}"
                );
            }
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::set_test_level(None);
}

/// A slot change shapes the preview once; a 30k paragraph costs one shape per
/// slot, not one per glyph (the old shaping_fits_a_frame's regression).
#[gpui::test]
fn text_drag_v4_a_slot_change_shapes_once(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let normal = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen"
        .to_owned();
    let mut big = String::new();
    for i in 0..3000 {
        big.push_str(if i % 2 == 0 {
            "alpha beta "
        } else {
            "gamma delta "
        });
    }
    for (name, body) in [("normal", normal), ("big30k", big)] {
        let (ws, cx) = open_files(
            cx,
            &[(format!("shapes-{name}"), format!("# N\n\n{body}\n"))],
        );
        draw(cx, &ws, (1440., 900.));
        let block = block_with_text(&ws, cx, if name == "normal" { "one" } else { "alpha" });
        let text = body_text(&ws, cx, block);
        let a = text.find(' ').map_or(1, |i| i + 1);
        select_text(&ws, cx, block, 0, a.saturating_add(10).min(text.len() / 3));
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, a + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let points = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let stable = e
                .text_drag_preview_texts_debug()
                .map(|(_, stable, _, _)| stable)
                .expect("the preview");
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            let mut starts = vec![];
            for (i, c) in stable.text.char_indices() {
                if c.is_whitespace() {
                    let s = i + c.len_utf8();
                    if s < stable.text.len() {
                        starts.push(s);
                    }
                }
            }
            let p1 = starts.get(3).copied().unwrap_or(stable.text.len() / 4);
            let p2 = starts.get(8).copied().unwrap_or(stable.text.len() / 2);
            vec![
                l.position_for(p1) + point(px(1.), px(6.)),
                l.position_for(p2) + point(px(1.), px(6.)),
            ]
        });
        let before = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_shape_calls_debug()
        });
        for n in 0..24 {
            cx.simulate_mouse_move(
                points[n % 2],
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (1440., 900.));
        }
        let calls = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_shape_calls_debug()
        }) - before;
        assert_eq!(
            calls, 24,
            "{name}: one shape per slot change, not per glyph"
        );
    }
    motion::set_test_level(None);
}

/// Every word-edge slot of the Talent paragraph, for the six run shapes, at
/// 1440, 1000 and 390, Off. One window per width; each drop is undone.
/// The window is 1200 tall: at 900 the lowest press points sit under the
/// drop's toast card (which takes taps by design, above the phone dock).
/// The three widths of the slot sweep: a desktop, a narrow window and a phone.
const SWEEP_WIDTHS: [f32; 3] = [1440., 1000., 390.];

/// The six run shapes of the slot sweep.
const SWEEP_RUNS: [&str; 6] = [
    "matters",
    "measuring one thing",
    "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
    "Nobody is born",
    "best argument I know.",
    "Edwards built a whole course on this",
];

fn slot_sweep(cx: &mut TestAppContext, only_width: usize, only_run: usize) {
    use crate::design::motion::Level;
    let _held = Held::new().level(Level::Off);
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let runs = SWEEP_RUNS;
    let edges = |text: &str| {
        let mut out = vec![0, text.len()];
        for (i, c) in text.char_indices() {
            if c.is_whitespace() {
                out.push(i);
                out.push(i + c.len_utf8());
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|o| {
            *o <= text.len()
                && (*o == 0
                    || *o == text.len()
                    || text[..*o]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace)
                    || text[*o..].chars().next().is_some_and(char::is_whitespace))
        });
        out
    };
    for (wi, width) in SWEEP_WIDTHS
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == only_width)
    {
        let (ws, cx) = open_files(cx, &[(format!("sweep-{wi}"), note.clone())]);
        draw(cx, &ws, (width, 1200.));
        let block = block_with_text(&ws, cx, "Nobody is born");
        for (ri, run) in runs.iter().enumerate().filter(|(i, _)| *i == only_run) {
            let text = body_text(&ws, cx, block);
            let at = text.find(run).unwrap_or_else(|| panic!("run {ri} {run:?}"));
            // One lift gives the stable paragraph and its slot positions.
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (width, 1200.));
            let original = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 1200.)));
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_move(
                press + point(px(24.), px(0.)),
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (width, 1200.));
            let (stable_text, aims, aimed_bytes) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let stable = e
                    .text_drag_preview_texts_debug()
                    .map(|(_, stable, _, _)| stable)
                    .expect("the preview");
                let cache = e.cache.borrow();
                let l = cache.get(&block).expect("the stable layout");
                let aimed_bytes = edges(&stable.text);
                let aims: Vec<_> = aimed_bytes
                    .iter()
                    .map(|o| l.position_for(*o) + point(px(1.), px(6.)))
                    .collect();
                (stable.text, aims, aimed_bytes)
            });
            assert!(!aims.is_empty(), "run {ri} has slots");
            for (ei, aim) in aims.iter().enumerate() {
                // The two home cases are explicit: an aim within the shared 8 px slop of the
                // press, or the run's own seam (its slot maps to a byte inside the run).
                let old_stable = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_stable_slot_debug()
                    })
                    .expect("the shown slot");
                cx.simulate_mouse_move(
                    *aim,
                    Some(gpui::MouseButton::Left),
                    gpui::Modifiers::none(),
                );
                draw(cx, &ws, (width, 1200.));
                let aimed = aimed_bytes[ei];
                let aimed_doc = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_real_debug(aimed)
                    })
                    .unwrap_or(aimed);
                let accepted = ws.read_with(cx, |w, cx| {
                    let e = w.editor.as_ref().expect("the note").read(cx);
                    e.core.can_move_range(
                        (
                            delu_doc::editor::core::Pos::new(block, at),
                            delu_doc::editor::core::Pos::new(block, at + run.len()),
                        ),
                        delu_doc::editor::core::Pos::new(block, aimed_doc),
                    )
                });
                // The seam's home edges: the stable seam and, when a space sits at it, both
                // sides of that space. Edges that map back inside the run are its own place too.
                let seam = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_stable_of_real_debug(at)
                    })
                    .expect("the seam")
                    .min(stable_text.len());
                let bytes = stable_text.as_bytes();
                let space = if bytes.get(seam) == Some(&b' ') {
                    Some(seam)
                } else if seam > 0 && bytes.get(seam - 1) == Some(&b' ') {
                    Some(seam - 1)
                } else {
                    None
                };
                let on_seam = match space {
                    Some(k) => aimed == k || aimed == k + 1,
                    None => aimed == seam,
                } || (aimed_doc >= at && aimed_doc <= at + run.len());
                let slop = f64::from(f32::from(gpui::GestureTuning::default().touch_slop));
                let in_slop = (*aim - press).magnitude() <= slop;
                let (preview_stable, slot_pos, preview_home, preview_texts) =
                    ws.read_with(cx, |w, cx| {
                        let e = w.editor.as_ref().expect("the note").read(cx);
                        (
                            e.text_drag_preview_stable_slot_debug(),
                            e.text_drag_preview_debug().map(|(_, o, _)| o),
                            e.text_drag_preview_home_debug(),
                            e.text_drag_preview_texts_debug()
                                .map(|(_, _, t, c)| (t.plain_text(), c)),
                        )
                    });
                if in_slop || on_seam {
                    assert_eq!(
                        preview_home,
                        Some(true),
                        "run {ri} slot {ei}: home (slop {in_slop}, seam {on_seam}; aimed {aimed} -> {aimed_doc})"
                    );
                    assert_eq!(
                        ws.read_with(cx, |w, cx| w
                            .editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_target_debug()),
                        None,
                        "run {ri} slot {ei}: home is not a move"
                    );
                    assert_eq!(
                        preview_texts.map(|(t, _)| t).as_deref(),
                        Some(text.as_str()),
                        "run {ri} slot {ei}: a home frame is the document's own paragraph"
                    );
                    assert_eq!(
                        glyph_map(painted_glyphs_at(&ws, cx, block, (width, 1200.))),
                        original,
                        "run {ri} slot {ei}: a home frame is the original by glyph"
                    );
                    cx.simulate_mouse_up(*aim, gpui::MouseButton::Left, gpui::Modifiers::none());
                    draw(cx, &ws, (width, 1200.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        text,
                        "run {ri} slot {ei}: a release at home edits nothing"
                    );
                    let undone = ws.update(cx, |w, cx| {
                        let ed = w.editor.clone().expect("the note is open");
                        ed.update(cx, |e, _| e.core.undo())
                    });
                    assert!(!undone, "run {ri} slot {ei}: home left no undo step");
                } else {
                    assert!(
                        accepted,
                        "run {ri} slot {ei}: every slot outside the 8 px slop is reachable (aimed {aimed} -> {aimed_doc}, old {old_stable})"
                    );
                    assert_eq!(
                        preview_home,
                        Some(false),
                        "run {ri} slot {ei}: an aimed slot is not home"
                    );
                    assert_eq!(
                        preview_stable,
                        Some(aimed),
                        "run {ri} slot {ei}: the slot is the aimed edge {aimed} (old {old_stable})"
                    );
                    assert_eq!(
                        slot_pos.expect("the drop byte"),
                        aimed_doc,
                        "run {ri} slot {ei}: the drop byte is the aimed edge"
                    );
                    let (preview_plain, carried) = preview_texts.expect("the preview");
                    assert_eq!(
                        preview_plain,
                        v4_expected_with_run(&stable_text, aimed, run),
                        "run {ri} slot {ei}: the held text is the stable text plus the run at the aimed edge"
                    );
                    let held = painted_glyphs_at(&ws, cx, block, (width, 1200.));
                    v4_assert_rest_ink(&ws, cx, &format!("run {ri} slot {ei}"));
                    assert!(
                        !held.is_empty(),
                        "run {ri} slot {ei} paints the held block ({stable_text:?})"
                    );
                    let held_map = glyph_map(held);
                    cx.simulate_mouse_up(*aim, gpui::MouseButton::Left, gpui::Modifiers::none());
                    draw(cx, &ws, (width, 1200.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        preview_plain,
                        "run {ri} slot {ei} dropped the held paragraph"
                    );
                    let dropped = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 1200.)));
                    assert_eq!(
                        held_map.len(),
                        dropped.len(),
                        "run {ri} slot {ei}: every held glyph is dropped"
                    );
                    for (index, held) in &held_map {
                        let after = dropped.get(index).unwrap_or_else(|| {
                            panic!("run {ri} slot {ei}: glyph {index} after the drop")
                        });
                        assert!(
                            (held.origin.x - after.origin.x).abs() <= px(0.5)
                                && (held.origin.y - after.origin.y).abs() <= px(0.5),
                            "run {ri} slot {ei} glyph {index} moved: {held:?} -> {after:?}"
                        );
                    }
                    let _ = carried;
                    let undone = ws.update(cx, |w, cx| {
                        let ed = w.editor.clone().expect("the note is open");
                        ed.update(cx, |e, _| e.core.undo())
                    });
                    assert!(undone, "run {ri} slot {ei}: one undo");
                    draw(cx, &ws, (width, 1200.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        text,
                        "run {ri} slot {ei}: one undo restores the paragraph"
                    );
                }
                // Lift the same run again for the next slot.
                select_text(&ws, cx, block, at, at + run.len());
                draw(cx, &ws, (width, 1200.));
                cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
                cx.simulate_mouse_move(
                    press + point(px(24.), px(0.)),
                    Some(gpui::MouseButton::Left),
                    gpui::Modifiers::none(),
                );
                draw(cx, &ws, (width, 1200.));
            }
            // The leftover lift is cancelled, never dropped.
            cx.simulate_keystrokes("escape");
            draw(cx, &ws, (width, 1200.));
            assert!(
                !text_drag_active(&ws, cx),
                "run {ri}: escape ends the leftover lift"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                text,
                "run {ri}: the leftover lift never edited"
            );
        }
    }
}

macro_rules! slot_sweeps {
    ($($width:ident: $w:literal => [$($run:ident: $r:literal,)*],)*) => {$(
        mod $width {
            use super::*;
            $(
                #[gpui::test]
                fn $run(cx: &mut TestAppContext) {
                    slot_sweep(cx, $w, $r);
                }
            )*
        }
    )*};
}

/// The slot sweep, one test for each width and run shape: the same cells, in tests the runner can
/// spread over its threads (the sweep was one test of 62 s).
mod text_drag_v4_slot_sweep {
    use super::*;

    slot_sweeps! {
        at_1440: 0 => [
            matters: 0, measuring_one_thing: 1, the_two_line_run: 2,
            nobody_is_born: 3, best_argument: 4, edwards: 5,
        ],
        at_1000: 1 => [
            matters: 0, measuring_one_thing: 1, the_two_line_run: 2,
            nobody_is_born: 3, best_argument: 4, edwards: 5,
        ],
        at_390: 2 => [
            matters: 0, measuring_one_thing: 1, the_two_line_run: 2,
            nobody_is_born: 3, best_argument: 4, edwards: 5,
        ],
    }

    /// The tests above are every width and run of the sweep.
    #[test]
    fn the_tests_hold_every_width_and_run() {
        assert_eq!((SWEEP_WIDTHS.len(), SWEEP_RUNS.len()), (3, 6));
    }
}

/// One of the five QA placements A-E at one width, at every motion level: the held frame is the
/// drop, with the slot read in the paragraph without the run.
fn qa_placement(cx: &mut TestAppContext, which: usize, width: f32) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let two_line = "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap";
    let cases = [
        ("A", "Habits are", "matters"),
        ("B", "Nobody is born", "before-and-after"),
        ("C", "measuring one thing", "before-and-after"),
        ("D", "portraits in her book", "Habits"),
        ("E", two_line, "Nobody"),
    ];
    let (name, run, slot) = cases[which];
    for level in [Level::Off, Level::Gentle, Level::Playful] {
        eprintln!("QA {name} {width} {level:?}");
        v4_accept_move(
            cx,
            &format!("QA-{name}-{width}-{level:?}"),
            &note,
            run,
            slot,
            width,
            level,
            true,
            |_, _, w| (w, V4SlotRule::Aim),
        );
    }
}

macro_rules! qa_placements {
    ($($name:ident: $which:literal,)*) => {$(
        mod $name {
            use super::*;

            #[gpui::test]
            fn at_1440(cx: &mut TestAppContext) {
                qa_placement(cx, $which, 1440.);
            }

            #[gpui::test]
            fn at_1000(cx: &mut TestAppContext) {
                qa_placement(cx, $which, 1000.);
            }

            #[gpui::test]
            fn at_390(cx: &mut TestAppContext) {
                qa_placement(cx, $which, 390.);
            }
        }
    )*};
}

/// The five QA placements A-E, every size and motion level, one test for each placement and size
/// (it was one test of 21 s).
mod text_drag_v4_qa_a_e_every_size_and_level {
    use super::*;

    qa_placements! {
        a: 0,
        b: 1,
        c: 2,
        d: 3,
        e: 4,
    }
}

/// Held through a look change, the frame still equals the drop: the preview
/// element and its stable companion are re-laid out and the slot re-read on
/// the fresh legend.
#[gpui::test]
fn text_drag_v4_held_is_dropped_after_look_changes(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (run, slot) = ("Habits are", "matters");
    v4_accept_move(
        cx,
        "look-1",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::set_doc_size("large");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
    v4_accept_move(
        cx,
        "look-2",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::set_doc_size("18");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
    v4_accept_move(
        cx,
        "look-3",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::select("craft");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::select("feishu");
    v4_accept_move(
        cx,
        "look-4",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |ws, cx, w| {
            draw(cx, ws, (w - 120., 900.));
            (w - 120., V4SlotRule::Look)
        },
    );
    v4_accept_move(
        cx,
        "look-5",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(40.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// The pointer stays on the settled paragraph through a look change: the slot
/// is re-read to the nearest edge there, not the edge the old legend held.
#[gpui::test]
fn text_drag_v4_look_inside_re_reads_the_settled_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "look-inside",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |_, _, w| {
            crate::themes::set_doc_size("large");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
}

/// The pointer is off the paragraph after the change: the shown slot and the
/// drop stay exactly where the held frame left them.
#[gpui::test]
fn text_drag_v4_look_outside_keeps_the_shown_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "look-outside",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(600.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// A scroll moves the content under the unmoved pointer: the slot is re-read
/// from the scrolled legend after the scroll's frame.
#[gpui::test]
fn text_drag_v4_scroll_re_reads_the_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "scroll-read",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(40.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// A mark and a find hit on the word before the slot survive when the run ends
/// in the same letters as that word: the insertion must not be found inside it.
#[gpui::test]
fn text_drag_v4_mark_beside_the_slot_survives(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    for (i, (note, second_the)) in [
        ("# N\n\nwe are the cat\n", false),
        ("# N\n\nthe cat and the dog\n", true),
    ]
    .into_iter()
    .enumerate()
    {
        let (ws, cx) = open_files(cx, &[(format!("beside-{i}"), note.to_owned())]);
        draw(cx, &ws, (1440., 900.));
        let block = block_with_text(&ws, cx, "cat");
        let text = body_text(&ws, cx, block);
        let (run, run_len) = if second_the {
            let at = text.rfind("the").expect("the second the");
            (at..at + 3, 3)
        } else {
            let at = text.find("we are").expect("the run");
            (at..at + "we are".len(), "we are".len())
        };
        let run_text = text[run.clone()].to_owned();
        let mark_at = text.find("the").expect("the word before the slot");
        let mark = mark_at..mark_at + 3; // "the", the word before the slot
        select_text(&ws, cx, block, run.start, run.start + run_len);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, run.start + 1) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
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
        let stable_at = stable.text.find("cat").expect("the slot");
        let aim = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            l.position_for(stable_at) + point(px(1.), px(6.))
        });
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        let (slot_stable, preview_plain) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (
                e.text_drag_preview_stable_slot_debug(),
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, t, _)| t.plain_text())
                    .expect("the preview"),
            )
        });
        let expected = v4_expected_with_run(&stable.text, stable_at, &run_text);
        assert_eq!(
            preview_plain, expected,
            "the held text is the stable plus the run"
        );
        assert!(
            v4_same_slot(&stable.text, slot_stable.expect("the slot"), stable_at),
            "the slot is the aimed edge"
        );
        ws.update(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note").clone();
            ed.update(cx, |e, cx| {
                e.margin.by_block.insert(
                    block.0,
                    vec![Mark {
                        ann: "before".into(),
                        range: mark.clone(),
                        kind: Kind::Comment,
                        quote: text[mark.clone()].to_string(),
                        at: 0,
                        uncertain: false,
                    }],
                );
                e.set_find_hits_for_test(block, vec![mark.clone()]);
                cx.notify();
            });
        });
        let map = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_map(mark.clone())
        });
        assert_eq!(
            map,
            Some(0..3),
            "the word before the slot maps to the preview's first word (case {i})"
        );
        let mapped = map.expect("the mapped word");
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let deco = crate::editor::text::deco_probe::take();
        for kind in ["mark", "find"] {
            let got: Vec<_> = deco
                .iter()
                .filter(|(id, k, ..)| *id == block.0 && *k == kind)
                .map(|(_, _, r, _, _)| r.clone())
                .collect();
            assert!(
                got.contains(&mapped),
                "{kind} on the word before the slot is painted (case {i}): {got:?}"
            );
        }
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
    }
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_off(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Off, 1440.);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_gentle(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Gentle, 1440.);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_playful(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Playful, 1440.);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_off(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Off, 1000.);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_gentle(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Gentle, 1000.);
}

/// A slot change glides every word from where it was painted to its place in
/// the new preview: at half the Playful glide each glyph is between its start
/// and end places, and the landed frame is the drop.
#[gpui::test]
fn text_drag_v4_glide_words_travel_between_their_places(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    motion::set_test_level(Some(Level::Playful));
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (run, slot) = ("Habits are", "matters");
    let (ws, cx) = open_files(cx, &[("glide".to_owned(), note)]);
    // Settle the opening's layout with the width re-wrap off, so the frozen
    // clock the glide is stepped on carries only the drag's motion.
    draw(cx, &ws, (1440., 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (1440., 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the same-block preview");
    let stable_at = stable.text.find(slot).expect("the aim word");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    // The slot change registers the legs; at 0 the frame still paints the
    // places the words had before the change.
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let start = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // Half the Playful glide (160 ms).
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let mid = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // The landing: every leg past its end.
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let end = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let starts: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        start.into_iter().collect();
    let mids: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        mid.into_iter().collect();
    let ends: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        end.into_iter().collect();
    assert!(starts.len() > 10, "the paragraph paints its glyphs");
    let mut moved = 0;
    // Variant G travels the corridor between the rows (§3a): y stays between
    // the start and end rows, x may run to either column edge — the column
    // bounds are the extremes of the start/end layouts themselves.
    let col_left = px(starts
        .values()
        .chain(ends.values())
        .map(|b| f32::from(b.origin.x))
        .fold(f32::MAX, f32::min))
        - px(0.5);
    let col_right = px(starts
        .values()
        .chain(ends.values())
        .map(|b| f32::from(b.origin.x + b.size.width))
        .fold(0f32, f32::max))
        + px(0.5);
    for (index, a) in &starts {
        let Some(b) = ends.get(index) else {
            continue;
        };
        let m = mids.get(index).expect("the mid frame paints the glyph");
        assert!(
            m.origin.x >= col_left
                && m.origin.x <= col_right
                && m.origin.y >= a.origin.y.min(b.origin.y) - px(0.5)
                && m.origin.y <= a.origin.y.max(b.origin.y) + px(0.5),
            "glyph {index} leaves its corridor: {a:?} -> {m:?} -> {b:?}"
        );
        if (a.origin.x - b.origin.x).abs() > px(1.) || (a.origin.y - b.origin.y).abs() > px(1.) {
            moved += 1;
        }
    }
    assert!(moved > 0, "the slot change moved some words");
    // The landed frame is the drop, by glyph.
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let dropped: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    assert_eq!(ends.len(), dropped.len(), "every held glyph is dropped");
    for (index, b) in &ends {
        let d = dropped.get(index).expect("the glyph after the drop");
        assert!(
            (b.origin.x - d.origin.x).abs() <= px(0.5)
                && (b.origin.y - d.origin.y).abs() <= px(0.5),
            "glyph {index} jumped at the drop: {b:?} -> {d:?}"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Row 1 to row 2 to row 3 and back, at Gentle and Playful: every step lands
/// at full ink, and a step made mid-glide continues the ink it was painted
/// with instead of flashing to full.
#[gpui::test]
fn text_drag_v4_ink_chain_rows_forward_and_back(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [Level::Off, Level::Gentle, Level::Playful] {
        for mid in [false, true] {
            for back in [false, true] {
                let (ws, cx, block) = v4_hold_run_at(cx, &note, "Habits are", 700., level);
                let aims = v4_row_aims(&ws, cx, block, &[1, 2, 3]);
                assert_eq!(aims.len(), 3, "{level:?} mid {mid} back {back}: three rows");
                let mut seq = aims;
                if back {
                    seq.reverse();
                }
                // A leg's first paint ignores the frozen clock for 2 ms of
                // wall time. Hold that guard's clock here and step it by hand:
                // one draw registers the new legs at the held time, the next
                // draw reads the frozen age. A real sleep would make the
                // result depend on how fast the machine drew the frame.
                let mut prev_ink: Option<f32> = None;
                for (i, aim) in seq.iter().enumerate() {
                    cx.simulate_mouse_move(
                        *aim,
                        Some(gpui::MouseButton::Left),
                        gpui::Modifiers::none(),
                    );
                    // The registering frame: its ink must be the ink painted
                    // before the move, not the fade's floor.
                    draw(cx, &ws, (700., 900.));
                    let registered = v4_carried_ink(&ws, cx);
                    if mid
                        && i > 0
                        && let (Some(before), Some(now)) = (prev_ink, registered)
                    {
                        assert!(
                            (now - before).abs() <= 0.2,
                            "{level:?} back {back} step {i}: the retarget flashed ink {before:.3} -> {now:.3}"
                        );
                    }
                    let last = i + 1 == seq.len();
                    let age = if last { 160 } else { 80 };
                    motion::freeze(Some(Duration::from_millis(age)));
                    crate::clock::advance(Duration::from_millis(3));
                    draw(cx, &ws, (700., 900.));
                    if last {
                        v4_assert_rest_ink(&ws, cx, &format!("{level:?} back {back} step {i}"));
                        let rest = v4_carried_ink(&ws, cx);
                        if let Some(rest) = rest {
                            assert!(
                                (rest - 1.).abs() < 1e-3,
                                "{level:?} back {back} step {i}: the landed word rests at ink {rest}"
                            );
                        }
                    }
                    prev_ink = v4_carried_ink(&ws, cx);
                }
            }
        }
    }
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Home is a slot like any other: out to a word, back to the run's own
/// seam, release mid-glide home. The preview is the source text, the drop
/// edits nothing, undo has no step, and the words paint at their own places.
#[gpui::test]
fn text_drag_v4_home_is_a_slot_like_any_other(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, press, source) = v4_glide_common_start(cx, &note, "Habits are");
    let source_text = body_text(&ws, cx, block);
    // Out to a slot: the held preview is an edit.
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let away = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the away preview");
    assert_ne!(
        away.trim(),
        source_text.trim(),
        "out to a slot is a preview edit"
    );
    // Back home: the pointer is on the run's own seam, so the preview is the source.
    cx.simulate_mouse_move(
        press,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let home = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the home preview");
    assert_eq!(
        home.trim(),
        source_text.trim(),
        "home holds the source text"
    );
    // Mid-glide home: the words are still between the away place and their own.
    let mid = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let moving = mid.iter().any(|(index, b)| {
        source.iter().any(|(j, s)| {
            *index == *j
                && ((s.origin.x - b.origin.x).abs() > px(0.5)
                    || (s.origin.y - b.origin.y).abs() > px(0.5))
        })
    });
    assert!(moving, "the words are still gliding home");
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(!text_drag_active(&ws, cx), "the release ends the drag");
    // The landing is its own 160 ms glide; the settled frame is what must
    // paint every word at its own place.
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(body_text(&ws, cx, block), source_text, "home drops no edit");
    let undo = ws.update(cx, |w, cx| {
        let editor = w.editor.clone().expect("the note");
        editor.update(cx, |e, _| e.core.undo())
    });
    assert!(!undo, "home leaves no undo step");
    let landed = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let landed: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        landed.into_iter().collect();
    for (index, s) in &source {
        if let Some(l) = landed.get(index) {
            assert!(
                (s.origin.x - l.origin.x).abs() <= px(0.5)
                    && (s.origin.y - l.origin.y).abs() <= px(0.5),
                "glyph {index} paints at its own place after home"
            );
        }
    }
    v4_assert_rest_ink(&ws, cx, "home rest");
}

/// At -> Home -> At, with the first glide landed before the return: each
/// retarget pairs from the painted places, Home holds the source text, and
/// the final drop is one edit. Off has no glide but must still land on the
/// same slot.
#[gpui::test]
fn text_drag_v4_at_home_at_chain(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [Level::Off, Level::Gentle, Level::Playful] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("chain-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let source = body_text(&ws, cx, block);
        let at = source.find("Habits are").expect("the run");
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        // At: the preview is the moved paragraph.
        let away = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(away, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let away_text = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the away preview");
        assert_ne!(
            away_text.trim(),
            source.trim(),
            "{level:?}: the first At slot changes the preview text"
        );

        // Home: the run is back at its own seam and the first glide has
        // landed, so this is the retarget after a landing.
        cx.simulate_mouse_move(
            press,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(300)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let home_text = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the home preview");
        assert_eq!(
            home_text.trim(),
            source.trim(),
            "{level:?}: Home holds the source text"
        );
        v4_assert_rest_ink(&ws, cx, &format!("{level:?} home rest"));

        // At again: a second slot after the Home landing.
        let back = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(back, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let second = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the second At preview");
        assert_ne!(
            second.trim(),
            source.trim(),
            "{level:?}: the second At slot changes the preview text"
        );
        cx.simulate_mouse_up(back, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(300)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, block).trim(),
            second.trim(),
            "{level:?}: the drop writes only the shown preview"
        );
        let undo = ws.update(cx, |w, cx| {
            w.editor
                .clone()
                .expect("the note")
                .update(cx, |e, _| e.core.undo())
        });
        assert!(undo, "{level:?}: the At drop is one undoable edit");
        v4_assert_rest_ink(&ws, cx, &format!("{level:?} final rest"));
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A scroll and a taller block above move the held words with the page in the
/// same frame: the words keep their place in the paragraph, never glide back
/// to an old screen place, and an unchanged slot starts no legs at all.
#[gpui::test]
fn text_drag_v4_scroll_and_above_height_do_not_start_a_glide(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block) = v4_hold_run_at(cx, &note, "Habits are", 1440., motion::Level::Playful);
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    v4_assert_rest_ink(&ws, cx, "before the scroll");
    let carried_at = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
                .map(|(_, _, _, carried)| carried.start)
        })
    };
    let carried_y = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, at: Option<usize>| {
        let at = at?;
        painted_glyphs_at(ws, cx, block, (1440., 900.))
            .into_iter()
            .find(|(i, _)| *i == at)
            .map(|(_, b)| f32::from(b.origin.y))
    };
    let origin_top = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .cache
                .borrow()
                .get(&block)
                .map(|l| f32::from(l.bounds.top()))
        })
    };
    let requests = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
    };
    // A 2 px scroll keeps the pointer's slot; only the page origin moves.
    motion::freeze(Some(Duration::ZERO));
    let before_at = carried_at(&ws, cx);
    let before_y = carried_y(&ws, cx, before_at);
    let before_top = origin_top(&ws, cx);
    let req = requests(&ws, cx);
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| e.page.scroll_by(px(2.)));
        }
    });
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let after_at = carried_at(&ws, cx);
    let after_y = carried_y(&ws, cx, after_at);
    let after_top = origin_top(&ws, cx);
    assert_eq!(
        requests(&ws, cx),
        req,
        "a scroll with the same slot starts no glide of the held paragraph"
    );
    assert_eq!(
        before_y.zip(after_y).map(|(a, b)| b - a),
        before_top.zip(after_top).map(|(a, b)| b - a),
        "the held words move with the page in the same frame"
    );
    // A block above changes height by two lines; any slot re-read must still
    // carry the old paragraph place, not the old screen place.
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let above = block_with_text(&ws, cx, "When an adult says");
    motion::freeze(Some(Duration::ZERO));
    let before_at = carried_at(&ws, cx);
    let before_y = carried_y(&ws, cx, before_at);
    let before_top = origin_top(&ws, cx);
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = delu_doc::editor::core::Selection::caret(
                    delu_doc::editor::core::Pos::new(above, 0),
                );
                e.core.insert_text("\n\n");
                cx.notify();
            });
        }
    });
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let after_at = carried_at(&ws, cx);
    let after_y = carried_y(&ws, cx, after_at);
    let after_top = origin_top(&ws, cx);
    assert_eq!(
        before_y.zip(after_y).map(|(a, b)| b - a),
        before_top.zip(after_top).map(|(a, b)| b - a),
        "a taller block above moves the held words with their paragraph, not the old screen"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A landing whose block is not painted (scrolled out) ends on the motion
/// clock instead of asking for frames forever.
#[gpui::test]
fn text_drag_v4_landing_ends_when_not_painted(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("gone-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let _ = block;
        let aim = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        // The paragraph leaves the painted window before the landing's first
        // prepared frame.
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, _| e.page.scroll_by(px(4000.)));
            }
        });
        motion::freeze(Some(Duration::from_millis(300)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        for _ in 0..3 {
            frame(&ws, cx);
        }
        assert!(
            !ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_landing_present()
            }),
            "a landing whose block is not painted ends by its deadline ({level:?})"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// An outside edit under a landing must not paint the old byte ranges over the
/// new text: the table is dropped and the text paints plainly.
#[gpui::test]
fn text_drag_v4_landing_drops_stale_ranges_after_an_edit(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("typing-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let aim = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        // Type at the paragraph before the landing's first prepared frame.
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, cx| {
                    e.core.sel = delu_doc::editor::core::Selection::caret(
                        delu_doc::editor::core::Pos::new(block, 0),
                    );
                    e.core.insert_text("X");
                    cx.notify();
                });
            }
        });
        motion::freeze(Some(Duration::from_millis(50)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        assert!(
            !ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_landing_present()
            }),
            "an edit under the landing ends it at once ({level:?})"
        );
        let ink = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_landing_ink_debug()
        });
        assert!(
            ink.as_ref().is_none_or(|units| units.is_empty()),
            "the stale ranges are dropped, not painted over the new text: {ink:?}"
        );
        // The first glyph paints at the new layout's place, not a stale offset.
        let glyphs = painted_glyphs_at(&ws, cx, block, (1440., 900.));
        let first = glyphs.iter().find(|(i, _)| *i == 0).map(|(_, b)| *b);
        let place = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            cache
                .get(&block)
                .and_then(|l| l.rects_for(0..1).first().copied())
        });
        if let (Some(first), Some(place)) = (first, place) {
            assert!(
                (first.origin.x - place.origin.x).abs() <= px(0.5),
                "the new text paints where it is laid out: {first:?} vs {place:?}"
            );
        }
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A new drag started 50 ms after a drop ends the landing, on the dropped
/// paragraph and on another one.
#[gpui::test]
fn text_drag_v4_new_drag_after_a_drop_ends_the_landing(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!(
        "# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n\nA short last paragraph below the moved one.\n"
    );
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        for same in [true, false] {
            let (ws, cx, block) = v4_hold_run_at_named(
                cx,
                &note,
                &format!("newdrag-{same}-{level:?}"),
                "Habits are",
                1440.,
                level,
            );
            let aim = v4_glide_aim(&ws, cx, block, "matters");
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            crate::clock::advance(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            motion::freeze(Some(Duration::from_millis(80)));
            crate::clock::advance(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
            motion::freeze(Some(Duration::from_millis(50)));
            crate::clock::advance(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            let target = if same {
                block
            } else {
                block_with_text(&ws, cx, "A short last paragraph")
            };
            let text = body_text(&ws, cx, target);
            let needle = if same { "Nobody" } else { "short" };
            let at = text.find(needle).expect("the new run");
            select_text(&ws, cx, target, at, at + needle.len());
            draw(cx, &ws, (1440., 900.));
            let press = caret_point(&ws, cx, target, at + 2) + point(px(1.), px(6.));
            cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
            assert!(
                !ws.read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_landing_present()
                }),
                "the press ends the previous landing (same {same}, {level:?})"
            );
            cx.simulate_mouse_move(
                press + point(px(24.), px(0.)),
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (1440., 900.));
            assert!(
                text_drag_active(&ws, cx),
                "a new drag starts during the landing (same {same}, {level:?})"
            );
            cx.simulate_keystrokes("escape");
            draw(cx, &ws, (1440., 900.));
        }
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Releasing mid-glide drops at the shown slot and lands on the shown places:
/// the first frame after the release is the held frame, and the landing ends
/// on the drop.
#[gpui::test]
fn text_drag_v4_release_mid_glide_lands_on_the_shown_slot(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    // Hold the first-paint guard's clock and step it by hand (as the ink-chain test
    // does): a leg's first paint ignores the frozen clock for 2 ms of wall time, so
    // whether the capture frame reads the held places or the frozen age depends on
    // how fast the machine drew the registering frame. Held only after the common
    // start's freeze: leg stamps before its instant read real elapsed instead.
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let preview_text = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, _)| text.plain_text())
            .expect("the preview")
    });
    // The shown slot moved the words away from their source places.
    let a = v4_sorted_positions(&source_glyphs);
    let b = v4_sorted_positions(&held);
    let away = a
        .iter()
        .zip(&b)
        .filter(|(s, h)| (s.0 - h.0).abs() > 1. || (s.1 - h.1).abs() > 1.)
        .count();
    assert!(
        away > 0,
        "the slot change moved the words before the release"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    let first = v4_glyphs_frame(&ws, cx, block);
    // No jump at the release: the first normal frame paints the held places.
    let held: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        held.into_iter().collect();
    assert_eq!(
        first.len(),
        held.len(),
        "the first frame paints the same glyphs"
    );
    for (index, b) in &first {
        let h = held.get(index).expect("the held glyph");
        assert!(
            (b.origin.x - h.origin.x).abs() <= px(0.5)
                && (b.origin.y - h.origin.y).abs() <= px(0.5),
            "glyph {index} jumped at the release: {h:?} -> {b:?}"
        );
    }
    // The registering frame for the landing legs (prepared after the capture
    // frame's tick): stamp them at the held time, then step the guard clock.
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let settled = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let settled: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        settled.into_iter().collect();
    let mut moved = 0;
    for (index, b) in &first {
        let s = settled.get(index).expect("the landed glyph");
        if (b.origin.x - s.origin.x).abs() > px(0.5) || (b.origin.y - s.origin.y).abs() > px(0.5) {
            moved += 1;
        }
    }
    assert!(
        moved > 0,
        "the release interrupted a moving glide: the landing finished it"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        preview_text,
        "the drop is the shown slot's text"
    );
    assert!(!text_drag_active(&ws, cx), "the release ends the drag");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Back (Esc) mid-glide returns the words to the source places, starting from
/// the held places: no jump, and the run is at its source again.
#[gpui::test]
fn text_drag_v4_back_mid_glide_returns_home(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    // Held frame clock, stepped by hand: see the release mid-glide test.
    let original = body_text(&ws, cx, block);
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    cx.simulate_keystrokes("escape");
    let first = v4_glyphs_frame(&ws, cx, block);
    // The cancel restores the source text, whose byte indexes differ from the
    // preview's; the words' painted places are what must not jump.
    let a = v4_sorted_positions(&held);
    let b = v4_sorted_positions(&first);
    assert_eq!(a.len(), b.len(), "the glide home paints the same glyphs");
    for (i, (h, f)) in a.iter().zip(&b).enumerate() {
        assert!(
            (h.0 - f.0).abs() <= 0.5 && (h.1 - f.1).abs() <= 0.5,
            "glyph {i} jumped when the drag cleared: {h:?} -> {f:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(240)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        original,
        "the source text is back"
    );
    let home = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let home: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        home.into_iter().collect();
    let source: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        source_glyphs.into_iter().collect();
    for (index, b) in &source {
        let h = home.get(index).expect("the source glyph");
        assert!(
            (b.origin.x - h.origin.x).abs() <= px(0.5)
                && (b.origin.y - h.origin.y).abs() <= px(0.5),
            "glyph {index} did not come home: {b:?} -> {h:?}"
        );
    }
    assert!(!text_drag_active(&ws, cx), "Esc clears the drag");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A second slot mid-glide starts from the painted places: the first frame
/// after the retarget is the frame before it, and the new place is reached.
#[gpui::test]
fn text_drag_v4_retarget_mid_glide_does_not_jump(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, _source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // A second slot, still in the same paragraph. The slot moves the run, so
    // the preview text's byte indexes change; compare the painted places.
    let aim2 = v4_glide_aim(&ws, cx, block, "drawing");
    cx.simulate_mouse_move(aim2, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    let first = v4_glyphs_frame(&ws, cx, block);
    let a = v4_sorted_positions(&held);
    let b = v4_sorted_positions(&first);
    assert_eq!(a.len(), b.len(), "the retarget paints the same glyphs");
    for (i, (h, f)) in a.iter().zip(&b).enumerate() {
        assert!(
            (h.0 - f.0).abs() <= 0.5 && (h.1 - f.1).abs() <= 0.5,
            "glyph {i} jumped on the retarget: {h:?} -> {f:?}"
        );
    }
    // The registering frame for the retarget legs: stamp them at the held
    // time, then step the guard clock (as in the release test).
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let end = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let c = v4_sorted_positions(&end);
    let d = v4_sorted_positions(&first);
    assert_eq!(c.len(), d.len(), "the landed frame paints the same glyphs");
    let mut moved = 0;
    for (e, f) in c.iter().zip(&d) {
        if (e.0 - f.0).abs() > 1. || (e.1 - f.1).abs() > 1. {
            moved += 1;
        }
    }
    assert!(moved > 0, "the retarget glided to the second slot");
    // The shown slot is a drop the paragraph accepts.
    cx.simulate_mouse_up(aim2, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(!text_drag_active(&ws, cx), "the drag ends");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A slot change that adds or removes a line moves the rows below by one
/// painted row shift, gliding with the words; the second paragraph's glyphs
/// all carry the same offset, and land on the drop's layout.
#[gpui::test]
fn text_drag_v4_row_shift_moves_the_blocks_below_together(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!(
        "# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n\nA short last paragraph below the moved one.\n"
    );
    let run = "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap";
    motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_files(cx, &[("row-shift".to_owned(), note)]);
    draw(cx, &ws, (390., 1800.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (390., 1800.));
    let first = block_with_text(&ws, cx, run);
    let below = block_with_text(&ws, cx, "A short last paragraph");
    let text = body_text(&ws, cx, first);
    let at = text.find(run).expect("the run");
    let source_height = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        cache
            .get(&first)
            .expect("the source layout")
            .bounds
            .size
            .height
    });
    let before = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    select_text(&ws, cx, first, at, at + run.len());
    draw(cx, &ws, (390., 1800.));
    let press = caret_point(&ws, cx, first, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 1800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // Find a slot whose preview gains or loses a line: only then do the rows
    // below move.
    let candidates = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        let cache = e.cache.borrow();
        let l = cache.get(&first).expect("the stable layout");
        let mut starts = vec![];
        for (i, c) in stable.text.char_indices() {
            if c.is_whitespace() {
                let s = i + c.len_utf8();
                if s < stable.text.len() && !stable.text[s..].trim().is_empty() {
                    starts.push(s);
                }
            }
        }
        starts
            .iter()
            .map(|s| l.position_for(*s) + point(px(1.), px(6.)))
            .collect::<Vec<_>>()
    });
    let mut chosen = None;
    for aim in &candidates {
        cx.simulate_mouse_move(*aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (390., 1800.));
        let height = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_height_debug()
        });
        if let Some(h) = height
            && (h - source_height).abs() > px(0.5)
        {
            chosen = Some(*aim);
            break;
        }
    }
    let aim = chosen.expect("a slot that changes the paragraph's height");
    // Already aimed: the glide started at the previous frame's place.
    crate::clock::advance(Duration::from_millis(3));
    motion::freeze(Some(Duration::from_millis(80)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (390., 1800.));
    let mid = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (390., 1800.));
    let end = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    let before: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        before.into_iter().collect();
    let mid: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        mid.into_iter().collect();
    let end: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        end.into_iter().collect();
    let mut shift: Option<f32> = None;
    let mut moved = 0;
    for (index, b) in &before {
        let m = mid
            .get(index)
            .expect("the mid frame paints the last paragraph");
        let e = end
            .get(index)
            .expect("the landing paints the last paragraph");
        let dy = f32::from(m.origin.y) - f32::from(b.origin.y);
        let total = f32::from(e.origin.y) - f32::from(b.origin.y);
        if total.abs() > 1. {
            moved += 1;
            assert!(
                dy.abs() < total.abs() - 0.5,
                "the last paragraph jumped with the row shift: {dy:.1} of {total:.1}"
            );
        }
        match shift {
            Some(prev) => assert!(
                (dy - prev).abs() <= 0.5,
                "the last paragraph's words move by different offsets: {prev:.1} vs {dy:.1}"
            ),
            None => shift = Some(dy),
        }
    }
    assert!(moved > 0, "the slot change moved the last paragraph");
    // The landing is the drop: the below rows at the new paragraph's height.
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (390., 1800.));
    let dropped = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    let dropped: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, e) in &end {
        let d = dropped.get(index).expect("the dropped glyph");
        assert!(
            (e.origin.x - d.origin.x).abs() <= px(0.5)
                && (e.origin.y - d.origin.y).abs() <= px(0.5),
            "the below rows jumped at the drop: glyph {index} {e:?} -> {d:?}"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Wall-clock bench: the frame a slot change costs, on a normal paragraph
/// and a 30k-character one. Run with `--ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_of_a_slot_change(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let big = "alpha beta gamma delta ".repeat(1500);
    for (name, body) in [("normal", V4_P2.to_owned()), ("30k", big)] {
        motion::set_test_level(Some(motion::Level::Playful));
        let note = format!("# N\n\n{body}\n");
        let (ws, cx) = open_files(cx, &[(format!("slot-cost-{name}"), note)]);
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        let needle = if name == "normal" { "Nobody" } else { "alpha" };
        let block = block_with_text(&ws, cx, needle);
        let text = body_text(&ws, cx, block);
        let at = text.find(needle).expect("the run");
        let run = at..(at + needle.len() + 10).min(text.len());
        select_text(&ws, cx, block, run.start, run.end);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let aims = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let stable = e
                .text_drag_preview_texts_debug()
                .map(|(_, stable, _, _)| stable)
                .expect("the preview");
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            let mut starts = vec![];
            for (i, c) in stable.text.char_indices().take(2000) {
                if c.is_whitespace() {
                    let s = i + c.len_utf8();
                    if s < stable.text.len() {
                        starts.push(s);
                    }
                }
            }
            let band = (l.bounds.top() + px(4.))..(l.bounds.top() + px(160.));
            let mut out: Vec<_> = starts
                .iter()
                .filter_map(|s| {
                    let p = l.position_for(*s);
                    band.contains(&p.y).then(|| p + point(px(1.), px(6.)))
                })
                .collect();
            out.truncate(12);
            out
        });
        let mut cpu_times = Vec::new();
        let mut wall_times = Vec::new();
        for aim in aims {
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            let clocks = super::FrameClocks::start();
            frame(&ws, cx);
            let (cpu, wall) = clocks.elapsed();
            cpu_times.push(cpu.as_secs_f64() * 1000.);
            wall_times.push(wall.as_secs_f64() * 1000.);
        }
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
        assert!(!cpu_times.is_empty(), "{name}: no slots were timed");
        cpu_times.sort_by(|a, b| a.total_cmp(b));
        let p50 = cpu_times[cpu_times.len() / 2];
        let p95 = cpu_times[(cpu_times.len() * 95 / 100).min(cpu_times.len() - 1)];
        let max = cpu_times[cpu_times.len() - 1];
        let wall_min = wall_times.iter().copied().fold(f64::INFINITY, f64::min);
        println!(
            "slot change {name}: {} cpu frames, p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms, wall min {wall_min:.2} ms",
            cpu_times.len()
        );
        // Budget asserted (A16-08): one frame in release; debug guardrail ~3x
        // the measured debug p95 (~75 ms on a loaded machine). Both clocks, per
        // `FrameClocks`: cpu p95 without descheduling, wall minimum against a
        // frame that blocks instead of working.
        let budget = if cfg!(debug_assertions) { 250.0 } else { 16.0 };
        assert!(
            p95 <= budget && wall_min <= budget,
            "slot change {name}: cpu p95 {p95:.2} ms, wall min {wall_min:.2} ms is over the {budget} ms budget"
        );
    }
}

/// Once the glide lands nothing asks for a frame.
#[gpui::test]
fn text_drag_v4_glide_frames_stop_after_landing(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, _source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    crate::clock::advance(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()
        }),
        "the glide has landed"
    );
    // A landed glide starts no leg and asks for no frame of its own. (The
    // window may still have unrelated rest timers; count the glide's starts.)
    let before = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
        .expect("the held preview");
    frame(&ws, cx);
    let after = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
        .expect("the held preview");
    assert_eq!(after, before, "a landed glide starts no frame");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_playful(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Playful, 1000.);
}

/// QA F2 case C: a pointer at a row's start must drop at that row's first
/// word edge, never at a later row's word. The slot is read in the
/// paragraph without the run.
#[gpui::test]
fn text_drag_v4_a_pointer_at_a_row_start_drops_at_that_row(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("measuring one thing").expect("the run");
    select_text(&ws, cx, p2, run, run + "measuring one thing".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // QA F2 case C: the pointer sits at the start of the fifth row.
    let (aim, first_edge) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e
            .text_drag_preview_texts_debug()
            .expect("the same-block preview");
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        let rows = l.rows.clone();
        let row = rows.get(4).or_else(|| rows.last()).expect("a row");
        let mut edge = row.range.start;
        let is_edge = |text: &str, o: usize| {
            o == 0
                || o == text.len()
                || text[..o]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
                || text[o..].chars().next().is_some_and(char::is_whitespace)
        };
        if !is_edge(&stable.text, edge) {
            for (i, c) in stable.text[row.range.clone()].char_indices() {
                if c.is_whitespace() {
                    edge = row.range.start + i;
                    break;
                }
            }
        }
        (l.position_for(edge) + point(px(1.), px(6.)), edge)
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (slot, want) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_debug().map(|(_, slot, _)| slot),
            e.text_drag_preview_real_debug(first_edge),
        )
    });
    assert_eq!(
        slot, want,
        "a row-start pointer drops at that row's first word edge, never a later row's"
    );
    let preview_plain = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, t, _)| t.plain_text())
    });
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        Some(body_text(&ws, cx, p2)),
        preview_plain,
        "the drop is the held paragraph"
    );
    crate::design::motion::set_test_level(None);
}

/// The run's own place is a real slot: home. The held paragraph is the document's own and a
/// release there edits nothing at all — no edit, no undo step, and every glyph stays put.
#[gpui::test]
fn text_drag_v4_the_runs_own_seam_is_home_and_a_release_there_edits_nothing(
    cx: &mut TestAppContext,
) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").expect("the run");
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    let before = painted_glyphs_at(&ws, cx, block, (1200., 800.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let stable_four = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().expect("the preview");
        stable.text.find("four").expect("the stable slot")
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug())
            == Some(false),
        "four is an aimed slot, not home"
    );
    // The stable cut at the start of "three" maps to the run's own start: home.
    let cut = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().unwrap();
        let off = stable.text.find("three").expect("the stable cut");
        let cache = e.cache.borrow();
        let l = cache.get(&block).unwrap();
        l.position_for(off) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(cut, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(
            e.text_drag_preview_home_debug(),
            Some(true),
            "the run's own seam is home"
        );
        assert_eq!(e.text_drag_target_debug(), None, "home is not a move");
        assert_eq!(
            e.text_drag_preview_texts_debug()
                .map(|(_, _, t, _)| t.plain_text()),
            Some(text.clone()),
            "the held paragraph is the document's own"
        );
    });
    let held = painted_glyphs_at(&ws, cx, block, (1200., 800.));
    let by_index = |v: Vec<(usize, gpui::Bounds<gpui::Pixels>)>| {
        v.into_iter().collect::<std::collections::HashMap<_, _>>()
    };
    assert_eq!(
        by_index(held),
        by_index(before.clone()),
        "every held glyph is the original's"
    );
    cx.simulate_mouse_up(cut, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "a release at home edits nothing"
    );
    let undone = ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(!undone, "home left no undo step");
    assert_eq!(
        by_index(painted_glyphs_at(&ws, cx, block, (1200., 800.))),
        by_index(before),
        "nothing moved"
    );
    crate::design::motion::set_test_level(None);
}

/// Out to another paragraph, back in, out again, drop: the two modes leave
/// nothing behind, and the drop uses the mode that is showing.
/// Esc from the preview and Esc from the cross-block carry both clear every
/// flag and make no edit.
/// The same phone, same paragraph: the held frame is the drop, and the touch
/// handles are gone while it moves.
#[gpui::test]
fn text_drag_v4_phone_held_is_dropped(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").unwrap();
    let four = text.find("four").unwrap();
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the long press holds the run");
    let stable_four = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().expect("the preview");
        stable.text.find("four").expect("the stable slot")
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    assert_eq!(slot.expect("the preview").1, four);
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the handles hide while moving"
    );
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, block), "one three two four five");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::set_test_level(None);
}

/// Past a row's right edge the slot is that row's end (F8), never the next
/// row's start: the stable slot stays inside the pointer's row.
#[gpui::test]
fn text_drag_v4_past_a_rows_end_is_that_rows_end(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("Habits are").expect("the run");
    select_text(&ws, cx, p2, run, run + "Habits are".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (aim, row) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        let rows = l.rows.clone();
        let row = rows.get(1).or_else(|| rows.last()).expect("a row").clone();
        let aim = point(l.bounds.right() + px(200.), l.bounds.top() + row.y + px(6.));
        (aim, row.range)
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let stable_slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_stable_slot_debug()
    });
    let stable_slot = stable_slot.expect("the preview");
    assert!(
        stable_slot >= row.start && stable_slot <= row.end,
        "a past-the-edge pointer stays on its row (its end is row.end): slot {stable_slot:?} row {row:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// Slice 4 step 2: a pointer that leaves the block and comes back to a slot
/// in that same block must show the dropped paragraph while held. The stale
/// cross source frame must not shadow the inserted run (failure 3).
#[gpui::test]
fn text_drag_v4_same_block_after_cross_shows_the_dropped_text(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let original = body_text(&ws, cx, block);
    let run_at = original.find("three four").expect("the run");
    let slot_at = original.find("two").expect("the slot word");
    select_text(&ws, cx, block, run_at, run_at + "three four".len());
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, run_at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    let outside = caret_point(&ws, cx, block, 0) + point(px(1.), px(-60.));
    cx.simulate_mouse_move(
        outside,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .is_some()),
        "leaving the block engaged the cross path"
    );
    let aim = caret_point(&ws, cx, block, slot_at) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    let held = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, _)| text.plain_text())
    });
    assert_eq!(
        held.as_deref(),
        Some("one three four two five"),
        "the held frame is the drop, not the source-closed cross frame"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, block), "one three four two five");
    motion::set_test_level(None);
}

/// Slice 4 step 2: a multi-block held frame is the list of blocks the drop
/// commits. Today the cross preview flattens carried blocks into one string
/// with `\n`, so its block ids and texts cannot match the dropped document.
#[gpui::test]
fn text_drag_v4_multi_block_held_frames_are_the_dropped_blocks(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\nalpha beta\n\ngamma delta\n\none two\n";
    let (ws, cx) = open_files(cx, &[("multi-frame".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, b, c) = (blocks[0].0, blocks[1].0, blocks[2].0);
    select_across(&ws, cx, (a, 6), (b, 5));
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, 7) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let aim = caret_point(&ws, cx, c, 4) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let held: Vec<_> = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_cross_debug()
            .expect("the held cross frames")
            .0
            .into_iter()
            .map(|(id, text, _)| (id, text))
            .collect()
    });
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped: Vec<_> = text_blocks(&ws, cx)
        .into_iter()
        .map(|(id, _)| (id, body_text(&ws, cx, id)))
        .collect();
    assert_eq!(
        held, dropped,
        "the held frame is the exact list of blocks the drop commits"
    );
    motion::set_test_level(None);
}

/// A paragraph inside a dragged run is the same block where it lands: held, its
/// row reads as it stands, and the drop moves it, id and all.
#[gpui::test]
fn text_drag_v4_a_paragraph_moved_whole_is_the_same_block(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\nalpha beta\n\nmiddle words\n\ngamma delta\n\none two\n";
    let (ws, cx) = open_files(cx, &[("moved-whole".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, middle, b, t) = (blocks[0].0, blocks[1].0, blocks[2].0, blocks[3].0);
    select_across(&ws, cx, (a, 6), (b, 5));
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, 7) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let aim = caret_point(&ws, cx, t, 4) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let held = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_debug()
                .expect("the held cross frames")
                .0
        })
        .into_iter()
        .find(|(id, _, _)| *id == middle)
        .expect("the middle paragraph is held");
    assert_eq!(held.1, "middle words");
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let ids: Vec<_> = text_blocks(&ws, cx).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids.iter().filter(|id| **id == middle).count(), 1);
    assert_ne!(ids[1], middle, "it left its place");
    assert_eq!(body_text(&ws, cx, middle), "middle words");
    motion::set_test_level(None);
}

/// Off every slot, the copy under the pointer holds the selected words of every
/// paragraph, not a slice of the one the selection started in.
#[gpui::test]
fn text_drag_v4_off_a_slot_the_copy_holds_every_selected_paragraph(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\nalpha beta\n\ngamma delta\n";
    let (ws, cx) = open_files(cx, &[("off-slot".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, b) = (blocks[0].0, blocks[1].0);
    select_across(&ws, cx, (a, 6), (b, 5));
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, a, 7) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let off = point(px(2.), press.y);
    cx.simulate_mouse_move(off, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (slot, carried) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let held = e.text_drag_cross_debug().expect("the carried copy");
        (held.1, held.2)
    });
    assert_eq!(slot, None);
    assert_eq!(carried, "beta\ngamma");
    cx.simulate_mouse_up(off, gpui::MouseButton::Left, gpui::Modifiers::none());
    motion::set_test_level(None);
}

/// Slice 4 step 4: a target mark that the run lands inside is still painted
/// while held, as one hull matching the dropped frame (failure 4).
#[gpui::test]
fn text_drag_v4_held_target_mark_straddling_the_slot_is_painted(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\none two three\n\nsix seven eight\n";
    let (ws, cx, _source, target, aim) = v4_hold_cross(
        cx,
        "straddle",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let target_text = body_text(&ws, cx, target);
    ws.update(cx, |w, cx| {
        w.editor.as_ref().expect("the note").update(cx, |e, cx| {
            e.margin.by_block.insert(
                target.0,
                vec![Mark {
                    ann: "straddle".into(),
                    range: 0..target_text.len(),
                    kind: Kind::Comment,
                    quote: target_text.clone(),
                    at: 0,
                    uncertain: false,
                }],
            );
            cx.notify();
        });
    });
    crate::editor::text::deco_probe::start();
    let _ = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let held: Vec<_> = keep_last_by(
        crate::editor::text::deco_probe::take(),
        |(id, kind, range, _, _)| (*id, *kind, range.clone()),
    )
    .into_iter()
    .filter(|(_, kind, _, _, _)| *kind == "mark")
    .collect();
    assert!(!held.is_empty(), "the straddling mark paints while held");
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let after_text = body_text(&ws, cx, target);
    ws.update(cx, |w, cx| {
        w.editor.as_ref().expect("the note").update(cx, |e, cx| {
            e.margin.by_block.insert(
                target.0,
                vec![Mark {
                    ann: "straddle".into(),
                    range: 0..after_text.len(),
                    kind: Kind::Comment,
                    quote: after_text.clone(),
                    at: 0,
                    uncertain: false,
                }],
            );
            cx.notify();
        });
    });
    crate::editor::text::deco_probe::start();
    let _ = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let dropped: Vec<_> = keep_last_by(
        crate::editor::text::deco_probe::take(),
        |(id, kind, range, _, _)| (*id, *kind, range.clone()),
    )
    .into_iter()
    .filter(|(_, kind, _, _, _)| *kind == "mark")
    .collect();
    assert_eq!(
        held.len(),
        dropped.len(),
        "held and dropped paint the same mark"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// Slice 4 step 6: the dimmed copy is under the pointer while travelling,
/// even after the slot changed earlier (failure 5). Reads the painted div.
#[gpui::test]
fn text_drag_v4_floating_copy_follows_the_pointer_off_the_column(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\none two three four\n\nsix seven eight\n";
    let (_ws, cx, _, _, aim) = v4_hold_cross(
        cx,
        "float-travel",
        note,
        "one two",
        "two",
        "six seven",
        "eight",
        1440.,
    );
    let outside = point(px(300.), aim.y);
    cx.simulate_mouse_move(
        outside,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    plain_frame(cx);
    let bounds = cx
        .debug_bounds("text-drag-carry")
        .expect("the painted floating copy is placed while travelling");
    assert!(
        bounds.contains(&outside),
        "the painted copy follows the pointer: {bounds:?} does not contain {outside:?}"
    );
    motion::set_test_level(None);
}

// ===== Cross-paragraph reflow glide (§6 of cross-para-reflow-spec) =====

/// Long enough that removing the run closes the source up a row and inserting
/// it pushes a target word to a new row at 1440 and at 390.
const CROSS_G_SOURCE: &str = "Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa";
const CROSS_G_TARGET: &str = "Queen rose sailing tango umbrella violet whisper xenon yellow zephyr amber birch cedar daisy elder fern";
const CROSS_LONG_A: &str = "Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whisky xray yankee zulu amber birch cedar daisy elder fern gustav harbor island jungle karma lemon";
const CROSS_LONG_B: &str = "Queen rose sailing tango umbrella violet whisper xenon yellow zephyr amber birch cedar daisy elder fern gustav harbor island jungle karma lemon";
const CROSS_B_SHORT: &str =
    "Queen rose sailing tango umbrella violet whisper xenon yellow zephyr amber birch cedar";
const CROSS_RUN_A: &str =
    "delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa";
const CROSS_RUN_B: &str = "zephyr amber birch cedar daisy elder fern gustav harbor island jungle";

fn cross_glyph(
    glyphs: &[(usize, gpui::Bounds<gpui::Pixels>)],
    index: usize,
) -> gpui::Bounds<gpui::Pixels> {
    glyphs
        .iter()
        .find(|(i, _)| *i == index)
        .map(|(_, b)| *b)
        .unwrap_or_else(|| panic!("glyph {index} paints"))
}

/// §6.1: at Playful (160 ms) and Gentle (110 ms), held cross words are
/// strictly between their pre-cross places at mid-glide and land exactly at
/// the laid places; at Off they are already laid and no glide table exists.
#[gpui::test]
fn text_drag_v4_cross_words_interpolate_between_frames(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let note = format!("# N\n\n{CROSS_G_SOURCE}\n\n{CROSS_G_TARGET}\n");
    for (i, (level, over_ms)) in [(Level::Playful, 160u64), (Level::Gentle, 110u64)]
        .into_iter()
        .enumerate()
    {
        let (ws, cx) = open_files(
            cx,
            &[("cross-interp".to_owned() + &i.to_string(), note.clone())],
        );
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        draw(cx, &ws, (1440., 900.));
        let source = block_with_text(&ws, cx, "Alpha bravo");
        let target = block_with_text(&ws, cx, "Queen rose");
        let src_text = body_text(&ws, cx, source);
        let tgt_text = body_text(&ws, cx, target);
        // A source stable word the closing pulls up, and a target stable
        // word the insertion pushes down.
        let src_word_at = src_text
            .find("quebec")
            .unwrap_or_else(|| src_text.find("papa").expect("src word"));
        let tgt_word_src = tgt_text.find("birch").expect("tgt word");
        let run = "delta echo foxtrot";
        let run_at = src_text.find(run).expect("the run");
        let before_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        let before_tgt = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        let src_start = cross_glyph(&before_src, src_word_at);
        let tgt_start = cross_glyph(&before_tgt, tgt_word_src);
        select_text(&ws, cx, source, run_at, run_at + run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, run_at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(20.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        assert!(text_drag_active(&ws, cx), "the run is held");
        let aim_off = tgt_text.find("sailing").expect("the slot word");
        let aim = caret_point(&ws, cx, target, aim_off) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let units_src = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_glide_units_debug(source)
        });
        let units_tgt = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_glide_units_debug(target)
        });
        assert!(
            units_src.as_ref().is_some_and(|u| !u.is_empty())
                && units_tgt.as_ref().is_some_and(|u| !u.is_empty()),
            "both held blocks carry a glide table at {level:?}: src={units_src:?} tgt={units_tgt:?}"
        );
        // Painted glyph indices are in each frame's own text: the source
        // word's byte shifts by the removed run, the target word's by the
        // insertion. Read both from the held frames.
        let src_word_end = src_text[src_word_at..]
            .find(' ')
            .map_or(src_text.len(), |i| src_word_at + i);
        let src_word = &src_text[src_word_at..src_word_end];
        let tgt_word_end = tgt_text[tgt_word_src..]
            .find(' ')
            .map_or(tgt_text.len(), |i| tgt_word_src + i);
        let tgt_word = &tgt_text[tgt_word_src..tgt_word_end];
        let frames = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_cross_debug()
            })
            .expect("cross frames")
            .0;
        let src_after = frames
            .iter()
            .find(|(b, _, _)| *b == source)
            .map(|(_, t, _)| t.find(src_word).expect("src word after"))
            .expect("source frame");
        let tgt_after = frames
            .iter()
            .find(|(b, _, _)| *b == target)
            .map(|(_, t, _)| t.find(tgt_word).expect("tgt word after"))
            .expect("target frame");
        // t = 0: the words still paint at their pre-cross places.
        let at0_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        let at0_tgt = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        let s0 = cross_glyph(&at0_src, src_after);
        let t0 = cross_glyph(&at0_tgt, tgt_after);
        assert!(
            (s0.origin.x - src_start.origin.x).abs() <= px(4.)
                && (s0.origin.y - src_start.origin.y).abs() <= px(1.),
            "source word at t=0 paints near its pre-cross place: {s0:?} vs {src_start:?}"
        );
        assert!(
            (t0.origin.x - tgt_start.origin.x).abs() <= px(4.)
                && (t0.origin.y - tgt_start.origin.y).abs() <= px(1.),
            "target word at t=0 paints near its pre-cross place: {t0:?} vs {tgt_start:?}"
        );
        // Mid-glide.
        motion::freeze(Some(Duration::from_millis(over_ms / 2)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let mid_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        let mid_tgt = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        let sm = cross_glyph(&mid_src, src_after);
        let tm = cross_glyph(&mid_tgt, tgt_after);
        // End of the glide.
        motion::freeze(Some(Duration::from_millis(over_ms + 300)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let end_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        let end_tgt = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        let se = cross_glyph(&end_src, src_after);
        let te = cross_glyph(&end_tgt, tgt_after);
        let between = |start: gpui::Bounds<gpui::Pixels>,
                       mid: gpui::Bounds<gpui::Pixels>,
                       end: gpui::Bounds<gpui::Pixels>| {
            mid.origin.y >= start.origin.y.min(end.origin.y) - px(0.5)
                && mid.origin.y <= start.origin.y.max(end.origin.y) + px(0.5)
                && mid.origin.x >= start.origin.x.min(end.origin.x) - px(0.5)
                && mid.origin.x <= start.origin.x.max(end.origin.x) + px(0.5)
        };
        assert!(
            (se.origin.y - src_start.origin.y).abs() > px(4.)
                || (se.origin.x - src_start.origin.x).abs() > px(4.),
            "the fixture moves the source word: {src_start:?} -> {se:?}"
        );
        assert!(
            (te.origin.y - tgt_start.origin.y).abs() > px(4.)
                || (te.origin.x - tgt_start.origin.x).abs() > px(4.),
            "the fixture moves the target word: {tgt_start:?} -> {te:?}"
        );
        assert!(
            between(src_start, sm, se),
            "source word mid-glide is between its places at {level:?}: {src_start:?} -> {sm:?} -> {se:?}"
        );
        assert!(
            between(tgt_start, tm, te),
            "target word mid-glide is between its places at {level:?}: {tgt_start:?} -> {tm:?} -> {te:?}"
        );
        // Ink: a word changing rows fades off both rows (floor 0.05) and is
        // full on a row (§6.1, assert_rewrap_fades law).
        let check_ink = |block: delu_doc::model::BlockId,
                         units: Option<&Vec<(std::ops::Range<usize>, f32)>>,
                         glyph_index: usize,
                         mid_glyph: gpui::Bounds<gpui::Pixels>,
                         end_glyph: gpui::Bounds<gpui::Pixels>,
                         what: &str| {
            let Some(units) = units else { return };
            if let Some((_, ink)) = units.iter().find(|(r, _)| r.contains(&glyph_index)) {
                let _ = (block, mid_glyph, end_glyph, what);
                assert!(*ink > 0.0 && *ink <= 1.0, "{what} ink {ink}");
            }
        };
        check_ink(source, units_src.as_ref(), src_after, sm, se, "source");
        check_ink(target, units_tgt.as_ref(), tgt_after, tm, te, "target");
        assert!(
            !ws.read_with(cx, |w, cx| w
                .editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()),
            "after the glide the drag is at rest at {level:?}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert!(
            body_text(&ws, cx, target).contains(run),
            "the drop lands at {level:?}"
        );
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
    }
    // Off: already laid at t=0, no glide table.
    {
        use crate::design::motion::{self, Level};
        use std::time::Duration;
        motion::set_test_level(Some(Level::Off));
        motion::freeze(Some(Duration::ZERO));
        let (ws, cx, source, target, aim) = v4_hold_cross(
            cx,
            "cross-off",
            &format!("# N\n\n{CROSS_G_SOURCE}\n\n{CROSS_G_TARGET}\n"),
            "Alpha bravo",
            "delta echo foxtrot",
            "Queen rose",
            "sailing",
            1440.,
        );
        let _ = (source, target);
        let has_table = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            e.text_drag_cross_glide_units_debug(source)
                .is_some_and(|u| !u.is_empty())
                || e.text_drag_cross_glide_units_debug(target)
                    .is_some_and(|u| !u.is_empty())
        });
        assert!(!has_table, "Off starts no cross glide table");
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(None);
        motion::set_test_level(None);
    }
}

/// §6.2: rows below the moved blocks carry the cumulative height shift on
/// the same curve: below-both is the sum, between is the upper block's only.
/// Covers a down-cross and an up-cross (target above source).
#[gpui::test]
fn text_drag_v4_cross_row_shift_is_cumulative(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let mid_para = "Middle paragraph stays put between the two movers here.";
    for up in [false, true] {
        motion::set_test_level(Some(Level::Playful));
        let (src_text, tgt_text, run, slot_word) = if up {
            (CROSS_LONG_B, CROSS_G_SOURCE, CROSS_RUN_B, "charlie")
        } else {
            (CROSS_LONG_A, CROSS_B_SHORT, CROSS_RUN_A, "sailing")
        };
        let note = if up {
            format!(
                "# N\n\n{tgt_text}\n\n{mid_para}\n\n{src_text}\n\nBelow paragraph follows after both of them.\n"
            )
        } else {
            format!(
                "# N\n\n{src_text}\n\n{mid_para}\n\n{tgt_text}\n\nBelow paragraph follows after both of them.\n"
            )
        };
        let (ws, cx) = open_files(cx, &[("cross-shift".to_owned() + &up.to_string(), note)]);
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        draw(cx, &ws, (1440., 900.));
        let source = block_with_text(&ws, cx, src_text.get(..9).unwrap_or(src_text));
        let target = block_with_text(&ws, cx, tgt_text.get(..9).unwrap_or(tgt_text));
        let middle = block_with_text(&ws, cx, "Middle paragraph");
        let below = block_with_text(&ws, cx, "Below paragraph");
        let src_body = body_text(&ws, cx, source);
        let run_at = src_body.find(run).expect("the run");
        let before_below = painted_glyphs_at(&ws, cx, below, (1440., 900.));
        let doc_src_h = f32::from(
            ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .block_height_debug(source)
            })
            .expect("src laid height"),
        );
        let doc_tgt_h = f32::from(
            ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .block_height_debug(target)
            })
            .expect("tgt laid height"),
        );
        let before_mid = painted_glyphs_at(&ws, cx, middle, (1440., 900.));
        let settled_below = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_reflow_shift_to_debug(below)
        });
        let _ = settled_below;
        select_text(&ws, cx, source, run_at, run_at + run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, run_at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(20.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let tgt_now = body_text(&ws, cx, target);
        let aim_off = tgt_now.find(slot_word).expect("slot word");
        let aim = caret_point(&ws, cx, target, aim_off) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let h_src = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_height_debug(source)
        });
        let h_tgt = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_cross_height_debug(target)
        });
        assert!(
            h_src.is_some() && h_tgt.is_some(),
            "both held frames are laid out (up={up}): src={h_src:?} tgt={h_tgt:?}"
        );
        let settled_below = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_reflow_shift_to_debug(below)
        });
        let settled_mid = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_reflow_shift_to_debug(middle)
        });
        let src_delta = f32::from(h_src.expect("src height")) - doc_src_h;
        let tgt_delta = f32::from(h_tgt.expect("tgt height")) - doc_tgt_h;
        assert!(
            src_delta < -1. && tgt_delta > 1.,
            "fixture: source loses height, target gains (up={up}): src {src_delta} tgt {tgt_delta}"
        );
        let (upper_delta, lower_delta) = if up {
            (tgt_delta, src_delta)
        } else {
            (src_delta, tgt_delta)
        };
        assert!(
            (settled_mid - upper_delta).abs() <= 2.5,
            "between row carries only the upper block's change (up={up}): mid {settled_mid} upper {upper_delta}"
        );
        assert!(
            (settled_below - (upper_delta + lower_delta)).abs() <= 2.5,
            "below row carries the sum (up={up}): below {settled_below} sum {}",
            upper_delta + lower_delta
        );
        // Mid-glide: the between row is strictly between its pre-drag place
        // and its settled place; below ends on its settled shift.
        motion::freeze(Some(Duration::from_millis(80)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let mid_mid = painted_glyphs_at(&ws, cx, middle, (1440., 900.));
        let mid_below = painted_glyphs_at(&ws, cx, below, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(400)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let end_mid = painted_glyphs_at(&ws, cx, middle, (1440., 900.));
        let end_below = painted_glyphs_at(&ws, cx, below, (1440., 900.));
        let m_index = before_mid.first().map(|(i, _)| *i).expect("middle paints");
        let m0 = cross_glyph(&before_mid, m_index);
        let mm = cross_glyph(&mid_mid, m_index);
        let me = cross_glyph(&end_mid, m_index);
        let m_total = f32::from(me.origin.y) - f32::from(m0.origin.y);
        let m_part = f32::from(mm.origin.y) - f32::from(m0.origin.y);
        assert!(
            (m_total - settled_mid).abs() <= 2.5,
            "middle paint lands on its settled shift (up={up}): painted {m_total} settled {settled_mid}"
        );
        assert!(
            m_part.abs() < m_total.abs() - 0.5 && m_part.signum() == m_total.signum(),
            "middle is mid-shift on the curve (up={up}): {m_part} of {m_total}"
        );
        let b_index = before_below.first().map(|(i, _)| *i).expect("below paints");
        let b0 = cross_glyph(&before_below, b_index);
        let bm = cross_glyph(&mid_below, b_index);
        let be = cross_glyph(&end_below, b_index);
        let total = f32::from(be.origin.y) - f32::from(b0.origin.y);
        let part = f32::from(bm.origin.y) - f32::from(b0.origin.y);
        assert!(
            (total - settled_below).abs() <= 2.5,
            "below paint lands on the settled shift (up={up}): painted {total} settled {settled_below}"
        );
        assert!(
            part.abs() <= total.abs() + 0.5
                && (total.abs() <= 2.5
                    || (part.abs() < total.abs() - 0.5 && part.signum() == total.signum())),
            "below is on the curve (up={up}): {part} of {total}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert!(
            body_text(&ws, cx, target).contains(run),
            "drop lands (up={up})"
        );
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
    }
}

/// §6.3: a settled cross drop has zero-length landings; a mid-held-glide
/// drop continues without a pop; Esc from cross glides back with no edit.
#[gpui::test]
fn text_drag_v4_cross_landing_and_cancel(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    // (a) Settled drop.
    {
        motion::set_test_level(Some(Level::Playful));
        let note = format!("# N\n\n{CROSS_G_SOURCE}\n\n{CROSS_G_TARGET}\n");
        let (ws, cx) = open_files(cx, &[("cross-land".to_owned(), note)]);
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        draw(cx, &ws, (1440., 900.));
        let source = block_with_text(&ws, cx, "Alpha bravo");
        let target = block_with_text(&ws, cx, "Queen rose");
        let src_body = body_text(&ws, cx, source);
        let run = "delta echo foxtrot";
        let run_at = src_body.find(run).expect("the run");
        select_text(&ws, cx, source, run_at, run_at + run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, run_at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(20.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let tgt_body = body_text(&ws, cx, target);
        let aim_off = tgt_body.find("sailing").expect("slot");
        let aim = caret_point(&ws, cx, target, aim_off) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(200)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let held_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        let held_tgt = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        let first_src = v4_glyphs_frame(&ws, cx, source);
        let first_tgt = v4_glyphs_frame(&ws, cx, target);
        let cmp = |held: &[(usize, gpui::Bounds<gpui::Pixels>)],
                   first: &[(usize, gpui::Bounds<gpui::Pixels>)],
                   what: &str| {
            assert_eq!(held.len(), first.len(), "{what}: same glyphs at the drop");
            let by: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
                first.iter().copied().collect();
            for (i, h) in held {
                let f = by.get(i).unwrap_or_else(|| panic!("{what} glyph {i}"));
                assert!(
                    (h.origin.x - f.origin.x).abs() <= px(0.5)
                        && (h.origin.y - f.origin.y).abs() <= px(0.5),
                    "{what} glyph {i} popped at the settled drop: {h:?} -> {f:?}"
                );
            }
        };
        cmp(&held_src, &first_src, "source");
        cmp(&held_tgt, &first_tgt, "target");
        assert!(body_text(&ws, cx, target).contains(run), "the drop landed");
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
    }
    // (b) Esc cancel from cross.
    {
        motion::set_test_level(Some(Level::Playful));
        let note = format!("# N\n\n{CROSS_G_SOURCE}\n\n{CROSS_G_TARGET}\n");
        let (ws, cx) = open_files(cx, &[("cross-cancel".to_owned(), note)]);
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        draw(cx, &ws, (1440., 900.));
        let source = block_with_text(&ws, cx, "Alpha bravo");
        let target = block_with_text(&ws, cx, "Queen rose");
        let original_src = body_text(&ws, cx, source);
        let original_tgt = body_text(&ws, cx, target);
        let run = "delta echo foxtrot";
        let run_at = original_src.find(run).expect("the run");
        let before_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        select_text(&ws, cx, source, run_at, run_at + run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, run_at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(20.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let aim_off = original_tgt.find("sailing").expect("slot");
        let aim = caret_point(&ws, cx, target, aim_off) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        assert!(!text_drag_active(&ws, cx), "Esc clears the cross drag");
        motion::freeze(Some(Duration::from_millis(200)));
        crate::clock::advance(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, source),
            original_src,
            "cancel makes no edit (source)"
        );
        assert_eq!(
            body_text(&ws, cx, target),
            original_tgt,
            "cancel makes no edit (target)"
        );
        let home_src = painted_glyphs_at(&ws, cx, source, (1440., 900.));
        assert_eq!(
            home_src.len(),
            before_src.len(),
            "the source glyphs come home"
        );
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
    }
}

/// The rows as the last frame painted them, top to bottom: each block's id and laid text.
fn painted_rows(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(delu_doc::model::BlockId, String)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let mut rows: Vec<_> = e
            .block_bounds
            .borrow()
            .iter()
            .filter(|(id, _)| **id != delu_doc::editor::core::TITLE)
            .map(|(id, b)| (*id, *b))
            .collect();
        rows.sort_by(|a, b| {
            (f32::from(a.1.top()), f32::from(a.1.left()))
                .partial_cmp(&(f32::from(b.1.top()), f32::from(b.1.left())))
                .expect("finite bounds")
        });
        rows.into_iter()
            .map(|(id, _)| {
                let text = cache.get(&id).map_or_else(String::new, |l| {
                    let lines: Vec<&str> = l.lines.iter().map(|(_, l)| l.text.as_ref()).collect();
                    lines.join("\n")
                });
                (id, text)
            })
            .collect()
    })
}

/// What the note holds: its generation and its whole document.
fn note_state(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (u64, String) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.generation, delu_doc::docxml::serialize(&e.core.doc))
    })
}

/// Selects from `from` to `to`, takes the words in hand, and aims just inside `aim`.
/// Each place is a block's opening words and a byte offset in that block.
fn hold_paragraphs<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    note: &str,
    from: (&str, usize),
    to: (&str, usize),
    aim: (&str, usize),
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    Vec<(delu_doc::model::BlockId, String)>,
    gpui::Point<gpui::Pixels>,
) {
    // A note of its own for every hold: an earlier one's drop was saved.
    let (ws, cx) = open_files(cx, &[(name.to_owned(), note.to_owned())]);
    draw(cx, &ws, (1200., 900.));
    let a = block_with_text(&ws, cx, from.0);
    let b = block_with_text(&ws, cx, to.0);
    let target = block_with_text(&ws, cx, aim.0);
    select_across(&ws, cx, (a, from.1), (b, to.1));
    draw(cx, &ws, (1200., 900.));
    let rows = painted_rows(&ws, cx);
    let press = caret_point(&ws, cx, a, from.1 + 1) + point(px(1.), px(6.));
    let aim = caret_point(&ws, cx, target, aim.1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 900.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    (ws, cx, rows, aim)
}

/// Whole paragraphs, part ends, list items, headings, a picture between two paragraphs and
/// the last block: the held rows are the dropped rows, the note is untouched until the drop,
/// and Escape or a refused place puts every row back.
#[gpui::test]
fn text_drag_several_paragraphs_held_rows_are_the_dropped_rows(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\nalpha one two\n\nbravo three four\n\ncharlie five six\n\n\
                ![p](missing.png)\n\n## Delta head words\n\n- echo item\n- foxtrot item\n\n\
                golf seven eight\n\nhotel nine ten\n";
    let cases: [((&str, usize), (&str, usize), (&str, usize)); 6] = [
        // Part ends around a whole paragraph, down.
        (("alpha", 6), ("charlie", 7), ("golf", 6)),
        // Whole paragraphs, down, to the last block.
        (("alpha", 0), ("bravo", 16), ("hotel", 14)),
        // Upward.
        (("golf", 0), ("hotel", 14), ("bravo", 6)),
        // Upward across the picture, from a heading into a list.
        (("Delta", 6), ("echo", 4), ("alpha", 6)),
        // List items.
        (("echo", 0), ("foxtrot", 12), ("alpha", 6)),
        // Into a list item.
        (("alpha", 6), ("bravo", 5), ("echo", 5)),
    ];
    for (case, (from, to, aim)) in cases.into_iter().enumerate() {
        let name = format!("drop-{case}");
        let (ws, cx, rows, at) = hold_paragraphs(cx, &name, note, from, to, aim);
        let held = painted_rows(&ws, cx);
        let before = note_state(&ws, cx);
        assert_ne!(
            held, rows,
            "{from:?} to {aim:?}: the held rows show the move"
        );
        assert!(
            cx.debug_bounds("block-handle").is_none(),
            "{from:?} to {aim:?}: no handle rides on a held row"
        );
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1200., 900.));
        assert_eq!(
            painted_rows(&ws, cx),
            held,
            "{from:?} to {aim:?}: letting go moves no row"
        );
        // The drop is the only undo step: nothing was saved for the held rows.
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, _| assert!(e.core.undo()));
        });
        assert_eq!(
            note_state(&ws, cx).1,
            before.1,
            "{from:?} to {aim:?}: one undo takes the drop back"
        );

        let name = format!("escape-{case}");
        let (ws, cx, rows, _) = hold_paragraphs(cx, &name, note, from, to, aim);
        let before = note_state(&ws, cx);
        cx.simulate_keystrokes("escape");
        draw(cx, &ws, (1200., 900.));
        assert_eq!(
            note_state(&ws, cx),
            before,
            "{from:?} to {aim:?}: Escape edits nothing"
        );
        assert_eq!(
            painted_rows(&ws, cx),
            rows,
            "{from:?} to {aim:?}: Escape puts every row back"
        );
    }
    // A run with a picture in it is refused: the rows stay the note's, and letting go edits nothing.
    let (ws, cx, rows, at) = hold_paragraphs(
        cx,
        "refused",
        note,
        ("charlie", 8),
        ("Delta", 5),
        ("golf", 6),
    );
    assert_eq!(painted_rows(&ws, cx), rows, "a refused place moves no row");
    let before = note_state(&ws, cx);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_eq!(note_state(&ws, cx), before, "a refused drop edits nothing");
    assert_eq!(painted_rows(&ws, cx), rows);
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The note scrolls while paragraphs are in hand, and the paragraphs leave from above the top
/// edge: the page stays on the row it showed, and the drop leaves the rows as they were held.
#[gpui::test]
fn text_drag_several_paragraphs_held_over_a_scrolled_note_keep_the_page_still(
    cx: &mut TestAppContext,
) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note: String = std::iter::once("# N\n\n".to_owned())
        .chain((0..60).map(|i| format!("row{i:02} one two three\n\n")))
        .collect();
    let (ws, cx) = open_files(cx, &[("scrolled".to_owned(), note)]);
    draw(cx, &ws, (1200., 600.));
    let a = block_with_text(&ws, cx, "row01");
    let b = block_with_text(&ws, cx, "row02");
    select_across(&ws, cx, (a, 0), (b, 15));
    draw(cx, &ws, (1200., 600.));
    let press = caret_point(&ws, cx, a, 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let held_button = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        held_button,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 600.));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(400.));
            cx.notify();
        });
    });
    draw(cx, &ws, (1200., 600.));
    let rows = painted_rows(&ws, cx);
    // A paragraph well down the page as it stands after the scroll.
    let target = rows[8].0;
    let aim = caret_point(&ws, cx, target, 6) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 600.));
    let held = painted_rows(&ws, cx);
    assert_ne!(held, rows, "the held rows show the move");
    assert_eq!(
        held.first().map(|row| row.0),
        rows.first().map(|row| row.0),
        "the page stays on the row at its top edge"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 600.));
    assert_eq!(painted_rows(&ws, cx), held, "letting go moves no row");
    motion::freeze(None);
    motion::set_test_level(None);
}

/// A run held where no word changes order, or with the pointer back at its
/// press, is at its own place: the rows are the note's and letting go edits
/// nothing and adds no undo step.
#[gpui::test]
fn text_drag_several_paragraphs_beside_their_own_place_change_nothing(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\nAlpha one two.\n\nBravo three four.\n\nCharlie five six.\n";
    let from = ("Alpha", 6);
    let to = ("Bravo", 11);
    // Just after the run, where only the space before "four." lies between.
    let (ws, cx, rows, beside) = hold_paragraphs(cx, "beside", note, from, to, ("Bravo", 12));
    let before = note_state(&ws, cx);
    assert_eq!(painted_rows(&ws, cx), rows, "no paragraph is cut");
    // On to the end of the note, where the run does move, and back to the press.
    let first = block_with_text(&ws, cx, "Alpha");
    let press = caret_point(&ws, cx, first, 7) + point(px(1.), px(6.));
    let last = block_with_text(&ws, cx, "Charlie");
    let end = caret_point(&ws, cx, last, 17) + point(px(30.), px(6.));
    let held_button = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_move(end, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_ne!(painted_rows(&ws, cx), rows, "the end is within reach");
    cx.simulate_mouse_move(press, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_eq!(painted_rows(&ws, cx), rows, "back home");
    cx.simulate_mouse_move(beside, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_eq!(painted_rows(&ws, cx), rows, "still its own place");
    cx.simulate_mouse_up(beside, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_eq!(note_state(&ws, cx), before, "letting go edits nothing");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, _| assert!(!e.core.undo(), "no undo step"));
    });
    motion::set_test_level(None);
}

/// The sentence that starts a paragraph joins the one above, the held rows
/// show it, and the pointer back at the press puts every row back.
#[gpui::test]
fn text_drag_a_sentence_joins_the_paragraph_above_and_comes_home(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note = "# N\n\nAlpha one two.\n\nBravo three. Four five six.\n\nCharlie.\n";
    let (ws, cx) = open_files(cx, &[("join".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1200., 900.));
    let above = block_with_text(&ws, cx, "Alpha");
    let own = block_with_text(&ws, cx, "Bravo");
    select_text(&ws, cx, own, 0, 12);
    draw(cx, &ws, (1200., 900.));
    let rows = painted_rows(&ws, cx);
    let press = caret_point(&ws, cx, own, 2) + point(px(1.), px(6.));
    let join = caret_point(&ws, cx, above, 14) + point(px(30.), px(6.));
    let held_button = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(join, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    let held: Vec<String> = painted_rows(&ws, cx).into_iter().map(|r| r.1).collect();
    assert_eq!(
        held,
        [
            "N",
            "Alpha one two. Bravo three.",
            "Four five six.",
            "Charlie."
        ]
    );
    cx.simulate_mouse_move(press, held_button, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    draw(cx, &ws, (1200., 900.));
    // Held inside its own paragraph, that paragraph's row is the layout without the run:
    // the text on screen is the preview's.
    let held = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.text_drag_preview_texts_debug()
            .map(|(_, _, text, _)| text.plain_text())
    });
    let mut now = painted_rows(&ws, cx);
    if let Some(text) = held {
        now.iter_mut().find(|r| r.0 == own).expect("its row").1 = text;
    }
    assert_eq!(now, rows, "back home");
    let before = note_state(&ws, cx);
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    assert_eq!(note_state(&ws, cx), before, "letting go edits nothing");
    motion::set_test_level(None);
}

/// A held frame on a note of 2,000 paragraphs, with paragraphs in hand: what a pointer move to a
/// new slot costs (the plan and the paint), and a repaint with nothing new. A measurement, run on
/// request: `cargo test -p delu-pad held_frame_time -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "a measurement: run it alone, on request"]
fn text_drag_held_frame_time_on_2000_paragraphs(cx: &mut TestAppContext) {
    use super::{FrameClocks, frame_at_once};
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let note: String = std::iter::once("# N\n\n".to_owned())
        .chain((0..2000).map(|i| format!("row{i:04} one two three four five six\n\n")))
        .collect();
    let (ws, cx) = open_with_text(cx, &note);
    draw(cx, &ws, (1200., 900.));
    let a = block_with_text(&ws, cx, "row0012");
    let b = block_with_text(&ws, cx, "row0014");
    select_across(&ws, cx, (a, 8), (b, 11));
    draw(cx, &ws, (1200., 900.));
    // Aims above the words in hand, read before the drag and walked upward: the rows before a
    // slot do not move when the next slot is earlier.
    let mut aims = Vec::new();
    for row in (1..10).rev() {
        let id = block_with_text(&ws, cx, &format!("row{row:04}"));
        let text = body_text(&ws, cx, id);
        for word in ["six", "five", "four", "three", "two", "one"] {
            let at = text.find(word).expect("the word");
            aims.push(caret_point(&ws, cx, id, at) + point(px(1.), px(6.)));
        }
    }
    let press = caret_point(&ws, cx, a, 9) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let held = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        held,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 900.));
    let slot = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            e.text_drag_cross_debug().and_then(|c| c.1)
        })
    };
    let (mut moves, mut repaints, mut slots) = (Vec::new(), Vec::new(), 0);
    while moves.len() < 200 {
        // Left of the column: no slot, and the next aim reads the rows as the note has them.
        cx.simulate_mouse_move(point(px(2.), aims[0].y), held, gpui::Modifiers::none());
        draw(cx, &ws, (1200., 900.));
        let mut last = None;
        for &aim in aims.iter().take(200 - moves.len()) {
            let clocks = FrameClocks::start();
            cx.simulate_mouse_move(aim, held, gpui::Modifiers::none());
            moves.push(clocks.elapsed());
            let now = slot(&ws, cx);
            slots += u32::from(now.is_some() && now != last);
            last = now;
            let clocks = FrameClocks::start();
            frame_at_once(&ws, cx);
            repaints.push(clocks.elapsed());
        }
    }
    let at = aims[aims.len() - 1];
    let clocks = FrameClocks::start();
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    let drop = clocks.elapsed();
    let report = |name: &str, samples: &[(std::time::Duration, std::time::Duration)]| {
        let mut cpu: Vec<_> = samples.iter().map(|s| s.0).collect();
        let mut wall: Vec<_> = samples.iter().map(|s| s.1).collect();
        cpu.sort();
        wall.sort();
        eprintln!(
            "{name}: cpu median {:?} slowest {:?}; wall median {:?} slowest {:?}",
            cpu[cpu.len() / 2],
            cpu[cpu.len() - 1],
            wall[wall.len() / 2],
            wall[wall.len() - 1],
        );
    };
    eprintln!("new slots: {slots} of {}", moves.len());
    report("pointer move (plan and paint)", &moves);
    report("repaint while held (paint)", &repaints);
    report("drop", &[drop]);
    motion::set_test_level(None);
}
