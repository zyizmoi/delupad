//! Where a held run lands. The pointer is read in the note without the run, so a place
//! answers to the pointer alone, however it got there. Library data is temporary.

use super::{Held, draw, draw_frames, open_files, open_with_text};
use crate::app::Workspace;
use crate::design::motion;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::model::BlockKind;
use delu_doc::model::BlockId;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};

const SIZE: (f32, f32) = (1000., 1600.);

const NOTE: &str = "# Places\n\n## The first part\n\nWhen an adult says they cannot draw, they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses, and everybody else went off to be good at something else.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits, measuring one thing against another and looking at the gap instead of the object.\n\nI am my own small experiment.\n\n- the first item of the list\n- the second item of the list\n- the third item of the list\n\n## The second part\n\nOn the first day I could not draw a mug. Twelve weeks on I can draw a mug, a hand on a bad day and most of a bicycle. Nothing about my eyes changed. I just looked for longer.\n\n| Day | Drawing |\n| --- | --- |\n| 1 | a mug |\n| 2 | a hand |\n\nCan anyone really learn to draw?\n\nI think anyone can, and these are the last words.\n";

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, NOTE);
    draw(cx, &ws, SIZE);
    (ws, cx)
}

/// The note's rows in order: every paragraph, and the table as one, with where they are.
fn rows(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(BlockId, Bounds<Pixels>, bool)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let bounds = e.block_bounds.borrow();
        let mut out: Vec<(BlockId, Bounds<Pixels>, bool)> = Vec::new();
        for u in e.core.units() {
            let id = u.scope.unwrap_or(u.id);
            if id == TITLE || out.last().is_some_and(|r| r.0 == id) {
                continue;
            }
            let table = matches!(e.core.kind_of(id), Some(BlockKind::Table(_)));
            out.push((id, *bounds.get(&id).expect("every row is painted"), table));
        }
        out
    })
}

fn texts(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .iter()
            .filter(|u| u.text && u.id != TITLE)
            .filter_map(|u| e.core.text_of(u.id).map(|t| t.text.clone()))
            .collect()
    })
}

/// The paragraph that starts with `words`, and its length.
fn paragraph(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str) -> (BlockId, usize) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .iter()
            .find_map(|u| {
                let t = e.core.text_of(u.id)?;
                t.text.starts_with(words).then(|| (u.id, t.len()))
            })
            .expect("the paragraph")
    })
}

fn at(ws: &Entity<Workspace>, cx: &mut VisualTestContext, pos: Pos) -> Point<Pixels> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&pos.block).expect("the paragraph was laid out");
        l.position_for(pos.offset) + point(px(1.), l.line_height / 2.)
    })
}

fn target(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Pos> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .text_drag_target_debug()
    })
}

fn move_to(ws: &Entity<Workspace>, cx: &mut VisualTestContext, p: Point<Pixels>) {
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    draw(cx, ws, SIZE);
}

/// Selects `run`, presses `press` and walks the pointer through `way`: the place the drag
/// ends on. The drag is then given up, so the note is as it was.
fn walk(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    run: (Pos, Pos),
    press: Point<Pixels>,
    way: &[Point<Pixels>],
) -> Option<Pos> {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: run.0,
                head: run.1,
            };
            cx.notify();
        });
    });
    draw(cx, ws, SIZE);
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    draw(cx, ws, SIZE);
    for &p in way {
        move_to(ws, cx, p);
    }
    let place = target(ws, cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
    draw(cx, ws, SIZE);
    place
}

/// Four ways of coming to `p`: a jump, from above, from below, and a small wobble.
fn ways(p: Point<Pixels>, top: Pixels, bottom: Pixels) -> [Vec<Point<Pixels>>; 4] {
    let from = |start: Pixels| {
        (0..=5)
            .map(|i| point(p.x, start + (p.y - start) * (i as f32 / 5.)))
            .collect::<Vec<_>>()
    };
    [
        vec![p],
        from(top),
        from(bottom),
        vec![p, p + point(px(3.), px(4.)), p - point(px(2.), px(5.)), p],
    ]
}

/// Paragraphs go between paragraphs, at the boundary nearest where their top would be,
/// and every way of coming to a pointer place gives that same place.
#[gpui::test]
fn paragraphs_land_on_the_nearest_boundary_however_the_pointer_came(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let (a, _) = paragraph(&ws, cx, "Nobody is born");
    let (b, b_len) = paragraph(&ws, cx, "I am my own");
    let run = (Pos::new(a, 0), Pos::new(b, b_len));
    let all = rows(&ws, cx);
    let first = all.iter().position(|r| r.0 == a).expect("the run");
    let after = all.iter().position(|r| r.0 == b).expect("the run") + 1;
    // The note without the run: what follows it closes up.
    let gone = all[after].1.top() - all[first].1.top();
    let closed: Vec<(BlockId, Pixels, Pixels, bool)> = all
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < first || *i >= after)
        .map(|(i, (id, r, table))| {
            let up = if i >= after { gone } else { px(0.) };
            (*id, r.top() - up, r.bottom() - up, *table)
        })
        .collect();
    let lens: std::collections::HashMap<BlockId, usize> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        closed.iter().map(|r| (r.0, e.core.len_of(r.0))).collect()
    });
    // Picked up on the second paragraph of the run.
    let press = at(&ws, cx, Pos::new(b, 2));
    let grab = press.y - all[first].1.top();
    let home = all[first].1.top();
    let (top, bottom) = (all[0].1.top(), all[all.len() - 1].1.bottom() + px(60.));

    let mut y = top + px(3.);
    let mut tried = 0;
    while y < bottom {
        let p = point(press.x, y);
        y += px(47.);
        let last = closed[closed.len() - 1];
        let want = if (p - press).magnitude() <= 8. {
            None
        } else if p.y > last.2 {
            Some((Pos::new(last.0, lens[&last.0]), last.2))
        } else {
            // Over the table too: before it, or before what follows it.
            let above = closed.iter().map(|r| (Pos::new(r.0, 0), r.1));
            above
                .chain([(Pos::new(last.0, lens[&last.0]), last.2)])
                .min_by(|x, y| {
                    let near = |c: &(Pos, Pixels)| f32::from(c.1 - (p.y - grab)).abs();
                    near(x).total_cmp(&near(y))
                })
        };
        // The run's own boundary is home: nothing moves.
        let want = want
            .filter(|(_, y)| (*y - home).abs() > px(0.5))
            .map(|(pos, _)| pos);
        for (n, way) in ways(p, top, bottom).iter().enumerate() {
            assert_eq!(
                walk(&ws, cx, run, press, way),
                want,
                "pointer {p:?}, way {n}"
            );
        }
        tried += 1;
    }
    assert!(tried > 8, "too few places: {tried}");
    motion::set_test_level(None);
}

/// A run over several paragraphs, started and ended inside one, cuts no other paragraph
/// wherever it is dropped, and what is held is what drops.
#[gpui::test]
fn a_dropped_run_of_paragraphs_cuts_no_other_paragraph(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let (a, a_len) = paragraph(&ws, cx, "When an adult");
    let (b, b_len) = paragraph(&ws, cx, "Nobody is born");
    let before = texts(&ws, cx);
    let all = rows(&ws, cx);
    let press = at(&ws, cx, Pos::new(b, 3));
    // A small move from the press leaves a run that starts inside a paragraph where it is.
    let run = (Pos::new(a, a_len / 2), Pos::new(b, b_len / 2));
    for by in [point(px(30.), px(0.)), point(px(12.), px(6.))] {
        assert_eq!(walk(&ws, cx, run, press, &[press + by]), None, "{by:?}");
    }
    let mut moved = 0;
    for step in 0..14 {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.core.sel = Selection {
                    anchor: Pos::new(a, a_len / 2),
                    head: Pos::new(b, b_len / 2),
                };
                cx.notify();
            });
        });
        draw(cx, &ws, SIZE);
        let y =
            all[0].1.top() + (all[all.len() - 1].1.bottom() - all[0].1.top()) * (step as f32 / 13.);
        let p = point(press.x, y);
        cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
        draw(cx, &ws, SIZE);
        move_to(&ws, cx, p);
        let place = target(&ws, cx);
        cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
        draw(cx, &ws, SIZE);
        let after = texts(&ws, cx);
        if let Some(place) = place {
            moved += 1;
            for (i, text) in before.iter().enumerate() {
                if text.starts_with("When an adult") || text.starts_with("Nobody is born") {
                    continue;
                }
                assert!(
                    after.contains(text),
                    "step {step}, {place:?}: {i} was cut: {after:?}"
                );
            }
            cx.simulate_keystrokes("cmd-z");
            draw(cx, &ws, SIZE);
        }
        assert_eq!(texts(&ws, cx), before, "step {step}: one undo at most");
    }
    assert!(moved > 4, "too few drops: {moved}");
    motion::set_test_level(None);
}

/// A window the long note does not fit.
const SHORT: (f32, f32) = (1000., 700.);

/// A note longer than the window, with one paragraph of many lines in the middle.
fn long_note() -> String {
    let long = "Look at the gap instead of the object, and then look again. ".repeat(12);
    let mut note = String::from("# Long\n\n");
    for i in 0..60 {
        if i == 40 {
            note.push_str(&format!("Walk slowly. {long}\n\n"));
        }
        note.push_str(&format!("P{i:02} alpha beta gamma.\n\n"));
    }
    note
}

fn painted(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: BlockId,
) -> Option<Bounds<Pixels>> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.block_bounds.borrow().get(&id).copied()
    })
}

/// The page's place in the window, and how far down the note it is.
fn page(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (Bounds<Pixels>, Pixels) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        (e.page.viewport_bounds(), e.page.scroll_top_px())
    })
}

fn scroll_by(ws: &Entity<Workspace>, cx: &mut VisualTestContext, by: Pixels) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(by);
            cx.notify();
        });
    });
    draw(cx, ws, SHORT);
}

/// Scrolls until the paragraph's top is `hidden` above the page's.
fn put_at_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: BlockId, hidden: f32) {
    // The list stops at rows it has not measured yet: go up until it is at the top.
    for _ in 0..8 {
        scroll_by(ws, cx, px(-100_000.));
        if page(ws, cx).1 <= px(0.) {
            break;
        }
    }
    for _ in 0..40 {
        let (view, _) = page(ws, cx);
        let by = match painted(ws, cx, id) {
            Some(b) => b.top() - view.top() + px(hidden),
            None => view.size.height / 2.,
        };
        if by.abs() < px(0.5) {
            return;
        }
        scroll_by(ws, cx, by);
    }
    panic!("the paragraph did not reach the top of the page");
}

/// Selects the paragraphs `from` to `to` and presses in `on`: the press.
fn pick(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    (from, to): (BlockId, BlockId),
    on: BlockId,
) -> Point<Pixels> {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(from, 0),
                head: Pos::new(to, e.core.len_of(to)),
            };
            cx.notify();
        });
    });
    draw(cx, ws, SHORT);
    let press = at(ws, cx, Pos::new(on, 3));
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    draw(cx, ws, SHORT);
    press
}

fn hold_at(ws: &Entity<Workspace>, cx: &mut VisualTestContext, p: Point<Pixels>) {
    cx.simulate_mouse_move(p, Some(MouseButton::Left), Modifiers::none());
    draw(cx, ws, SHORT);
}

/// Releases at `p`, asserts that none of `watched` moved, and takes the move back.
fn drop_without_moving(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p: Point<Pixels>,
    watched: &[BlockId],
) {
    let tops = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        watched
            .iter()
            .map(|id| painted(ws, cx, *id).map(|b| b.top()))
            .collect::<Vec<_>>()
    };
    let held = tops(ws, cx);
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    draw(cx, ws, SHORT);
    assert_eq!(tops(ws, cx), held, "the drop moved the page");
    cx.simulate_keystrokes("cmd-z");
    draw(cx, ws, SHORT);
}

/// Near the top edge and near the bottom, with the first row whole, partly hidden or long,
/// the held paragraphs are on the page and under the pointer, and stay there when dropped.
/// The first test below missed this: its note fits its window, so the row at the page's top
/// was the title, always before the run, and no row was ever put in above it.
#[gpui::test]
fn held_paragraphs_are_on_the_page_near_its_edges(cx: &mut TestAppContext) {
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, SHORT);
    let mut p = |words| paragraph(&ws, cx, words).0;
    let (p10, p11, p12) = (p("P10"), p("P11"), p("P12"));
    let (p16, p17, long) = (p("P16"), p("P17"), p("Walk slowly"));
    let (p42, p43) = (p("P42"), p("P43"));
    // A row's height with the gap above it.
    let row = px(64.);

    for (first, hidden, run) in [
        (p10, 0., (p16, p17)),
        (p10, 12., (p16, p17)),
        (long, 150., (p42, p43)),
    ] {
        for on in [run.0, run.1] {
            put_at_top(&ws, cx, first, hidden);
            let (view, _) = page(&ws, cx);
            if first == long {
                let height = painted(&ws, cx, long).expect("the long row").size.height;
                assert!(height > px(300.), "not a long row: {height:?}");
            }
            let press = pick(&ws, cx, run, on);
            // Outside the zone that scrolls the page.
            let p = point(press.x, view.top() + px(22.));
            hold_at(&ws, cx, p);
            assert_eq!(target(&ws, cx), Some(Pos::new(first, 0)), "{hidden}");
            let top = painted(&ws, cx, run.0).expect("the run is painted").top();
            let bottom = painted(&ws, cx, run.1)
                .expect("the run is painted")
                .bottom();
            assert!(
                top >= view.top() - px(0.5) && bottom <= view.bottom(),
                "{hidden}: held {top:?} to {bottom:?} is off the page {view:?}"
            );
            assert!(
                top <= p.y && p.y <= bottom,
                "{hidden}: held {top:?} to {bottom:?} is not under {p:?}"
            );
            let pushed = painted(&ws, cx, first)
                .expect("the row under the run")
                .top();
            assert!(pushed >= bottom, "{hidden}: the row did not move down");
            drop_without_moving(&ws, cx, p, &[run.0, run.1, first]);
        }
    }

    // The place passes the first row on the page, down and back: the run and the row
    // trade places, and the page's top stays.
    for hidden in [0., 12.] {
        put_at_top(&ws, cx, p10, hidden);
        let (view, _) = page(&ws, cx);
        let press = pick(&ws, cx, (p16, p17), p16);
        let above = point(press.x, view.top() + px(22.));
        let below = point(press.x, view.top() + px(72.));
        hold_at(&ws, cx, above);
        let under = page(&ws, cx).1;
        for (p, place, first_row) in [(below, p11, p10), (above, p10, p16)] {
            hold_at(&ws, cx, p);
            assert_eq!(target(&ws, cx), Some(Pos::new(place, 0)), "{hidden}");
            assert_eq!(page(&ws, cx).1, under, "{hidden}: the page jumped");
            let top = painted(&ws, cx, first_row).expect("the first row").top();
            assert!((top - view.top()).abs() < px(1.), "{hidden}: {top:?}");
        }
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(above, MouseButton::Left, Modifiers::none());
        draw(cx, &ws, SHORT);
    }

    // Near the bottom edge of a note that goes on below it.
    for on in [p11, p12] {
        put_at_top(&ws, cx, p10, 0.);
        let (view, _) = page(&ws, cx);
        let press = pick(&ws, cx, (p11, p12), on);
        let p = point(press.x, view.bottom() - px(22.));
        hold_at(&ws, cx, p);
        assert!(target(&ws, cx).is_some(), "no place near the bottom");
        let picked = painted(&ws, cx, on).expect("the picked line");
        assert!(
            picked.top() >= view.top() && picked.top() < view.bottom(),
            "the picked line {picked:?} is off the page {view:?}"
        );
        assert!(
            picked.top() - row <= p.y && p.y <= picked.bottom() + row,
            "the picked line {picked:?} is not at {p:?}"
        );
        drop_without_moving(&ws, cx, p, &[p10, p11, p12]);
    }
    motion::set_test_level(None);
}

/// The pointer rests at an edge and the page scrolls under it: at every frame the held run is
/// on the page. A place lost and found again after scrolling moves nothing that is read.
#[gpui::test]
fn held_paragraphs_stay_on_the_page_while_it_scrolls(cx: &mut TestAppContext) {
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, SHORT);
    let ids: Vec<BlockId> = (0..60)
        .map(|i| paragraph(&ws, cx, &format!("P{i:02}")).0)
        .collect();
    let (p10, p16, p17) = (ids[10], ids[16], ids[17]);
    let row = px(64.);

    for up in [true, false] {
        put_at_top(&ws, cx, p10, 0.);
        let (view, from) = page(&ws, cx);
        let press = pick(&ws, cx, (p16, p17), p16);
        let y = if up {
            view.top() + px(5.)
        } else {
            view.bottom() - px(12.)
        };
        let p = point(press.x, y);
        hold_at(&ws, cx, p);
        // About 19px a frame: enough to scroll several rows, short of the title.
        for frame in 0..20 {
            draw(cx, &ws, SHORT);
            let a = painted(&ws, cx, p16).expect("the run is painted");
            let b = painted(&ws, cx, p17).expect("the run is painted");
            assert!(
                a.top() >= view.top() - px(0.5) && a.top() < view.bottom(),
                "frame {frame}, up {up}: the run at {a:?} is off the page {view:?}"
            );
            assert!(
                a.top() - row <= p.y && p.y <= b.bottom() + row,
                "frame {frame}, up {up}: the run at {a:?} is not at {p:?}"
            );
        }
        let now = page(&ws, cx).1;
        assert!(
            if up { now < from } else { now > from },
            "up {up}: the page did not scroll: {from:?} to {now:?}"
        );
        if !up {
            // The run's own place is above the page by now. Outside the page there is no
            // place, and coming back gives one: neither moves the rows above it.
            let p = point(press.x, view.bottom() - px(120.));
            hold_at(&ws, cx, p);
            let (view, _) = page(&ws, cx);
            let seen = *ids
                .iter()
                .find(|id| painted(&ws, cx, **id).is_some_and(|b| b.top() >= view.top()))
                .expect("a row on the page");
            let top = painted(&ws, cx, seen).map(|b| b.top());
            hold_at(&ws, cx, point(view.left() - px(2.), p.y));
            assert_eq!(target(&ws, cx), None);
            assert_eq!(painted(&ws, cx, seen).map(|b| b.top()), top, "off the page");
            hold_at(&ws, cx, p);
            assert!(target(&ws, cx).is_some());
            assert_eq!(
                painted(&ws, cx, seen).map(|b| b.top()),
                top,
                "back on the text"
            );
            drop_without_moving(&ws, cx, p, &[seen, p16, p17]);
        } else {
            drop_without_moving(&ws, cx, p, &[p16, p17]);
        }
    }
    motion::set_test_level(None);
}

/// The case in the report: two whole paragraphs dragged down. Held near a boundary, they
/// are under the pointer, not a line above it.
#[gpui::test]
fn held_paragraphs_are_under_the_pointer(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let (a, _) = paragraph(&ws, cx, "When an adult");
    let (b, b_len) = paragraph(&ws, cx, "Nobody is born");
    let (c, _) = paragraph(&ws, cx, "The second part");
    let all = rows(&ws, cx);
    let row = |id: BlockId| all.iter().find(|r| r.0 == id).expect("a row").1;
    let gone = paragraph(&ws, cx, "I am my own");
    let gone = row(gone.0).top() - row(a).top();
    let press = at(&ws, cx, Pos::new(b, 3));
    // Where the top of the run is at that heading's top in the note without it.
    let p = point(press.x, row(c).top() - gone + (press.y - row(a).top()));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(b, b_len),
            };
            cx.notify();
        });
    });
    draw(cx, &ws, SIZE);
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    draw(cx, &ws, SIZE);
    move_to(&ws, cx, p);
    assert_eq!(target(&ws, cx), Some(Pos::new(c, 0)));
    let held = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let bounds = e.block_bounds.borrow();
        (bounds[&a].top(), bounds[&b].bottom())
    });
    assert!(
        held.0 <= p.y && p.y <= held.1,
        "held {held:?} is not under the pointer {p:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
    motion::set_test_level(None);
}

/// A run inside one paragraph lands on the pointer's line, the same place from every way,
/// and the press is home.
#[gpui::test]
fn words_land_in_the_same_place_however_the_pointer_came(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let (a, _) = paragraph(&ws, cx, "Nobody is born");
    let run = (Pos::new(a, 0), Pos::new(a, "Nobody is".len()));
    let press = at(&ws, cx, Pos::new(a, 2));
    let all = rows(&ws, cx);
    let (top, bottom) = (all[0].1.top(), all[all.len() - 1].1.bottom() + px(60.));
    assert_eq!(
        walk(
            &ws,
            cx,
            run,
            press,
            &[press + point(px(60.), px(90.)), press]
        ),
        None
    );

    let mut y = top + px(5.);
    let mut placed = 0;
    while y < bottom {
        for x in [press.x + px(90.), press.x + px(380.)] {
            let p = point(x, y);
            let [jump, above, below, wobble] = ways(p, top, bottom);
            let want = walk(&ws, cx, run, press, &jump);
            placed += usize::from(want.is_some_and(|w| w.block != a));
            for (n, way) in [above, below, wobble].iter().enumerate() {
                assert_eq!(
                    walk(&ws, cx, run, press, way),
                    want,
                    "pointer {p:?}, way {n}"
                );
            }
        }
        y += px(61.);
    }
    assert!(placed > 6, "too few places in other paragraphs: {placed}");
    motion::set_test_level(None);
}

/// One block of each kind a run of paragraphs cannot go into.
const BLOCKS: [(&str, &str); 4] = [
    (
        "table",
        "| Day | Drawing |\n| --- | --- |\n| 1 | a mug |\n| 2 | a hand |\n| 3 | a bicycle |\n| 4 | a chair |",
    ),
    (
        "code",
        "```rust\nfn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\n```",
    ),
    (
        "diagram",
        "```mermaid\nflowchart TD\n  A[Start] --> B[Look]\n  B --> C[Draw]\n```",
    ),
    ("picture", "![a mug](mug.png)"),
];

/// Columns take paragraphs, so a run goes into them.
const COLUMNS: &str = "> [!columns]\n> > [!column]\n> > Left one here.\n> >\n> > Left two here.\n>\n> > [!column]\n> > Right one here.";

fn block_note(block: &str) -> String {
    let p = |i: usize| format!("P{i} alpha beta gamma.\n\n");
    let before: String = (1..=4).map(p).collect();
    let after: String = (5..=8).map(p).collect();
    format!("# Blocks\n\n{before}{block}\n\n{after}")
}

/// Every block of the note's rows in order, by id.
fn order(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<BlockId> {
    rows(ws, cx).iter().map(|r| r.0).collect()
}

/// No copy of the run is drawn over the page.
fn no_copy(ws: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str) {
    let copy = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.text_drag_floating_bounds_debug()
    });
    assert_eq!(copy, None, "{what}: a floating copy covers the words");
    assert!(cx.debug_bounds("text-drag-carry").is_none(), "{what}");
}

/// Beside every block a run of paragraphs cannot go into, from above and from below, it has
/// a place at every height: the block's nearer edge. A still pointer keeps it, no copy
/// floats over the page, and the drop puts the run there.
#[gpui::test]
fn a_run_of_paragraphs_goes_before_or_after_every_block(cx: &mut TestAppContext) {
    motion::set_test_level(Some(motion::Level::Off));
    let (kind_names, notes): (Vec<_>, Vec<_>) = BLOCKS
        .iter()
        .map(|(kind, block)| (*kind, (kind.to_string(), block_note(block))))
        .unzip();
    let (ws, cx) = open_files(cx, &notes);
    for kind in kind_names {
        ws.update_in(cx, |w, window, cx| {
            let entry = w.store.list().into_iter().find(|e| e.title == kind);
            w.open(&entry.expect("the note").id, window, cx);
        });
        draw(cx, &ws, SIZE);
        let p: Vec<BlockId> = [1, 2, 4, 5, 7, 8]
            .iter()
            .map(|i| paragraph(&ws, cx, &format!("P{i}")).0)
            .collect();
        let (p1, p2, p4, p5, p7, p8) = (p[0], p[1], p[2], p[3], p[4], p[5]);
        for (run, from_above) in [((p1, p2), true), ((p7, p8), false)] {
            let what = format!("{kind}, from above {from_above}");
            let all = rows(&ws, cx);
            let at_row = |id: BlockId| all.iter().position(|r| r.0 == id).expect("a row");
            let block = all[at_row(p4) + 1];
            // The note without the run: what follows it closes up.
            let gone = if from_above {
                all[at_row(run.1) + 1].1.top() - all[at_row(run.0)].1.top()
            } else {
                px(0.)
            };
            let top = block.1.top() - gone;
            let next = all[at_row(p5)].1.top() - gone;
            let press = at(&ws, cx, Pos::new(run.0, 3));
            let grab = press.y - all[at_row(run.0)].1.top();
            ws.update(cx, |w, cx| {
                let ed = w.editor.clone().expect("the note is open");
                ed.update(cx, |e, cx| {
                    e.core.sel = Selection {
                        anchor: Pos::new(run.0, 0),
                        head: Pos::new(run.1, e.core.len_of(run.1)),
                    };
                    cx.notify();
                });
            });
            draw(cx, &ws, SIZE);
            cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
            draw(cx, &ws, SIZE);
            // Down the block and back: before it in its upper part, else after it.
            let count = 24;
            let steps: Vec<usize> = (1..count).chain((1..count).rev()).collect();
            for step in steps {
                let aim = top + (block.1.bottom() - block.1.top()) * (step as f32 / count as f32);
                if (aim - (top + next) / 2.).abs() < px(1.) {
                    continue;
                }
                let p = point(press.x, aim + grab);
                let want = if aim < (top + next) / 2. {
                    Pos::new(block.0, 0)
                } else {
                    Pos::new(p5, 0)
                };
                move_to(&ws, cx, p);
                for still in 0..3 {
                    assert_eq!(
                        target(&ws, cx),
                        Some(want),
                        "{what}, {aim:?}, frame {still}"
                    );
                    no_copy(&ws, cx, &what);
                    draw(cx, &ws, SIZE);
                }
            }
            cx.simulate_keystrokes("escape");
            cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
            draw(cx, &ws, SIZE);
            // The drop, at each edge.
            for (share, after) in [(0.2, false), (0.95, true)] {
                let aim = top + (block.1.bottom() - block.1.top()) * share;
                let p = point(press.x, aim + grab);
                cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
                draw(cx, &ws, SIZE);
                move_to(&ws, cx, p);
                cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
                draw(cx, &ws, SIZE);
                let now = order(&ws, cx);
                let b = now.iter().position(|id| *id == block.0).expect("the block");
                let got = if after {
                    [now[b + 1], now[b + 2]]
                } else {
                    [now[b - 2], now[b - 1]]
                };
                assert_eq!(got, [run.0, run.1], "{what}, after {after}: {now:?}");
                cx.simulate_keystrokes("cmd-z");
                draw(cx, &ws, SIZE);
                assert_eq!(order(&ws, cx).len(), all.len(), "{what}: one undo");
            }
        }
    }
    motion::set_test_level(None);
}

/// Columns take paragraphs: every height beside them has a place, in document order going
/// down, the same while the pointer rests, and no copy floats.
#[gpui::test]
fn a_run_of_paragraphs_goes_into_columns_from_above_and_below(cx: &mut TestAppContext) {
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &block_note(COLUMNS));
    draw(cx, &ws, SIZE);
    let p: Vec<BlockId> = [1, 2, 4, 5, 7, 8]
        .iter()
        .map(|i| paragraph(&ws, cx, &format!("P{i}")).0)
        .collect();
    let left = paragraph(&ws, cx, "Left one").0;
    for run in [(p[0], p[1]), (p[4], p[5])] {
        let all = rows(&ws, cx);
        let at_row = |id: BlockId| all.iter().position(|r| r.0 == id).expect("a row");
        let press = at(&ws, cx, Pos::new(run.0, 3));
        let (from, to) = (all[at_row(p[2])].1.top(), all[at_row(p[3])].1.bottom());
        let x = at(&ws, cx, Pos::new(left, 3)).x;
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.core.sel = Selection {
                    anchor: Pos::new(run.0, 0),
                    head: Pos::new(run.1, e.core.len_of(run.1)),
                };
                cx.notify();
            });
        });
        draw(cx, &ws, SIZE);
        cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
        draw(cx, &ws, SIZE);
        let units: Vec<BlockId> = order(&ws, cx);
        let index = |pos: Pos| {
            let i = units.iter().position(|id| *id == pos.block).expect("a row");
            i * 2 + usize::from(pos.offset > 0)
        };
        // Rows after the run stand a run's height higher in the note without it.
        let gone = if at_row(run.0) < at_row(p[2]) {
            all[at_row(run.1) + 1].1.top() - all[at_row(run.0)].1.top()
        } else {
            px(0.)
        };
        let grab = press.y - all[at_row(run.0)].1.top();
        let (mut y, end) = (from - gone + grab, to - gone + grab);
        let (mut last, mut seen) = (0, std::collections::HashSet::new());
        while y < end {
            move_to(&ws, cx, point(x, y));
            let place = target(&ws, cx);
            no_copy(&ws, cx, "columns");
            draw(cx, &ws, SIZE);
            assert_eq!(target(&ws, cx), place, "a still pointer at {y:?}");
            if let Some(place) = place {
                assert!(index(place) >= last, "{y:?}: the place went back");
                last = index(place);
                seen.insert((place.block, place.offset));
            }
            y += px(7.);
        }
        assert!(seen.len() >= 3, "too few places: {seen:?}");
        cx.simulate_keystrokes("escape");
        cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
        draw(cx, &ws, SIZE);
    }
    motion::set_test_level(None);
}

/// A note longer than the window, its paragraphs wrapped over two lines so that some are cut
/// by the page's edge, with every kind of block in it, close together: the further a run is
/// dragged, the more the held picture costs to draw.
fn wrapped_note() -> String {
    let long = "Look at the gap instead of the object, and then look again. ".repeat(2);
    let mut note = String::from("# Wrapped\n\n");
    let mut kinds = BLOCKS.iter().map(|b| b.1).chain([COLUMNS]);
    for i in 0..30 {
        note.push_str(&format!("P{i:02} {long}\n\n"));
        if i >= 4
            && i % 3 == 1
            && let Some(block) = kinds.next()
        {
            note.push_str(block);
            note.push_str("\n\n");
        }
    }
    note
}

/// The paragraphs, but for those in `moving`, with a word drawn away from where the
/// paragraph's own layout has it.
fn astray(ws: &Entity<Workspace>, cx: &mut VisualTestContext, moving: &[BlockId]) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let off = |by: Point<Pixels>| by.x.abs() > px(0.5) || by.y.abs() > px(0.5);
        e.core
            .units()
            .iter()
            .filter(|u| u.text && u.id != TITLE && !moving.contains(&u.id))
            .filter(|u| {
                e.text_drag_preview_units_debug(u.id)
                    .iter()
                    .any(|w| off(w.1))
                    || e.text_drag_flow_glyphs_debug(u.id)
                        .iter()
                        .any(|g| off(g.by))
            })
            .filter_map(|u| {
                e.core
                    .text_of(u.id)
                    .map(|t| t.text.chars().take(3).collect())
            })
            .collect()
    })
}

/// A held drag with the pointer resting at an edge scrolls rows into view. A row that only
/// moved because the page scrolled does not glide: no word is drawn outside its own place,
/// whether it is one of several paragraphs held or a few words of one.
#[gpui::test]
fn no_word_glides_for_being_scrolled_into_view(cx: &mut TestAppContext) {
    let held = Held::new().level(motion::Level::Playful);
    let (ws, cx) = open_with_text(cx, &wrapped_note());
    // After the note opens: a fresh test state turns the glides off.
    let _held = held.reflow();
    draw(cx, &ws, SHORT);
    let ids: Vec<BlockId> = (0..30)
        .map(|i| paragraph(&ws, cx, &format!("P{i:02}")).0)
        .collect();
    for words in [false, true] {
        for down in [true, false] {
            let what = format!("words {words}, down {down}");
            // Downwards the run is picked from the top of the page, upwards from below.
            let first = if down { 2 } else { 22 };
            put_at_top(&ws, cx, ids[first], 0.);
            let (view, from) = page(&ws, cx);
            let press = if words {
                ws.update(cx, |w, cx| {
                    let ed = w.editor.clone().expect("the note is open");
                    ed.update(cx, |e, cx| {
                        e.core.sel = Selection {
                            anchor: Pos::new(ids[first], 4),
                            head: Pos::new(ids[first], 16),
                        };
                        cx.notify();
                    });
                });
                draw(cx, &ws, SHORT);
                let press = at(&ws, cx, Pos::new(ids[first], 6));
                cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
                draw(cx, &ws, SHORT);
                press
            } else {
                pick(&ws, cx, (ids[first], ids[first + 1]), ids[first])
            };
            let y = if down {
                view.bottom() - px(12.)
            } else {
                view.top() + px(8.)
            };
            hold_at(&ws, cx, point(press.x, y));
            let widths = |cx: &mut VisualTestContext| {
                [ids[first], ids[first + 1]].map(|id| painted(&ws, cx, id).map(|b| b.size.width))
            };
            let (mut last, mut rewrapped) = (widths(cx), 0);
            // Far enough to bring every kind of block onto the page.
            for frame in 0..70 {
                // The longest step the scroll takes in one frame.
                crate::clock::advance(std::time::Duration::from_millis(34));
                draw_frames(cx, &ws, SHORT, 1);
                // Words going into a paragraph move its own words, and leaving their
                // source closes that one up: those two glide.
                // So do several paragraphs going into or out of a column: they wrap to its
                // width, and that glide lasts a few frames.
                let now = widths(cx);
                if now != last {
                    (last, rewrapped) = (now, 8);
                }
                let moving: Vec<BlockId> = if words {
                    target(&ws, cx)
                        .map(|t| t.block)
                        .into_iter()
                        .chain([ids[first]])
                        .collect()
                } else if rewrapped > 0 {
                    rewrapped -= 1;
                    vec![ids[first], ids[first + 1]]
                } else {
                    Vec::new()
                };
                let found = astray(&ws, cx, &moving);
                // A paragraph the words have just left is still closing up.
                let left = usize::from(words);
                assert!(
                    found.len() <= left,
                    "{what}, frame {frame}: words glide in {found:?}"
                );
                if !words {
                    no_copy(&ws, cx, &what);
                }
            }
            let now = page(&ws, cx).1;
            assert!(
                if down {
                    now > from + px(1200.)
                } else {
                    now < from - px(1200.)
                },
                "{what}: the page did not scroll: {from:?} to {now:?}"
            );
            cx.simulate_keystrokes("escape");
            cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::none());
            draw(cx, &ws, SHORT);
        }
    }
}
