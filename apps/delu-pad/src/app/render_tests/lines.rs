//! The lines page: a note with its connected notes beside it, opened, pointed at and left.

use super::{draw, draw_until_graph_built, open_files};
use crate::app::{View, Workspace};
use crate::nav_history::Dir;
use crate::store::EntryKey;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};

const DESK: (f32, f32) = (1360., 900.);
const PHONE: (f32, f32) = (390., 844.);

/// "Trees" is long and links to Shade and to more notes, Water links to it. Its page is open. On a
/// desktop the notes make a list longer than the pane; on a phone they are few and all are cards.
fn page(cx: &mut TestAppContext, size: (f32, f32)) -> (Entity<Workspace>, &mut VisualTestContext) {
    let more = if size == PHONE { 4 } else { 24 };
    let filler = "A street with trees is a street people stay on. ".repeat(12);
    let mut trees = format!("# Trees\n\n{filler}\n\nThey give [[Shade]] in July.\n");
    for i in 0..more {
        trees.push_str(&format!("\n{filler}\n\nSee [[Note {i}]] for more.\n"));
    }
    let mut files = vec![
        ("Trees".to_owned(), trees),
        (
            "Shade".to_owned(),
            "# Shade\n\nShade is cooler than sun.\n".to_owned(),
        ),
        (
            "Water".to_owned(),
            format!("# Water\n\n{filler}\n\nThe roots of [[Trees|a tree]] need it.\n"),
        ),
    ];
    files.extend((0..more).map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords.\n"))));
    let (ws, cx) = open_files(cx, &files);
    let key = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&key, cx));
    draw_until_graph_built(cx, &ws, size);
    draw(cx, &ws, size);
    (ws, cx)
}

fn key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.title == title);
        e.expect("listed").key()
    })
}

fn go(ws: &Entity<Workspace>, cx: &mut VisualTestContext, dir: Dir, size: (f32, f32)) {
    cx.update(|window, cx| ws.update(cx, |w, cx| w.go(dir, window, cx)));
    cx.run_until_parked();
    draw(cx, ws, size);
    draw(cx, ws, size);
}

fn scroll(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> f32 {
    ws.read_with(cx, |w, _| {
        w.lines.as_ref().map_or(0., |p| p.scroll.offset().y.into())
    })
}

/// A click on a note opens it, and Back returns to the page as far down as it was left.
#[gpui::test]
fn a_note_opens_from_the_page_and_back_returns_to_the_same_place(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, DESK);
    assert!(cx.debug_bounds("lines-held").is_some(), "the page is drawn");
    ws.update(cx, |w, cx| {
        let page = w.lines.as_ref().expect("the page");
        page.scroll.set_offset(gpui::point(px(0.), px(-120.)));
        cx.notify();
    });
    draw(cx, &ws, DESK);
    assert_eq!(scroll(&ws, cx), -120., "the page is long enough to scroll");

    let note = (0..26)
        .find_map(|i| {
            let name: &'static str = format!("lines-note-{i}").leak();
            cx.debug_bounds(name)
                .filter(|b| b.top() > px(120.) && b.bottom() < px(880.))
        })
        .expect("a note is in sight");
    cx.simulate_click(note.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let (view, open) = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    assert_eq!(view, View::Doc);
    assert_ne!(open.as_deref(), Some(key(&ws, cx, "Trees").id()));

    go(&ws, cx, Dir::Back, DESK);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);
    assert_eq!(scroll(&ws, cx), -120.);
}

/// A note opens with the words selected that its line ends at, not only at its top.
#[gpui::test]
fn a_note_opens_at_the_words_of_its_line(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, DESK);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let i = w.lines_index("Water").expect("beside it");
            let line = w.lines_first(i);
            w.lines_go(Some(i), line, window, cx);
        });
    });
    cx.run_until_parked();
    let (open, words) = ws.read_with(cx, |w, cx| {
        (
            w.current.clone(),
            selected(w.editor.as_ref().expect("open").read(cx)),
        )
    });
    assert_eq!(open.as_deref(), Some(key(&ws, cx, "Water").id()));
    assert_eq!(
        words, "\u{fffc}",
        "the link to the held note, one object in the text"
    );

    // plain words are selected as they are written
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("open");
        ed.update(cx, |e, cx| {
            assert!(e.select_words("The roots of", "", " a tree", cx));
            assert_eq!(selected(e), "The roots of");
        });
    });
}

fn selected(e: &crate::editor::view::Editor) -> String {
    let sel = e.core.sel;
    let text = e.core.text_of(sel.anchor.block).expect("a text block");
    let (a, b) = (sel.anchor.offset, sel.head.offset);
    text.text[a.min(b)..a.max(b)].to_owned()
}

/// Every kind has its switch. With all of them off the note stands alone, and says why.
#[gpui::test]
fn a_kind_can_be_switched_off_and_everything_brought_back(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, DESK);
    assert!(cx.debug_bounds("lines-kinds").is_some());
    assert!(cx.debug_bounds("lines-none").is_none());
    let links = crate::delu_graph::ui::scene::Filter::Links;
    ws.update(cx, |w, cx| w.lines_switch(Some(links), cx));
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("lines-none").is_some(), "nothing is left");
    ws.update(cx, |w, cx| w.lines_switch(None, cx));
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("lines-none").is_none());
}

/// On a phone the notes stand inside the held one, clear of each other and of the pane's edges.
#[gpui::test]
fn on_a_phone_the_notes_stand_under_the_words_they_belong_to(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, PHONE);
    let held = cx.debug_bounds("lines-held").expect("the held note");
    let notes: Vec<_> = (0..6)
        .filter_map(|i| {
            let name: &'static str = format!("lines-note-{i}").leak();
            cx.debug_bounds(name)
        })
        .collect();
    assert!(!notes.is_empty());
    for n in &notes {
        assert!(n.left() > held.left() && n.right() < held.right());
    }
    let mut tops: Vec<_> = notes.iter().map(|n| (n.top(), n.bottom())).collect();
    tops.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("a place"));
    assert!(tops.windows(2).all(|w| w[0].1 <= w[1].0));
    // the first tap shows its lines, the second opens it
    let at = notes[0].center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx, &ws, PHONE);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
}

/// The held note went while its page was open: the page says so, and nothing breaks.
#[gpui::test]
fn a_page_whose_note_is_gone_says_so(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, DESK);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let held = w.lines.as_ref().expect("the page").held.clone();
            w.delete_rows(&[held], window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("lines-held").is_none());
}

/// "Show in graph" picks the held note there and carries the switched kinds over; Back returns to
/// the page as far down as it was left.
#[gpui::test]
fn show_in_graph_carries_the_note_and_the_kinds_over(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Filter;
    let (ws, cx) = page(cx, DESK);
    // the Graph's own choice for a kind this note does not have
    ws.update(cx, |w, _| w.gx.mask &= !Filter::Tags.bit());
    ws.update(cx, |w, cx| {
        let page = w.lines.as_ref().expect("the page");
        page.scroll.set_offset(gpui::point(px(0.), px(-90.)));
        cx.notify();
    });
    draw(cx, &ws, DESK);
    let button = cx.debug_bounds("lines-graph").expect("the button");
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    let (view, picked, mask) = ws.read_with(cx, |w, _| (w.view, w.gx.selected.clone(), w.gx.mask));
    assert_eq!(view, View::Graph);
    assert_eq!(picked.as_deref(), Some("Trees.md"));
    assert_ne!(mask & Filter::Links.bit(), 0, "links were on");
    assert_eq!(
        mask & Filter::Tags.bit(),
        0,
        "the Graph's own choice stands"
    );

    go(&ws, cx, Dir::Back, DESK);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);
    assert_eq!(scroll(&ws, cx), -90.);
}

/// A note that agrees lives under Links in the Graph when the two are also linked. With Links off
/// here it is still on the page, so the Graph shows it too.
#[gpui::test]
fn a_note_seen_on_the_page_is_not_hidden_in_the_graph(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Filter;
    let files = [
        (
            "Trees",
            "---\nsupports:\n  - \"[[Shade]]\"\n---\n# Trees\n\nMore on [[Shade]] and [[Water]].\n",
        ),
        ("Shade", "# Shade\n\nCooler than sun.\n"),
        ("Water", "# Water\n\nWet.\n"),
    ]
    .map(|(n, t)| (n.to_owned(), t.to_owned()));
    let (ws, cx) = open_files(cx, &files);
    let key = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&key, cx));
    draw_until_graph_built(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    ws.update(cx, |w, cx| w.lines_switch(Some(Filter::Links), cx));
    draw(cx, &ws, DESK);
    ws.update(cx, |w, cx| {
        assert!(w.lines_index("Shade").is_some(), "it agrees");
        assert!(w.lines_index("Water").is_none(), "only linked");
        w.lines_in_graph(cx);
        assert_ne!(w.gx.mask & Filter::Links.bit(), 0);
    });
}

/// Delu found that two notes agree which nobody linked: their home in the Graph is Similar. With
/// Similar off there, the line seen on the page still shows.
#[gpui::test]
fn an_agreement_nobody_linked_keeps_its_line_in_the_graph(cx: &mut TestAppContext) {
    use super::cards::{HERE, THERE, unanswered};
    use crate::delu_graph::ui::scene::{Filter, line_shown};
    let files = [
        ("Dull tools".to_owned(), HERE.to_owned()),
        ("New tools".to_owned(), THERE.to_owned()),
        unanswered("supports", delu_graph::EdgeType::Supports),
    ];
    let (ws, cx) = open_files(cx, &files);
    let key = key(&ws, cx, "Dull tools");
    ws.update(cx, |w, cx| {
        w.gx.mask &= !Filter::Similar.bit();
        w.lines_open(&key, cx);
    });
    draw_until_graph_built(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    ws.update(cx, |w, cx| {
        assert!(w.lines_index("New tools").is_some(), "it agrees");
        w.lines_in_graph(cx);
        let line = Filter::Similar.bit() | Filter::Backs.bit();
        assert!(line_shown(line, w.gx.mask));
    });
}

/// Esc in the Graph goes back to the page while its note is the one picked. Once another is picked,
/// Esc lets go of that one first, as everywhere in the Graph.
#[gpui::test]
fn esc_in_the_graph_returns_to_the_page_it_was_shown_from(cx: &mut TestAppContext) {
    let (ws, cx) = page(cx, DESK);
    let esc = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| ws.update(cx, |w, cx| w.gx_escape(window, cx)));
        cx.run_until_parked();
        draw(cx, &ws, DESK);
        ws.read_with(cx, |w, _| w.view)
    };
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    draw(cx, &ws, DESK);
    assert_eq!(esc(cx), View::Lines);

    ws.update(cx, |w, cx| {
        w.lines_in_graph(cx);
        w.gx.selected = Some("Shade.md".to_owned());
    });
    draw(cx, &ws, DESK);
    assert_eq!(esc(cx), View::Graph);
    assert_eq!(esc(cx), View::Lines);
}
