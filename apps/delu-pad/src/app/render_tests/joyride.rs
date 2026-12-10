//! The joyride tour (docs/plans/joyride.md): card bounds at desktop widths,
//! anchor clearance, deck walking, and the borrowed selection.

use super::{draw, open_with_note};
use crate::joyride::Stop;
use gpui::px;
use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext};
fn hits(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && a.origin.x + a.size.width > b.origin.x
        && a.origin.y < b.origin.y + b.size.height
        && a.origin.y + a.size.height > b.origin.y
}

fn card(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("joyride-card")
        .expect("the tour card is drawn")
}

fn advance(cx: &mut VisualTestContext, ws: &gpui::Entity<crate::app::Workspace>, n: usize) {
    ws.update(cx, |w, cx| {
        for _ in 0..n {
            w.joyride_next(cx);
        }
    });
}

fn current(cx: &mut VisualTestContext, ws: &gpui::Entity<crate::app::Workspace>) -> Option<Stop> {
    ws.read_with(cx, |w, _| w.joyride.current())
}

#[gpui::test]
fn joyride_card_stays_inside_the_pane_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::First));
    let card = card(cx);
    let page = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        card.origin.x >= px0() && card.origin.y >= px(44.),
        "clear of the window edge and the top bar: {card:?}"
    );
    assert!(
        card.origin.x + card.size.width <= px(1440.)
            && card.origin.y + card.size.height <= px(900.),
        "the card ends inside the window: {card:?}"
    );
    let centre = card.origin.x + card.size.width / 2.;
    assert!(
        centre > page.origin.x,
        "centred in the editor pane, right of the text column's start: {card:?} vs {page:?}"
    );
    assert!(
        cx.debug_bounds("joyride-back").is_none(),
        "no Back on the first card"
    );
    assert!(cx.debug_bounds("joyride-next").is_some());
}

fn px0() -> Pixels {
    gpui::px(0.)
}

#[gpui::test]
fn joyride_card_never_covers_its_anchor_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // First -> Editor -> Check me.
    advance(cx, &ws, 2);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    let check = cx.debug_bounds("reader-check").expect("Check me");
    assert!(!hits(card(cx), check), "the card must not cover Check me");
    // -> Selection -> Links.
    advance(cx, &ws, 2);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Links));
    let links = cx.debug_bounds("tb-conn").expect("Links");
    assert!(!hits(card(cx), links), "the card must not cover Links");
    // -> Search.
    advance(cx, &ws, 1);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Search));
    let search = cx
        .debug_bounds("dl-search")
        .expect("the sidebar search field");
    assert!(
        !hits(card(cx), search),
        "the card must not cover the search field"
    );
}

#[gpui::test]
fn joyride_card_never_covers_check_me_at_1024(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1024., 768.));
    advance(cx, &ws, 2);
    draw(cx, &ws, (1024., 768.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    let card = card(cx);
    assert!(
        card.origin.x >= px0() && card.origin.x + card.size.width <= px(1024.),
        "inside the pane at 1024: {card:?}"
    );
    let check = cx.debug_bounds("reader-check").expect("Check me");
    assert!(
        !hits(card, check),
        "the card must not cover Check me at 1024"
    );
}

#[gpui::test]
fn back_and_forward_walk_the_deck_snapshot(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // One note: no Graph stop, so the snapshot is 7 cards: first, editor,
    // Check me, selection, links, search, last.
    advance(cx, &ws, 1);
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    ws.update(cx, |w, cx| w.joyride_back(cx));
    assert_eq!(current(cx, &ws), Some(Stop::First));
    let (ix, len) = ws.read_with(cx, |w, _| w.joyride.step().expect("step"));
    assert_eq!((ix, len), (1, 7));
    advance(cx, &ws, 6);
    assert_eq!(current(cx, &ws), Some(Stop::Last));
    let (ix, len) = ws.read_with(cx, |w, _| w.joyride.step().expect("step"));
    assert_eq!((ix, len), (7, 7));
}

#[gpui::test]
fn skip_and_done_write_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.joyride_end(cx));
    assert!(crate::settings::prefs().joyride_seen, "Skip writes seen");
    assert_eq!(current(cx, &ws), None);

    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    advance(cx, &ws, 6);
    assert_eq!(current(cx, &ws), Some(Stop::Last));
    ws.update(cx, |w, cx| w.joyride_next(cx));
    assert!(crate::settings::prefs().joyride_seen, "Done writes seen");
    assert_eq!(current(cx, &ws), None);
}

#[gpui::test]
fn tour_restores_the_caret_it_borrowed(cx: &mut TestAppContext) {
    use delu_doc::editor::core::Pos;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    // Park the caret at the end of the first body block.
    let (block, at) = ed.read_with(cx, |e, _| {
        let units = e.core.units();
        let u = units.get(1).or_else(|| units.first()).expect("a block");
        let len = e.core.text_of(u.id).map_or(0, |t| t.text.len());
        (u.id, len)
    });
    ed.update(cx, |e, cx| {
        e.core.sel = delu_doc::editor::core::Selection::caret(Pos::new(block, at));
        cx.notify();
    });
    // First -> Editor -> Check me -> Selection: the tour borrows the caret.
    advance(cx, &ws, 3);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Selection));
    let borrowed = ed.read_with(cx, |e, _| e.core.sel);
    assert_ne!(
        borrowed.head.offset, at,
        "stop 3 selected the first sentence over the parked caret"
    );
    ws.update(cx, |w, cx| w.joyride_end(cx));
    let restored = ed.read_with(cx, |e, _| e.core.sel);
    assert_eq!(restored.anchor, Pos::new(block, at), "the caret comes back");
    assert_eq!(restored.head, Pos::new(block, at));
}
