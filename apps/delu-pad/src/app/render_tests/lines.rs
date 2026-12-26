//! The lines page: a note with its connected notes beside it, opened, pointed at and left.

use super::{draw, draw_frames, draw_until_graph_built, open_files, open_files_prepared};
use crate::app::{View, Workspace};
use crate::delu_graph::still;
use crate::design::motion;
use crate::folder_card::HOLD;
use crate::nav_history::Dir;
use crate::store::EntryKey;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, Painted, Pixels, TestAppContext, VisualTestContext,
    point, px,
};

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

/// A phone on its side has less height than the held note: what shows of it ends on a whole line,
/// at rest and scrolled.
#[gpui::test]
fn the_held_notes_last_line_is_whole_or_not_there(cx: &mut TestAppContext) {
    let size = (844., 390.);
    let (ws, cx) = page(cx, size);
    for by in [0., 40.] {
        ws.update(cx, |w, cx| {
            let page = w.lines.as_ref().expect("open");
            page.scroll.set_offset(point(px(0.), px(-by)));
            cx.notify();
        });
        draw(cx, &ws, size);
        let text = cx.debug_bounds("lines-held-text").expect("the held note");
        let records = cx.update(|window, cx| {
            window.debug_record_paint();
            window.draw(cx).clear(cx);
            window.debug_paint_records().to_vec()
        });
        // the paragraphs the foot of the held note stands in
        let across: Vec<_> = records
            .into_iter()
            .filter(|r| r.path.iter().any(|p| p == "lines-held-text"))
            .filter_map(|r| match r.what {
                Painted::Text { text, .. } => Some((r.bounds, text)),
                _ => None,
            })
            .filter(|(b, _)| b.top() < text.bottom() && text.bottom() < b.bottom())
            .collect();
        assert!(!across.is_empty(), "{by}: the note goes on below");
        for (b, words) in across {
            // it ends after a whole number of its 25 px lines
            let lines = f32::from(text.bottom() - b.top()) / 25.;
            assert!(
                (lines - lines.round()).abs() < 0.05,
                "{by}: {lines} of {words}"
            );
        }
    }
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
    assert_eq!(words, "a tree", "the link to the held note");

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

/// A plain link's words are the name of the note: they are the ones selected.
#[gpui::test]
fn a_note_opens_at_a_plain_link_to_the_held_note(cx: &mut TestAppContext) {
    let files = [
        ("Trees".to_owned(), "# Trees\n\nThey stand.\n".to_owned()),
        (
            "Air".to_owned(),
            "# Air\n\nIt is cleaned by [[Trees]] in towns.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let trees = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&trees, cx));
    draw_until_graph_built(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let i = w.lines_index("Air").expect("beside it");
            let line = w.lines_first(i);
            w.lines_go(Some(i), line, window, cx);
        });
    });
    cx.run_until_parked();
    let words = ws.read_with(cx, |w, cx| {
        selected(w.editor.as_ref().expect("open").read(cx))
    });
    assert_eq!(words, "Trees");
}

/// The folder "Box" as cards, with its graph built: Trees is linked with Shade and Water beside it,
/// and with Far in another folder.
fn cards(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let note = |name: &str, text: &str| (name.to_owned(), format!("{text}\n"));
    let files = [
        note(
            "Box/Trees",
            "They give [[Shade]] in July.\n\nSee [[Far]] too.",
        ),
        note("Box/Shade", "Shade is cooler than sun."),
        note("Box/Water", "The roots of [[Trees]] need it."),
        note("Else/Far", "Far away."),
    ];
    let (ws, cx) = open_files(cx, &files);
    motion::set_test_level(Some(motion::Level::Playful));
    ws.update(cx, |w, cx| {
        w.graph_open(cx);
        w.folder_page.grid = true;
    });
    let folder = key(&ws, cx, "Box").id().to_owned();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&folder, window, cx)));
    draw_until_graph_built(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    (ws, cx)
}

fn card(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) -> Bounds<Pixels> {
    let key = key(ws, cx, title);
    ws.read_with(cx, |w, _| w.folder_page.folders.card_bounds(key.id()))
        .expect("a card")
}

fn frames(ws: &Entity<Workspace>, cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        draw_frames(cx, ws, DESK, 1);
    }
}

/// Presses on a card and holds still until its page opens.
fn hold(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) {
    let at = card(ws, cx, title).center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    draw(cx, ws, DESK);
    crate::clock::advance(HOLD);
    cx.run_until_parked();
}

fn settle(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        if !ws.read_with(cx, |w, _| w.lines_move()) {
            return;
        }
        frames(ws, cx, 1);
    }
    panic!("it comes to rest");
}

/// A card held still becomes its page: the sheet starts at the card and grows into its place. Back
/// takes it to the card again, and the folder page is there. At rest neither asks for a frame.
#[gpui::test]
fn a_card_held_still_opens_its_page_and_back_closes_it(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let from = card(&ws, cx, "Trees");
    hold(&ws, cx, "Trees");
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);
    frames(&ws, cx, 3);
    let near = cx.debug_bounds("lines-held").expect("its sheet");
    // let go on the way: nothing is opened by it
    cx.simulate_mouse_up(from.center(), MouseButton::Left, Modifiers::none());
    settle(&ws, cx);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);
    let there = cx.debug_bounds("lines-held").expect("its sheet");
    // it had started from the card itself: every side was as far on its way as the others
    let sides = |b: Bounds<Pixels>| [b.left(), b.top(), b.size.width, b.size.height].map(f32::from);
    let (at_card, on_way, in_place) = (sides(from), sides(near), sides(there));
    let way = (on_way[0] - at_card[0]) / (in_place[0] - at_card[0]);
    assert!(way > 0. && way < 0.4, "{way}");
    for i in 0..4 {
        let on = at_card[i] + (in_place[i] - at_card[i]) * way;
        assert!(
            (on_way[i] - on).abs() < 1.5,
            "{near:?} from {from:?} to {there:?}"
        );
    }
    draw(cx, &ws, DESK);
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(asked, 0, "a page at rest draws nothing");

    cx.update(|window, cx| ws.update(cx, |w, cx| w.go(Dir::Back, window, cx)));
    frames(&ws, cx, 2);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines, "on its way");
    settle_back(&ws, cx);
    assert_eq!(card(&ws, cx, "Trees"), from);
}

fn settle_back(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        if ws.read_with(cx, |w, _| w.view) == View::Folder {
            draw(cx, ws, DESK);
            return;
        }
        frames(ws, cx, 1);
    }
    panic!("back in the folder");
}

/// Turned round on the way in, it goes back from where it is; asked again, it is there at once.
#[gpui::test]
fn back_on_the_way_turns_round_and_again_ends_it(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    hold(&ws, cx, "Trees");
    frames(&ws, cx, 8);
    let back = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| ws.update(cx, |w, cx| w.go(Dir::Back, window, cx)));
        cx.run_until_parked();
        ws.read_with(cx, |w, _| w.view)
    };
    assert_eq!(back(cx), View::Lines);
    frames(&ws, cx, 2);
    assert_eq!(back(cx), View::Folder);
}

/// While it is held the card shows it, more and more; let go early, it is a card again.
#[gpui::test]
fn a_card_shows_that_it_is_held(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let trees = key(&ws, cx, "Trees");
    let row = ws.read_with(cx, |w, _| w.row_of_key(&trees));
    let held = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.card_held(&row));
    let at = card(&ws, cx, "Trees").center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    draw(cx, &ws, DESK);
    assert!(held(cx) < 0.2, "a click shows nothing yet");
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(asked > 0);
    crate::clock::advance(HOLD / 2);
    let half = held(cx);
    assert!(half > 0.2 && half < 1.);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(held(cx), 0.);
}

/// The press moves at once: the card is dragged as before, however long it is held then.
#[gpui::test]
fn a_card_that_moves_is_dragged(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let at = card(&ws, cx, "Trees").center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    draw(cx, &ws, DESK);
    let to = at + point(px(12.), px(3.));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    crate::clock::advance(HOLD * 3);
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Folder);
        assert!(w.has_card_drag());
    });
}

/// A click is still a click, and a folder's card has nothing to hold for.
#[gpui::test]
fn a_click_opens_the_note_and_a_folder_is_not_held(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let at = card(&ws, cx, "Trees").center();
    cx.simulate_click(at, Modifiers::none());
    crate::clock::advance(HOLD * 2);
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
}

/// With less motion the page fades and no sheet travels; with none it is there at once.
#[gpui::test]
fn less_motion_opens_the_page_without_travel(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let from = card(&ws, cx, "Trees");
    motion::set_test_level(Some(motion::Level::Gentle));
    hold(&ws, cx, "Trees");
    frames(&ws, cx, 3);
    let first = cx.debug_bounds("lines-held").expect("its sheet");
    assert_ne!(first.origin, from.origin);
    settle(&ws, cx);
    assert_eq!(cx.debug_bounds("lines-held"), Some(first));

    motion::set_test_level(Some(motion::Level::Off));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.go(Dir::Back, window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Folder);
    hold(&ws, cx, "Trees");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Lines);
        assert!(!w.lines_move());
    });
}

/// Opened while the Graph is being brought up to date, the page has what that brings. After that it
/// stays as it is.
#[gpui::test]
fn a_page_opened_early_has_what_the_graph_was_about_to_know(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    motion::set_test_level(Some(motion::Level::Off));
    let write = |cx: &mut VisualTestContext, name: &str| {
        let path = format!("Box/{name}.md");
        let dir = crate::store::Store::active_dir();
        std::fs::write(dir.join(&path), "It grows on [[Trees]].\n").expect("written");
        ws.update(cx, |w, cx| {
            let g = w.graph.clone();
            g.update(cx, |g, cx| g.note_saved(path, cx));
        });
    };
    let on = |cx: &mut VisualTestContext, name: &str| {
        ws.read_with(cx, |w, _| w.lines_index(name)).is_some()
    };
    write(cx, "Moss");
    let trees = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&trees, cx));
    draw_until_graph_built(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    assert!(on(cx, "Moss"));

    write(cx, "Fern");
    for _ in 0..20 {
        crate::clock::advance(std::time::Duration::from_secs(1));
        draw_until_graph_built(cx, &ws, DESK);
    }
    assert!(!on(cx, "Fern"));
}

/// Two notes in a folder, and nothing opened: as a start on the folder page.
fn start(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let files = [
        (
            "Box/Trees".to_owned(),
            "They give [[Shade]] in July.\n".to_owned(),
        ),
        (
            "Box/Shade".to_owned(),
            "Shade is cooler than sun.\n".to_owned(),
        ),
    ];
    open_files_prepared(cx, &files, false, |_| {
        let mut prefs = crate::settings::prefs();
        prefs.start_folder = true;
        // in the file: the window reads it again as it opens
        std::fs::write(
            crate::store::Store::settings_dir().join("preferences.json"),
            serde_json::to_vec(&prefs).expect("written out"),
        )
        .expect("preferences");
    })
}

fn rest(cx: &mut VisualTestContext, times: u32) {
    crate::clock::advance(still::REST * times);
    cx.run_until_parked();
}

fn indexed(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, cx| w.graph.read(cx).library().is_some())
}

/// After a start the links between the notes are read once the app is at rest, with nothing opened;
/// once, however often the library comes to the front.
#[gpui::test]
fn the_index_is_made_at_rest_with_nothing_opened(cx: &mut TestAppContext) {
    let (ws, cx) = start(cx);
    assert!(ws.read_with(cx, |w, _| w.current.is_none()));
    assert!(!indexed(&ws, cx), "the window draws first");
    crate::clock::advance(still::REST / 2);
    cx.update(|_, cx| still::touched(cx));
    crate::clock::advance(still::REST * 3 / 4);
    cx.run_until_parked();
    assert!(!indexed(&ws, cx), "not at rest");
    rest(cx, 1);
    draw_until_graph_built(cx, &ws, DESK);
    assert!(indexed(&ws, cx));

    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.close_library(cx));
        w.graph_soon(cx);
    });
    rest(cx, 1);
    rest(cx, 1);
    assert!(!indexed(&ws, cx), "once for each start");
}

/// In low power mode nothing is read until it is asked for.
#[gpui::test]
fn no_index_is_made_ahead_in_low_power_mode(cx: &mut TestAppContext) {
    let (ws, cx) = start(cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(true))));
    rest(cx, 1);
    rest(cx, 1);
    assert!(!indexed(&ws, cx));
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(false))));
    ws.update(cx, |w, cx| w.graph_soon(cx));
    rest(cx, 1);
    rest(cx, 1);
    assert!(indexed(&ws, cx));
    crate::delu_reader::env::set_power_for_test(None);
}

/// A card held before the index is there opens at once, with its note alone; its notes come out from
/// behind it when they are known.
#[gpui::test]
fn a_card_held_before_the_index_is_ready_opens_at_once(cx: &mut TestAppContext) {
    let (ws, cx) = start(cx);
    // no build goes on while the app is not in front
    cx.update(|_, cx| still::set_away(true, cx));
    motion::set_test_level(Some(motion::Level::Playful));
    ws.update(cx, |w, _| w.folder_page.grid = true);
    let folder = key(&ws, cx, "Box").id().to_owned();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&folder, window, cx)));
    draw(cx, &ws, DESK);
    hold(&ws, cx, "Trees");
    frames(&ws, cx, 4);
    assert!(cx.debug_bounds("lines-held").is_some(), "at once");
    settle(&ws, cx);
    frames(&ws, cx, 1);
    let alone = cx.debug_bounds("lines-held").expect("its sheet");
    assert!(cx.debug_bounds("lines-none").is_none(), "nobody knows yet");
    assert!(ws.read_with(cx, |w, _| w.lines_index("Shade")).is_none());

    cx.update(|_, cx| still::set_away(false, cx));
    for _ in 0..1000 {
        if ws.read_with(cx, |w, _| w.lines_index("Shade").is_some()) {
            break;
        }
        frames(&ws, cx, 1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let first = cx.debug_bounds("lines-note-0").expect("the other note");
    assert!(
        first.left() < alone.right(),
        "{first:?} from behind {alone:?}"
    );
    settle(&ws, cx);
    draw(cx, &ws, DESK);
    let held = cx.debug_bounds("lines-held").expect("its sheet");
    let there = cx.debug_bounds("lines-note-0").expect("the other note");
    assert!(there.left() > held.right());
}

/// Frames until the page and the Graph have turned into each other.
fn turned(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        if ws.read_with(cx, |w, _| w.lines_turn.is_none()) {
            draw(cx, ws, DESK);
            return;
        }
        frames(ws, cx, 1);
    }
    panic!("it arrives");
}

/// The page of Trees, open, and drawn at `level` from here on.
fn open_page(
    cx: &mut TestAppContext,
    level: motion::Level,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = cards(cx);
    motion::set_test_level(Some(motion::Level::Off));
    let trees = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&trees, cx));
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    motion::set_test_level(Some(level));
    (ws, cx)
}

fn go_back(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| ws.update(cx, |w, cx| w.go(Dir::Back, window, cx)));
    cx.run_until_parked();
}

/// The page turns into the Graph and gives its memory back there. Back turns it into the page again,
/// with each sheet where it was. At rest neither asks for a frame.
#[gpui::test]
fn the_page_turns_into_the_graph_and_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_page(cx, motion::Level::Playful);
    for level in [motion::Level::Playful, motion::Level::Gentle] {
        motion::set_test_level(Some(level));
        let place = cx.debug_bounds("lines-held").expect("its sheet");
        ws.update(cx, |w, cx| w.lines_in_graph(cx));
        frames(&ws, cx, 2);
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Graph);
            assert!(w.lines_turn.is_some() && w.lines.is_some());
        });
        turned(&ws, cx);
        assert!(ws.read_with(cx, |w, _| w.lines.is_none()));

        go_back(&ws, cx);
        frames(&ws, cx, 2);
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Lines);
            assert!(w.lines_turn.is_some());
        });
        turned(&ws, cx);
        assert_eq!(cx.debug_bounds("lines-held"), Some(place));
        draw(cx, &ws, DESK);
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(asked, 0);
    }
}

/// The first way into the Graph after a start: the page had the notes placed while it was looked at,
/// so they travel to where they stay. Pressed before that is done, one fades into the other.
#[gpui::test]
fn the_first_way_into_the_graph_goes_to_places_that_stay(cx: &mut TestAppContext) {
    let (ws, cx) = open_page(cx, motion::Level::Playful);
    let places = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let scene = w.gx.scene.as_ref().expect("the Graph's notes");
            (0..scene.nodes.len())
                .map(|i| scene.pos(i))
                .collect::<Vec<_>>()
        })
    };
    ws.read_with(cx, |w, cx| {
        assert!(w.gx.scene.is_none(), "the Graph has not been open");
        assert!(w.graph.read(cx).placed());
    });
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    let first = places(&ws, cx);
    assert!(first.iter().any(|p| *p != first[0]), "not a heap");
    for _ in 0..5 {
        frames(&ws, cx, 1);
        ws.read_with(cx, |w, _| {
            let turn = w.lines_turn.as_ref().expect("on its way");
            assert!(turn.picture().is_some(), "the notes travel");
        });
        assert_eq!(places(&ws, cx), first);
    }
    turned(&ws, cx);
    let there = places(&ws, cx);
    let near = |a: &[f32; 2], b: &[f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.5;
    assert!(there.iter().zip(&first).all(|(a, b)| near(a, b)));

    go_back(&ws, cx);
    turned(&ws, cx);
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.request_layout(true, cx));
        assert!(!w.graph.read(cx).placed());
        w.lines_in_graph(cx);
        let turn = w.lines_turn.as_ref().expect("a fade");
        assert!(turn.picture().is_none(), "nothing travels");
    });
    turned(&ws, cx);
}

/// The held note's title goes all the way to be its name in the Graph, so it is one name there and on
/// the page, whatever title the front matter gives.
#[gpui::test]
fn a_note_has_the_name_of_its_card_in_the_graph(cx: &mut TestAppContext) {
    let files = [
        (
            "Box/Trees".to_owned(),
            "---\ntitle: The wood\npulls_against: \"[[Shade]]\"\n---\n\nThey give [[Shade]] in July.\n"
                .to_owned(),
        ),
        (
            "Box/Shade".to_owned(),
            "Shade is cooler than sun.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    motion::set_test_level(Some(motion::Level::Off));
    ws.update(cx, |w, cx| w.graph_open(cx));
    draw_until_graph_built(cx, &ws, DESK);
    let trees = key(&ws, cx, "Trees");
    ws.update(cx, |w, cx| w.lines_open(&trees, cx));
    draw(cx, &ws, DESK);
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        let scene = w.gx.scene.as_ref().expect("the Graph's notes");
        let node = |path: &str| &scene.nodes[scene.by_path[path] as usize].title;
        assert_eq!(node("Box/Trees.md"), "Trees");
        assert_eq!(node("Box/Shade.md"), "Shade");
    });
    ws.read_with(cx, |w, cx| {
        let list = w.gx_tensions_of(None, cx);
        let row = &list.first().expect("the tension it states").edge;
        let name = |end: &delu_graph::Endpoint| match end {
            delu_graph::Endpoint::Note { title, .. } => title.clone(),
            _ => String::new(),
        };
        let mut names = [name(&row.from), name(&row.to)];
        names.sort();
        assert_eq!(names, ["Shade", "Trees"]);
    });
}

/// Folder, page, Graph, page, folder: the last step goes into the cards as it does without the visit
/// to the Graph, however the page was opened. So it does after a note was opened from the page. The
/// folder has another size by then, and its cards other places.
#[gpui::test]
fn back_goes_into_the_cards_after_a_visit_elsewhere(cx: &mut TestAppContext) {
    let (ws, cx) = cards(cx);
    let trees = key(&ws, cx, "Trees");
    for (held, graph, w) in [
        (true, true, 1000.),
        (false, true, 1240.),
        (true, false, 1000.),
    ] {
        let size = (w, DESK.1);
        if held {
            hold(&ws, cx, "Trees");
            let at = card(&ws, cx, "Trees").center();
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        } else {
            ws.update(cx, |w, cx| w.lines_open(&trees, cx));
        }
        settle(&ws, cx);
        if graph {
            ws.update(cx, |w, cx| w.lines_in_graph(cx));
            turned(&ws, cx);
        } else {
            cx.update(|window, cx| ws.update(cx, |w, cx| w.lines_go(Some(0), None, window, cx)));
            draw(cx, &ws, DESK);
        }
        go_back(&ws, cx);
        for _ in 0..200 {
            if ws.read_with(cx, |w, _| w.lines_turn.is_none()) {
                break;
            }
            frames(&ws, cx, 1);
        }
        draw(cx, &ws, size);
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Lines);

        go_back(&ws, cx);
        let mut way = Vec::new();
        for _ in 0..200 {
            draw_frames(cx, &ws, size, 1);
            if ws.read_with(cx, |w, _| w.view) == View::Folder {
                break;
            }
            way.push(cx.debug_bounds("lines-held").expect("its sheet"));
        }
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Folder);
        assert!(way.len() > 5, "it moves: {way:?}");
        draw(cx, &ws, size);
        let home = card(&ws, cx, "Trees");
        let last = way.last().expect("a way");
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(3.);
        assert!(way[0] != home, "it starts on the page");
        assert!(
            near(last.left(), home.left()) && near(last.size.width, home.size.width),
            "{last:?} to {home:?}"
        );
        draw(cx, &ws, DESK);
    }
}

/// Turned round on the way it is the same page, and one more Back goes on to the folder.
#[gpui::test]
fn the_way_to_the_graph_turns_round(cx: &mut TestAppContext) {
    let (ws, cx) = open_page(cx, motion::Level::Playful);
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    frames(&ws, cx, 6);
    go_back(&ws, cx);
    frames(&ws, cx, 1);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Lines);
        assert!(w.lines_turn.is_some());
    });
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    frames(&ws, cx, 1);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Graph);
    go_back(&ws, cx);
    frames(&ws, cx, 1);
    go_back(&ws, cx);
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Folder);
        assert!(w.lines_turn.is_none() && w.lines.is_none());
    });
}

/// With motion off, and from a Graph where another note was picked, it is a plain change.
#[gpui::test]
fn the_graph_is_a_plain_change_where_nothing_can_travel(cx: &mut TestAppContext) {
    let (ws, cx) = open_page(cx, motion::Level::Off);
    ws.update(cx, |w, cx| w.lines_in_graph(cx));
    assert!(ws.read_with(cx, |w, _| w.lines_turn.is_none()));
    draw(cx, &ws, DESK);
    motion::set_test_level(Some(motion::Level::Playful));
    ws.update(cx, |w, _| w.gx.selected = Some("Box/Shade.md".to_owned()));
    go_back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Lines);
        assert!(w.lines_turn.is_none());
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
