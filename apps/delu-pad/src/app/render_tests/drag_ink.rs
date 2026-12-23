//! What a held run costs and how its frames are inked. The held picture puts other paragraphs
//! at the same row numbers, so ink goes by block; and a held move builds the rows on screen,
//! however far the run has gone. Library data is temporary.

use super::{FRAME, draw, open_with_text, plain_frame};
use crate::app::Workspace;
use crate::design::motion;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::editor::take_row_ink;
use delu_doc::model::BlockId;
use gpui::{
    Entity, ListOffset, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};
use std::collections::HashMap;

const SIZE: (f32, f32) = (1000., 900.);

/// A window over a note of `n` one-line paragraphs, with Playful motion.
fn open(cx: &mut TestAppContext, n: usize) -> (Entity<Workspace>, &mut VisualTestContext) {
    motion::set_test_level(Some(motion::Level::Playful));
    let note: String = (0..n)
        .map(|i| format!("Paragraph {i:04} has a few plain words in it.\n\n"))
        .collect();
    let (ws, cx) = open_with_text(cx, &note);
    draw(cx, &ws, SIZE);
    (ws, cx)
}

fn paragraphs(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(BlockId, usize)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .iter()
            .filter(|u| u.text && u.id != TITLE)
            .map(|u| (u.id, e.core.len_of(u.id)))
            .collect()
    })
}

fn at(ws: &Entity<Workspace>, cx: &mut VisualTestContext, pos: Pos) -> Point<Pixels> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&pos.block).expect("the paragraph was laid out");
        l.position_for(pos.offset) + point(px(2.), l.line_height / 2.)
    })
}

/// Selects `run`, lets the paper fog settle, then presses in it and drags far enough to lift.
fn lift(ws: &Entity<Workspace>, cx: &mut VisualTestContext, run: Selection) -> Point<Pixels> {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = run;
            cx.notify();
        });
    });
    draw(cx, ws, SIZE);
    for _ in 0..30 {
        crate::clock::advance(FRAME);
    }
    draw(cx, ws, SIZE);
    let press = at(ws, cx, Pos::new(run.anchor.block, run.anchor.offset + 2));
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    plain_frame(cx);
    press
}

fn move_to(cx: &mut VisualTestContext, p: Point<Pixels>) {
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    plain_frame(cx);
}

/// The last ink each block was built with since the last call.
fn ink() -> HashMap<BlockId, (f32, bool)> {
    take_row_ink()
        .into_iter()
        .map(|(id, veil, clear)| (id, (veil, clear)))
        .collect()
}

/// Every row of every held frame is inked as it was at the lift, except where the held
/// words are: they are in full ink there, with the words around them as before.
#[gpui::test]
fn every_held_frame_keeps_each_paragraph_the_ink_it_had(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx, 12);
    let ps = paragraphs(&ws, cx);
    let (first, second) = (ps[1], ps[2]);
    let runs = [
        // two whole paragraphs, then all the words of one paragraph and some of them: words
        // can go into another paragraph
        (Pos::new(first.0, 0), Pos::new(second.0, second.1)),
        (Pos::new(first.0, 0), Pos::new(first.0, first.1)),
        (Pos::new(first.0, 10), Pos::new(first.0, 20)),
    ];
    for focus in [false, true] {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.focus_mode = focus;
                cx.notify();
            });
        });
        for (run, (anchor, head)) in runs.into_iter().enumerate() {
            let words = run > 0;
            take_row_ink();
            let press = lift(&ws, cx, Selection { anchor, head });
            let before = ink();
            let held = |id: BlockId| id == anchor.block || id == head.block;
            // 专注模式 keeps one paragraph before the lift: the caret's
            assert!(before[&head.block].0 == 0., "the run is lit: {before:?}");
            assert!(before[&ps[5].0].0 > 0., "the rest is dimmed: {before:?}");
            // down past several paragraphs, far down, back above and home
            let way = [20., 60., 100., 140., 220., 160., 90., 30., -20., 2.];
            let mut joined = false;
            for (step, dy) in way.into_iter().enumerate() {
                move_to(cx, press + point(px(40.), px(dy)));
                for (id, veil, clear) in take_row_ink() {
                    let was = before.get(&id).map_or(before[&ps[5].0].0, |b| b.0);
                    let at = format!("focus {focus} run {run} step {step}: {id:?}");
                    if held(id) {
                        assert_eq!((veil, clear), (0., false), "{at}: the run stays lit");
                    } else {
                        assert!((veil - was).abs() < 1e-3, "{at}: ink {veil} was {was}");
                        assert!(words || !clear, "{at}: only words are inked inside another");
                        joined |= clear;
                    }
                }
            }
            assert_eq!(
                joined, words,
                "focus {focus} run {run}: words join a paragraph"
            );
            cx.simulate_keystrokes("escape");
            cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
            draw(cx, &ws, SIZE);
        }
    }
}

/// The rows built by one held move and by Escape, with paragraphs 1 and 2 held and the page
/// scrolled so that paragraph `away` is at its top.
fn rows_built(cx: &mut TestAppContext, n: usize, away: usize) -> (usize, usize) {
    let (ws, cx) = open(cx, n);
    let ps = paragraphs(&ws, cx);
    let run = Selection {
        anchor: Pos::new(ps[1].0, 0),
        head: Pos::new(ps[2].0, ps[2].1),
    };
    let press = lift(&ws, cx, run);
    move_to(cx, press + point(px(0.), px(120.)));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(ListOffset {
                item_ix: away,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
    let spot = point(press.x, px(400.));
    move_to(cx, spot);
    draw(cx, &ws, SIZE);
    take_row_ink();
    move_to(cx, spot + point(px(0.), px(80.)));
    let moved = take_row_ink().len();
    cx.simulate_keystrokes("escape");
    plain_frame(cx);
    let escaped = take_row_ink().len();
    cx.simulate_mouse_up(spot, MouseButton::Left, Modifiers::none());
    (moved, escaped)
}

#[gpui::test]
fn a_held_move_builds_the_rows_on_screen_however_far_the_run_is(cx: &mut TestAppContext) {
    let near = rows_built(cx, 80, 20);
    assert!(near.0 > 0, "the move drew the page");
    for (n, away) in [(80, 60), (600, 20), (600, 500)] {
        let far = rows_built(cx, n, away);
        // a row or two either way, as the held gap falls on or off the screen
        assert!(
            far.0 <= near.0 + 6 && far.1 <= near.1 + 6,
            "{n} paragraphs, scrolled to {away}: {far:?} rows against {near:?} near"
        );
    }
}
