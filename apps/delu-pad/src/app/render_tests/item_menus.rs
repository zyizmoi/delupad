//! The one menu of a library item, and the cards that open it: the same rows in the same order for a
//! note, a folder and a main folder, and a "…" in one corner of every card.

use super::{draw, open_files};
use crate::app::{RowMenu, View, Workspace};
use crate::item_menu::{Act, height};
use crate::nav_history::Dir;
use crate::store::EntryKey;
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px};

const DESK: (f32, f32) = (1360., 900.);
const LONG: &str = "Everything about the parking quota debate";

/// "Project" with two notes, a folder of a long name holding two notes, one of them a level down.
/// Its page is on screen. The keys of Project, the note Alpha and that folder.
fn project(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, [EntryKey; 3]) {
    let files = [
        "Project/Alpha".to_owned(),
        "Project/Beta".to_owned(),
        format!("Project/{LONG}/Gamma"),
        format!("Project/{LONG}/Deeper/Delta"),
    ]
    .map(|n| (n, "# Note\n\nx\n".to_owned()));
    let (ws, cx) = open_files(cx, &files);
    let keys = ws.read_with(cx, |w, _| {
        ["Project", "Alpha", LONG].map(|t| {
            let e = w.entries.iter().find(|e| e.title == t);
            e.expect("listed").key()
        })
    });
    let page = keys[0].id().to_owned();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&page, window, cx)));
    ws.update(cx, |w, _| w.folder_page.grid = true);
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    (ws, cx, keys)
}

fn open_menu(ws: &Entity<Workspace>, cx: &mut VisualTestContext, row: &EntryKey) {
    ws.update(cx, |w, cx| {
        w.row_menu = Some(RowMenu {
            top: row.folder().to_owned(),
            id: row.id().to_owned(),
            pos: point(px(500.), px(100.)),
            corner: gpui::Anchor::TopLeft,
            sub: false,
            batch: false,
            from: None,
        });
        cx.notify();
    });
    draw(cx, ws, DESK);
}

fn drawn(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
}

/// What a note and a folder share stands in one order, in blocks, and Delete is last in both, a
/// line away from the harmless rows. A folder's Delete touched Copy path, and was black.
#[gpui::test]
fn a_note_and_a_folder_have_one_menu_with_delete_apart(cx: &mut TestAppContext) {
    let (ws, cx, [_, note, folder]) = project(cx);
    let shared = [
        Act::Rename,
        Act::Move,
        Act::Duplicate,
        Act::Window,
        Act::Reveal,
        Act::CopyPath,
        Act::Delete,
    ];
    for row in [&note, &folder] {
        let acts = ws.read_with(cx, |w, _| w.row_acts(row, None));
        assert!(acts.is_sorted(), "{acts:?}");
        let mut common = acts.clone();
        common.retain(|a| shared.contains(a));
        assert_eq!(common, shared);
        assert_eq!(acts.last(), Some(&Act::Delete));
        open_menu(&ws, cx, row);
        let (path, delete) = (drawn(cx, "rm-copy-path"), drawn(cx, "rm-delete"));
        assert!(delete.top() > path.bottom(), "a line between them");
        let menu = drawn(cx, "row-menu");
        let tall = f32::from(menu.size.height);
        assert!((tall - height(&acts)).abs() <= 2., "{tall} for {acts:?}");
    }
}

/// A note's "Connections" opens its lines page, a place of its own: Esc goes back to the folder,
/// and Back from a note opened from it returns to the page as it was left.
#[gpui::test]
fn connections_is_a_place_of_its_own(cx: &mut TestAppContext) {
    // the way back into the cards has tests of its own (lines.rs)
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx, [page, note, folder]) = project(cx);
    let offered = ws.read_with(cx, |w, _| {
        [&note, &folder].map(|row| w.row_acts(row, None).contains(&Act::Connections))
    });
    assert_eq!(offered, [true, false], "for a note, not for a folder");
    let go = |cx: &mut VisualTestContext, dir: Dir| {
        cx.update(|window, cx| ws.update(cx, |w, cx| w.go(dir, window, cx)));
        cx.run_until_parked();
        draw(cx, &ws, DESK);
    };
    let at = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let lines = w.lines.as_ref();
            let kept = lines.map(|p| (p.held.clone(), p.off, p.scroll.offset().y));
            (w.view, kept)
        })
    };

    open_menu(&ws, cx, &note);
    let row = drawn(cx, "rm-connections").center();
    cx.simulate_click(row, Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert_eq!(at(cx), (View::Lines, Some((note.clone(), 0, px(0.)))));
    let marked = ws.read_with(cx, |w, _| w.marked_folder());
    assert_eq!(marked, Some(page), "its folder is where you are");
    ws.update(cx, |w, _| {
        let lines = w.lines.as_mut().expect("the page");
        lines.off = 5;
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert_eq!(at(cx), (View::Folder, None), "one step, and nothing kept");

    go(cx, Dir::Forward);
    let left = (View::Lines, Some((note.clone(), 5, px(0.))));
    assert_eq!(at(cx), left);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_key(&note, window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert_eq!(at(cx), (View::Doc, None));
    go(cx, Dir::Back);
    assert_eq!(at(cx), left);
}

/// ⌥ makes Copy path copy the path from the main folder.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn option_copies_the_relative_path(cx: &mut TestAppContext) {
    let (ws, cx, [_, note, _]) = project(cx);
    for (keys, relative) in [(Modifiers::none(), false), (Modifiers::alt(), true)] {
        open_menu(&ws, cx, &note);
        cx.simulate_modifiers_change(keys);
        draw(cx, &ws, DESK);
        let at = drawn(cx, "rm-copy-path").center();
        cx.simulate_click(at, keys);
        cx.run_until_parked();
        let text = cx.read_from_clipboard().and_then(|i| i.text());
        let text = text.expect("a path");
        assert!(text.ends_with("Alpha.md"), "{text}");
        assert_eq!(text.starts_with("Project"), relative, "{text}");
        assert!(ws.read_with(cx, |w, _| w.row_menu.is_none()));
    }
}

/// The "…" is 8 from the right of a folder's card and of a note's, at the top, and its menu hangs
/// under it, inside the card's own column.
#[gpui::test]
fn every_cards_more_button_is_at_its_top_right(cx: &mut TestAppContext) {
    let (ws, cx, [_, note, folder]) = project(cx);
    for (row, slot) in [(&note, "page-gmore-"), (&folder, "page-fmore-")] {
        let slot = format!("{slot}{}", row.id());
        let (card, more) = ws.read_with(cx, |w, _| {
            let card = w.folder_page.folders.card_bounds(row.id());
            (
                card.expect("the card"),
                w.more_bounds.borrow().get(&slot).copied().expect("its …"),
            )
        });
        assert_eq!(card.right() - more.right(), px(8.), "{slot}");
        assert!(more.bottom() - card.top() < px(60.), "{slot}: at the top");
        cx.simulate_click(more.center(), Modifiers::none());
        draw(cx, &ws, DESK);
        // it drops the last 4 px into its place
        crate::clock::advance(crate::design::motion::MEDIUM);
        draw(cx, &ws, DESK);
        let menu = drawn(cx, "row-menu");
        assert_eq!(menu.right(), more.right(), "{slot}");
        assert!(menu.top() > more.bottom(), "{slot}: under the button");
        ws.update(cx, |w, _| w.row_menu = None);
        draw(cx, &ws, DESK);
    }
}

/// A folder's name has the card's whole width and two lines: it was cut to leave room for buttons
/// that were not there. The number under it is the sidebar's: notes at any depth.
#[gpui::test]
fn a_folder_card_shows_its_name_and_counts_like_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx, [_, _, folder]) = project(cx);
    let name: &'static str = format!("folder-name-{}", folder.id()).leak();
    let count: &'static str = format!("folder-count-{}-2", folder.id()).leak();
    let card = ws.read_with(cx, |w, _| w.folder_page.folders.card_bounds(folder.id()));
    let name = drawn(cx, name);
    assert_eq!(name.size.width, card.expect("drawn").size.width - px(32.));
    assert_eq!(name.size.height, px(40.), "two lines of 20");
    drawn(cx, count);
}

/// In a window with no room for the sidebar a folder's card and a note's are as wide as each other
/// and stay inside the page: the sidebar's width was taken off a page it does not stand beside.
#[gpui::test]
fn cards_have_one_width_in_a_narrow_window(cx: &mut TestAppContext) {
    let (ws, cx, [_, note, folder]) = project(cx);
    for size in [(700., 900.), DESK] {
        draw(cx, &ws, size);
        draw(cx, &ws, size);
        let [a, b] = [&note, &folder].map(|k| {
            ws.read_with(cx, |w, _| w.folder_page.folders.card_bounds(k.id()))
                .expect("the card")
        });
        assert!(
            (f32::from(a.size.width) - f32::from(b.size.width)).abs() < 1.,
            "{size:?}: {a:?} {b:?}"
        );
        assert!(
            a.right() <= px(size.0) && b.right() <= px(size.0),
            "{size:?}"
        );
    }
}

/// The list has two columns, the note and one date, and a head for each.
#[gpui::test]
fn the_list_has_a_name_and_one_date(cx: &mut TestAppContext) {
    let (ws, cx, _) = project(cx);
    ws.update(cx, |w, cx| {
        w.folder_page.grid = false;
        cx.notify();
    });
    draw(cx, &ws, DESK);
    let (name, date) = (drawn(cx, "page-col-title"), drawn(cx, "page-col-date"));
    assert!(date.left() > name.right() - px(1.), "{name:?} {date:?}");
}
