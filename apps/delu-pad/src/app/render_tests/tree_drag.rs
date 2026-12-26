//! Dragging notes and folders onto folders: the sidebar's rows and a folder page's cards, with
//! real mouse events.

#[cfg(unix)]
use super::PermGuard;
use super::{draw, open_files};
use crate::app::Workspace;
use crate::sidebar_drag::TreeLit;
use crate::store::EntryKey;
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use std::path::PathBuf;

const DESK: (f32, f32) = (1360., 900.);
/// Too narrow for a docked sidebar: it slides over the note as a drawer.
const NARROW: (f32, f32) = (700., 900.);

/// A window over one library of these notes, the sidebar shown and every folder unfolded.
fn library<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = names
        .iter()
        .map(|n| ((*n).to_owned(), "Words.\n".to_owned()))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    unfold_all(&ws, cx);
    (ws, cx)
}

/// A window over main folders "a" and "b", each with a "Note.md" saying which it is, "a" with a
/// subfolder "Sub" and "b" with a "Three.md".
pub(super) fn two_mains(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, [PathBuf; 2]) {
    crate::test_state::fresh(cx);
    let root = delu_doc::test_dir::test_dir("delu-tree-drag");
    let dirs = [root.join("a"), root.join("b")];
    for (dir, text) in dirs.iter().zip(["from a\n", "from b\n"]) {
        std::fs::create_dir_all(dir).expect("temp library");
        std::fs::write(dir.join("Note.md"), text).expect("note");
    }
    for name in ["One.md", "Two.md"] {
        std::fs::write(dirs[0].join(name), "also a\n").expect("note");
    }
    std::fs::create_dir_all(dirs[0].join("Sub")).expect("folder");
    std::fs::write(dirs[0].join("Sub/Keep.md"), "kept\n").expect("note");
    std::fs::write(dirs[1].join("Three.md"), "only b\n").expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let store = crate::shared_store::SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        );
        for dir in &dirs {
            store.add_folder(dir).expect("added");
        }
        cx.set_global(store);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    unfold_all(&ws, cx);
    (ws, cx, dirs)
}

fn unfold_all(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        let folders: Vec<EntryKey> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(|e| e.key())
            .collect();
        w.expanded.extend(folders);
        cx.notify();
    });
    draw(cx, ws, DESK);
}

/// The entry at `rel` of the one library.
fn key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("{rel} is listed"))
            .key()
    })
}

/// The entry at `rel` of main folder "a" or "b"; "" is the main folder's own row.
fn key_in(ws: &Entity<Workspace>, cx: &mut VisualTestContext, main: &str, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let top = w
            .store
            .shown_tops()
            .into_iter()
            .find(|t| t.2.ends_with(main))
            .expect("the main folder")
            .0;
        if rel.is_empty() {
            return EntryKey::new(&top, &crate::shared_store::top_row(&top));
        }
        w.entries
            .iter()
            .find(|e| e.top == top && e.meta.rel == rel)
            .unwrap_or_else(|| panic!("{rel} is listed"))
            .key()
    })
}

/// The one library's folder on disk.
fn dir(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> PathBuf {
    ws.read_with(cx, |w, _| w.store.shown_tops()[0].2.clone())
}

fn row_index(w: &Workspace, key: &EntryKey) -> usize {
    w.sidebar_model
        .rows
        .iter()
        .position(|r| r.id == key.id() && r.top == key.folder())
        .expect("a row of the tree")
}

/// The middle of `key`'s row in the sidebar, which has to be in view.
fn at_row(ws: &Entity<Workspace>, cx: &mut VisualTestContext, key: &EntryKey) -> Point<Pixels> {
    ws.read_with(cx, |w, _| {
        let row = row_index(w, key);
        let at = w.tree_row_at(row).expect("the list is drawn").center();
        assert_eq!(w.tree_row_under(at), Some(row), "the row is in view");
        at
    })
}

/// The middle of the card or list row of `key` on the folder page.
fn at_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext, key: &EntryKey) -> Point<Pixels> {
    ws.read_with(cx, |w, _| {
        w.folder_page
            .folders
            .card_bounds(key.id())
            .expect("the card is drawn")
            .center()
    })
}

/// The rows lit for a drop, as keys.
fn lit(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<EntryKey> {
    ws.read_with(cx, |w, _| match w.tree_lit() {
        Some(TreeLit::Rows(rows)) => w.sidebar_model.rows[rows]
            .iter()
            .map(|r| EntryKey::new(&r.top, &r.id))
            .collect(),
        _ => vec![],
    })
}

/// Draws the window at the size it has.
fn redraw(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let size = cx.update(|window, _| window.viewport_size());
    draw(cx, ws, (f32::from(size.width), f32::from(size.height)));
}

fn down(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    redraw(ws, cx);
}

fn carry(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    redraw(ws, cx);
}

fn up(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    redraw(ws, cx);
}

/// Picks up what is at `from` and holds it over `to`.
fn hold(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    down(ws, cx, from);
    carry(ws, cx, from + point(px(0.), px(8.)));
    carry(ws, cx, to);
}

/// Picks up what is at `from` and lets it go at `to`.
fn drag(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    hold(ws, cx, from, to);
    up(ws, cx, to);
}

fn undo_name(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<&'static str> {
    ws.read_with(cx, |w, _| w.file_history.next_undo())
}

fn toasts(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| crate::design::toast::titles(cx))
}

/// One toast is up, and it says `start` (a namesake's refusal goes on to name the file).
fn assert_one_toast(cx: &mut VisualTestContext, start: &str) {
    let said = toasts(cx);
    assert!(
        said.len() == 1 && said[0].starts_with(start),
        "one toast saying {start:?}: {said:?}"
    );
}

fn carrying(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, _| w.live_drag().is_some())
}

#[gpui::test]
fn a_note_row_dragged_onto_a_folder_row_moves_there_and_undo_takes_it_back(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = library(cx, &["Alpha", "Dest/Keep"]);
    let (alpha, dest, keep) = (
        key(&ws, cx, "Alpha.md"),
        key(&ws, cx, "Dest"),
        key(&ws, cx, "Dest/Keep.md"),
    );
    let root = dir(&ws, cx);
    let (from, to) = (at_row(&ws, cx, &alpha), at_row(&ws, cx, &dest));

    hold(&ws, cx, from, to);
    assert_eq!(
        lit(&ws, cx),
        [dest.clone(), keep],
        "the folder and all in it"
    );
    let first = ws.read_with(cx, |w, _| row_index(w, &dest));
    let selector: &'static str = format!("drop-lit-{first}").leak();
    assert!(cx.debug_bounds(selector).is_some(), "drawn lit");
    up(&ws, cx, to);

    assert!(root.join("Dest/Alpha.md").exists());
    assert!(!root.join("Alpha.md").exists());
    assert!(!carrying(&ws, cx));
    assert!(lit(&ws, cx).is_empty());
    assert_eq!(undo_name(&ws, cx), Some("Move"), "as Move to names it");

    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(root.join("Alpha.md").exists(), "⌘Z right after the drop");
    assert!(!root.join("Dest/Alpha.md").exists());
}

#[gpui::test]
fn a_folder_row_moves_with_what_it_holds_but_never_into_itself(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Top", "Dest/Keep", "Box/Inner/Deep"]);
    let root = dir(&ws, cx);
    let (dest, kept, boxed, inner, deep) = (
        key(&ws, cx, "Dest"),
        key(&ws, cx, "Dest/Keep.md"),
        key(&ws, cx, "Box"),
        key(&ws, cx, "Box/Inner"),
        key(&ws, cx, "Box/Inner/Deep.md"),
    );
    for (from, to, why) in [
        (&boxed, &boxed, "onto itself"),
        (&boxed, &inner, "into its own subfolder"),
        (&boxed, &deep, "onto a note inside it"),
        (&kept, &dest, "into the folder it is in"),
    ] {
        let (from, to) = (at_row(&ws, cx, from), at_row(&ws, cx, to));
        hold(&ws, cx, from, to);
        assert!(carrying(&ws, cx), "{why}: it is carried");
        assert!(lit(&ws, cx).is_empty(), "{why}: nothing lights");
        up(&ws, cx, to);
        assert!(root.join("Box/Inner/Deep.md").exists(), "{why}");
        assert!(root.join("Dest/Keep.md").exists(), "{why}");
        assert_eq!(undo_name(&ws, cx), None, "{why}: nothing to undo");
        assert!(toasts(cx).is_empty(), "{why}: nothing said");
    }

    let (from, to) = (at_row(&ws, cx, &boxed), at_row(&ws, cx, &dest));
    drag(&ws, cx, from, to);
    assert!(root.join("Dest/Box/Inner/Deep.md").exists());
    assert!(!root.join("Box").exists());
}

#[gpui::test]
fn a_note_row_stands_for_its_folder_and_the_room_below_for_the_top_level(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let (alpha, dest, keep) = (
        key(&ws, cx, "Alpha.md"),
        key(&ws, cx, "Dest"),
        key(&ws, cx, "Dest/Keep.md"),
    );
    let (from, to) = (at_row(&ws, cx, &alpha), at_row(&ws, cx, &keep));
    hold(&ws, cx, from, to);
    assert_eq!(
        lit(&ws, cx),
        [dest, keep],
        "the folder lights, not the note"
    );
    up(&ws, cx, to);
    assert!(root.join("Dest/Alpha.md").exists());

    let moved = key(&ws, cx, "Dest/Alpha.md");
    let from = at_row(&ws, cx, &moved);
    let below = ws.read_with(cx, |w, _| {
        let rows = w.sidebar_model.rows.len();
        w.tree_row_at(rows + 2).expect("the list is drawn").center()
    });
    hold(&ws, cx, from, below);
    assert!(
        cx.debug_bounds("drop-lit-all").is_some(),
        "the whole list lights"
    );
    up(&ws, cx, below);
    assert!(root.join("Alpha.md").exists(), "back at the top level");

    // what is at the top level already finds no target there
    let alpha = key(&ws, cx, "Alpha.md");
    let from = at_row(&ws, cx, &alpha);
    hold(&ws, cx, from, below);
    assert!(cx.debug_bounds("drop-lit-all").is_none());
    up(&ws, cx, below);
    assert!(root.join("Alpha.md").exists());
}

#[gpui::test]
fn between_two_main_folders_a_namesake_is_kept_beside_the_note(cx: &mut TestAppContext) {
    let (ws, cx, [a, b]) = two_mains(cx);
    let (note_a, main_b, main_a) = (
        key_in(&ws, cx, "a", "Note.md"),
        key_in(&ws, cx, "b", ""),
        key_in(&ws, cx, "a", ""),
    );
    let read = |at: PathBuf| std::fs::read_to_string(at).unwrap();

    // a main folder's own row stays put
    let (from, to) = (at_row(&ws, cx, &main_a), at_row(&ws, cx, &main_b));
    hold(&ws, cx, from, to);
    assert!(!carrying(&ws, cx));
    up(&ws, cx, to);

    // a's note into a's subfolder: b's namesake is left alone
    let sub = key_in(&ws, cx, "a", "Sub");
    let (from, to) = (at_row(&ws, cx, &note_a), at_row(&ws, cx, &sub));
    drag(&ws, cx, from, to);
    assert!(a.join("Sub/Note.md").exists());
    assert!(!a.join("Note.md").exists());
    assert_eq!(read(b.join("Note.md")), "from b\n");

    // and on to b, beside its namesake: both are kept
    let note_a = key_in(&ws, cx, "a", "Sub/Note.md");
    let (from, to) = (at_row(&ws, cx, &note_a), at_row(&ws, cx, &main_b));
    drag(&ws, cx, from, to);
    assert!(!a.join("Sub/Note.md").exists());
    assert_eq!(read(b.join("Note.md")), "from b\n");
    assert!(read(b.join("Note (2).md")).ends_with("from a\n"));

    // and one only b has, dragged out of b, lands at a's top level
    let three = key_in(&ws, cx, "b", "Three.md");
    let (from, to) = (at_row(&ws, cx, &three), at_row(&ws, cx, &main_a));
    drag(&ws, cx, from, to);
    assert_eq!(read(a.join("Three.md")), "only b\n");
    assert!(!b.join("Three.md").exists());
}

#[gpui::test]
fn a_closed_folder_opens_after_a_hold(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Dest/Keep"]);
    let (alpha, dest) = (key(&ws, cx, "Alpha.md"), key(&ws, cx, "Dest"));
    ws.update(cx, |w, cx| {
        w.expanded.remove(&dest);
        cx.notify();
    });
    draw(cx, &ws, DESK);
    let (from, to) = (at_row(&ws, cx, &alpha), at_row(&ws, cx, &dest));
    let open = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.expanded.contains(&dest));
    hold(&ws, cx, from, to);
    assert!(!open(cx), "not at once");
    crate::clock::advance(crate::folder_card::DWELL);
    draw(cx, &ws, DESK);
    assert!(open(cx), "after a short hold");
    assert_eq!(lit(&ws, cx).len(), 2, "lit with what it shows now");
    up(&ws, cx, to);
}

#[gpui::test]
fn the_list_scrolls_while_a_row_is_held_at_its_edge(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..60).map(|i| format!("N{i:02}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (ws, cx) = library(cx, &names);
    // the rows are not in the order of their names
    let first = ws.read_with(cx, |w, _| {
        let row = &w.sidebar_model.rows[0];
        EntryKey::new(&row.top, &row.id)
    });
    let list = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let l = w.tree_list().expect("shown");
            (l.bounds(), l.offset().y)
        })
    };
    let (bounds, top) = list(cx);
    let from = at_row(&ws, cx, &first);
    let edge = point(from.x, bounds.bottom() - px(6.));
    hold(&ws, cx, from, edge);
    let (_, scrolled) = list(cx);
    assert!(scrolled < top, "scrolled down: {scrolled:?}");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESK);
    let (_, still) = list(cx);
    draw(cx, &ws, DESK);
    assert_eq!(list(cx).1, still, "nothing moves once the drag is over");
    up(&ws, cx, edge);
}

/// Draws until the carried one, let go over nothing, has flown back to its place.
fn fly_back(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..120 {
        if !ws.read_with(cx, |w, _| w.has_card_drag()) {
            return;
        }
        draw(cx, ws, DESK);
    }
    panic!("it is still flying back");
}

#[gpui::test]
fn esc_or_letting_go_elsewhere_cancels_and_a_click_opens(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Beta", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let (beta, dest) = (key(&ws, cx, "Beta.md"), key(&ws, cx, "Dest"));

    let (from, to) = (at_row(&ws, cx, &beta), at_row(&ws, cx, &dest));
    hold(&ws, cx, from, to);
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESK);
    assert!(!carrying(&ws, cx));
    assert!(lit(&ws, cx).is_empty());
    up(&ws, cx, to);
    assert!(root.join("Beta.md").exists(), "Esc");

    drag(&ws, cx, from, point(px(900.), px(500.)));
    assert!(!carrying(&ws, cx), "let go over the note");
    fly_back(&ws, cx);
    assert!(root.join("Beta.md").exists(), "let go over the note");
    assert_eq!(undo_name(&ws, cx), None);

    let at = at_row(&ws, cx, &beta);
    down(&ws, cx, at);
    up(&ws, cx, at);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current.as_deref(), Some(beta.id()), "a click opens");
        assert!(!w.has_card_drag(), "nothing left armed");
    });
}

/// With a block selected in the open note, Esc puts the carried row back and leaves the note as it
/// is; with nothing carried the next Esc is the note's again.
#[gpui::test]
fn esc_during_a_row_drag_is_not_the_notes(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Dest/Keep"]);
    let (alpha, dest) = (key(&ws, cx, "Alpha.md"), key(&ws, cx, "Dest"));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("a note is open");
        ed.update(cx, |e, cx| {
            let block = e.core.doc.blocks[0].id;
            e.core.select_block(block);
            window.focus(&e.focus, cx);
        });
    });
    draw(cx, &ws, DESK);
    let selected = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("a note is open");
            ed.read(cx).core.in_block_mode()
        })
    };
    let (from, to) = (at_row(&ws, cx, &alpha), at_row(&ws, cx, &dest));
    hold(&ws, cx, from, to);
    assert!(carrying(&ws, cx) && selected(cx));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESK);
    assert!(!carrying(&ws, cx), "the row is put back");
    assert!(selected(cx), "the note is as it was");
    up(&ws, cx, to);
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESK);
    assert!(!selected(cx), "nothing is carried: the note's own Esc");
}

#[gpui::test]
fn a_card_drops_on_a_sidebar_folder_and_a_row_on_a_folder_card(cx: &mut TestAppContext) {
    let (ws, cx) = library(
        cx,
        &["Project/Alpha", "Project/Sub/Gamma", "Other/Delta", "Loose"],
    );
    let root = dir(&ws, cx);
    let (project, alpha, sub, other, loose) = (
        key(&ws, cx, "Project"),
        key(&ws, cx, "Project/Alpha.md"),
        key(&ws, cx, "Project/Sub"),
        key(&ws, cx, "Other"),
        key(&ws, cx, "Loose.md"),
    );
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(project.id(), window, cx)));
    draw(cx, &ws, DESK);

    let (from, to) = (at_card(&ws, cx, &alpha), at_row(&ws, cx, &other));
    drag(&ws, cx, from, to);
    assert!(
        root.join("Other/Alpha.md").exists(),
        "card onto the sidebar"
    );
    assert_eq!(undo_name(&ws, cx), Some("Move"));

    let (from, to) = (at_row(&ws, cx, &loose), at_card(&ws, cx, &sub));
    hold(&ws, cx, from, to);
    ws.read_with(cx, |w, _| assert!(w.card_drop_over(sub.id())));
    up(&ws, cx, to);
    assert!(
        root.join("Project/Sub/Loose.md").exists(),
        "row onto a card"
    );
}

/// Of three ticked cards one is a folder that cannot be moved, and one has a namesake where it goes:
/// it takes a free name beside it, as in the Finder, and both notes are kept.
#[cfg(unix)]
#[gpui::test]
fn ticked_cards_move_together_with_one_message_and_both_namesakes_kept(cx: &mut TestAppContext) {
    let (ws, cx) = library(
        cx,
        &[
            "Project/Alpha",
            "Project/Beta",
            "Project/Gamma",
            "Project/Held/Note",
            "Project/Sub/Gamma",
        ],
    );
    let root = dir(&ws, cx);
    std::fs::write(root.join("Project/Gamma.md"), "the one moved\n").expect("note");
    std::fs::write(root.join("Project/Sub/Gamma.md"), "the one there\n").expect("note");
    let [project, alpha, beta, gamma, held, sub] = [
        "Project",
        "Project/Alpha.md",
        "Project/Beta.md",
        "Project/Gamma.md",
        "Project/Held",
        "Project/Sub",
    ]
    .map(|rel| key(&ws, cx, rel));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(project.id(), window, cx)));
    ws.update(cx, |w, cx| {
        for card in [&alpha, &gamma, &held] {
            assert!(w.toggle_check(card));
        }
        cx.notify();
    });
    draw(cx, &ws, DESK);

    // an unticked card is not picked up
    let (from, to) = (at_card(&ws, cx, &beta), at_card(&ws, cx, &sub));
    hold(&ws, cx, from, to);
    assert!(!carrying(&ws, cx));
    up(&ws, cx, to);
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.batch.as_ref().map(Vec::len),
            Some(3),
            "ticks as they were"
        );
    });

    let mut guard = PermGuard::new();
    guard.freeze(&root.join("Project/Held"), 0o555);
    let (from, to) = (at_card(&ws, cx, &alpha), at_card(&ws, cx, &sub));
    hold(&ws, cx, from, to);
    assert!(cx.debug_bounds("drag-count").is_some(), "how many");
    assert!(cx.debug_bounds("drag-name").is_some(), "which one");
    up(&ws, cx, to);
    let says = |rel: &str, words: &str| {
        std::fs::read_to_string(root.join(rel)).is_ok_and(|t| t.ends_with(words))
    };
    assert!(root.join("Project/Sub/Alpha.md").exists());
    assert!(root.join("Project/Held/Note.md").exists(), "it stays");
    assert!(!root.join("Project/Gamma.md").exists());
    assert!(says("Project/Sub/Gamma.md", "the one there\n"));
    assert!(says("Project/Sub/Gamma (2).md", "the one moved\n"));
    assert_one_toast(cx, "Moved 2 of 3. ");
    ws.read_with(cx, |w, _| assert!(w.batch.is_none()));

    history(&ws, cx, "cmd-z");
    assert!(root.join("Project/Alpha.md").exists());
    assert!(says("Project/Gamma.md", "the one moved\n"), "its own name");
    assert!(says("Project/Sub/Gamma.md", "the one there\n"));
    assert!(!root.join("Project/Sub/Gamma (2).md").exists());
}

/// Esc puts a carried card back too, and takes nothing else with it: the ticks stay.
#[gpui::test]
fn esc_cancels_a_card_drag_and_keeps_the_ticks(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Project/Alpha", "Project/Beta", "Project/Sub/Keep"]);
    let root = dir(&ws, cx);
    let [project, alpha, beta, sub] = [
        "Project",
        "Project/Alpha.md",
        "Project/Beta.md",
        "Project/Sub",
    ]
    .map(|rel| key(&ws, cx, rel));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(project.id(), window, cx)));
    for ticked in [false, true] {
        if ticked {
            ws.update(cx, |w, cx| {
                assert!(w.toggle_check(&alpha));
                assert!(w.toggle_check(&beta));
                cx.notify();
            });
        }
        draw(cx, &ws, DESK);
        let (from, to) = (at_card(&ws, cx, &alpha), at_card(&ws, cx, &sub));
        hold(&ws, cx, from, to);
        assert!(carrying(&ws, cx), "ticked {ticked}");
        cx.simulate_keystrokes("escape");
        draw(cx, &ws, DESK);
        assert!(!carrying(&ws, cx), "ticked {ticked}");
        up(&ws, cx, to);
        assert!(root.join("Project/Alpha.md").exists(), "ticked {ticked}");
        assert_eq!(undo_name(&ws, cx), None);
        let ticks = ws.read_with(cx, |w, _| w.batch.as_ref().map(Vec::len));
        assert_eq!(ticks, ticked.then_some(2), "the ticks stay");
    }
}

#[gpui::test]
fn one_undo_takes_back_every_ticked_card(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Project/Alpha", "Project/Beta", "Project/Sub/Keep"]);
    let root = dir(&ws, cx);
    let (project, alpha, beta, sub) = (
        key(&ws, cx, "Project"),
        key(&ws, cx, "Project/Alpha.md"),
        key(&ws, cx, "Project/Beta.md"),
        key(&ws, cx, "Project/Sub"),
    );
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(project.id(), window, cx)));
    ws.update(cx, |w, cx| {
        assert!(w.toggle_check(&alpha));
        assert!(w.toggle_check(&beta));
        cx.notify();
    });
    draw(cx, &ws, DESK);
    let (from, to) = (at_card(&ws, cx, &alpha), at_card(&ws, cx, &sub));
    drag(&ws, cx, from, to);
    assert!(root.join("Project/Sub/Alpha.md").exists());
    assert!(root.join("Project/Sub/Beta.md").exists());
    assert_one_toast(cx, "Moved 2 notes to Sub");

    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(root.join("Project/Alpha.md").exists());
    assert!(root.join("Project/Beta.md").exists());
}

/// 移动到 of `rows`, onto `into`: its writes wait until the app is next let run.
fn move_to(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    rows: &[&EntryKey],
    into: &EntryKey,
) {
    let rows: Vec<EntryKey> = rows.iter().map(|k| (*k).clone()).collect();
    ws.update(cx, |w, cx| w.move_keys(&rows, Some(into.clone()), cx));
}

/// ⌘Z or ⌘⇧Z with the keys on the window, as after a move.
fn history(ws: &Entity<Workspace>, cx: &mut VisualTestContext, keys: &str) {
    cx.run_until_parked();
    cx.update(|window, cx| ws.update(cx, |w, cx| window.focus(&w.focus, cx)));
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Which of `files` are on disk under `root`.
fn there<'a>(root: &std::path::Path, files: &[&'a str]) -> Vec<&'a str> {
    files
        .iter()
        .copied()
        .filter(|f| root.join(f).exists())
        .collect()
}

/// What is at the top level of main folder `top`, in the sidebar's order.
fn at_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext, top: &str) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        let row = crate::shared_store::top_row(top);
        let mut rows: Vec<_> = w
            .entries
            .iter()
            .filter(|e| e.meta.parent.as_ref() == Some(&row))
            .collect();
        rows.sort_by_key(|e| (e.meta.place(), &e.id));
        rows.iter().map(|e| e.meta.rel.clone()).collect()
    })
}

/// None is refused: they go back to where they were among the others, and again after a Redo.
#[gpui::test]
fn several_notes_of_a_main_folder_come_back_to_their_places(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Beta", "Gamma", "Delta", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let [alpha, gamma, delta, dest] =
        ["Alpha.md", "Gamma.md", "Delta.md", "Dest"].map(|rel| key(&ws, cx, rel));
    let first = at_top(&ws, cx, dest.folder());
    move_to(&ws, cx, &[&delta, &alpha, &gamma], &dest);
    cx.run_until_parked();

    let all = [
        "Alpha.md",
        "Gamma.md",
        "Delta.md",
        "Dest/Alpha.md",
        "Dest/Gamma.md",
        "Dest/Delta.md",
    ];
    for _ in 0..2 {
        assert_eq!(there(&root, &all), all[3..]);
        history(&ws, cx, "cmd-z");
        assert_eq!(there(&root, &all), all[..3]);
        assert_eq!(at_top(&ws, cx, dest.folder()), first);
        history(&ws, cx, "cmd-shift-z");
    }
    assert_eq!(there(&root, &all), all[3..]);
}

/// Beta is in a folder that cannot be changed, so it cannot leave it.
#[cfg(unix)]
#[gpui::test]
fn undo_after_a_refusal_takes_back_the_notes_that_moved_and_redo_moves_them_again(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = library(cx, &["Alpha", "Held/Beta", "Gamma", "Delta", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let [alpha, beta, gamma, delta, dest] =
        ["Alpha.md", "Held/Beta.md", "Gamma.md", "Delta.md", "Dest"].map(|rel| key(&ws, cx, rel));
    let first = at_top(&ws, cx, dest.folder());
    let mut guard = PermGuard::new();
    guard.freeze(&root.join("Held"), 0o555);
    move_to(&ws, cx, &[&alpha, &beta, &gamma, &delta], &dest);
    cx.run_until_parked();

    let all = [
        "Alpha.md",
        "Held/Beta.md",
        "Gamma.md",
        "Delta.md",
        "Dest/Alpha.md",
        "Dest/Beta.md",
        "Dest/Gamma.md",
        "Dest/Delta.md",
    ];
    let moved = [
        "Held/Beta.md",
        "Dest/Alpha.md",
        "Dest/Gamma.md",
        "Dest/Delta.md",
    ];
    assert_eq!(there(&root, &all), moved);
    assert_one_toast(cx, "Moved 3 of 4. ");

    history(&ws, cx, "cmd-z");
    assert_eq!(there(&root, &all), all[..4]);
    assert_eq!(at_top(&ws, cx, dest.folder()), first);
    history(&ws, cx, "cmd-shift-z");
    assert_eq!(there(&root, &all), moved);
}

#[cfg(unix)]
#[gpui::test]
fn a_move_refused_whole_offers_no_undo(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Held/Alpha", "Held/Beta", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let [alpha, beta, dest] =
        ["Held/Alpha.md", "Held/Beta.md", "Dest"].map(|rel| key(&ws, cx, rel));
    let mut guard = PermGuard::new();
    guard.freeze(&root.join("Held"), 0o555);
    move_to(&ws, cx, &[&alpha, &beta], &dest);
    cx.run_until_parked();
    assert_one_toast(cx, "Couldn't move these notes. ");
    assert_eq!(undo_name(&ws, cx), None);
    let all = ["Held/Alpha.md", "Held/Beta.md"];
    assert_eq!(there(&root, &all), all);
}

#[gpui::test]
fn between_two_main_folders_undo_takes_back_what_went_with_a_folders_contents(
    cx: &mut TestAppContext,
) {
    let (ws, cx, [a, b]) = two_mains(cx);
    let main_b = key_in(&ws, cx, "b", "");
    let [note, one, sub, two] =
        ["Note.md", "One.md", "Sub", "Two.md"].map(|rel| key_in(&ws, cx, "a", rel));
    let first = at_top(&ws, cx, note.folder());
    move_to(&ws, cx, &[&note, &one, &sub, &two], &main_b);
    cx.run_until_parked();

    let all = ["Note.md", "One.md", "Sub/Keep.md", "Two.md"];
    let read = |at: PathBuf| std::fs::read_to_string(at).unwrap();
    // all four went: a's Note.md is beside b's
    let moved = |a: &PathBuf, b: &PathBuf| {
        assert!(there(a, &all).is_empty());
        assert_eq!(there(b, &all), all);
        assert!(read(b.join("Note.md")).ends_with("from b\n"));
        assert!(read(b.join("Note (2).md")).ends_with("from a\n"));
    };
    moved(&a, &b);

    history(&ws, cx, "cmd-z");
    assert_eq!(there(&a, &all), all);
    assert_eq!(there(&b, &all), ["Note.md"]);
    assert!(!b.join("Note (2).md").exists());
    assert!(read(a.join("Note.md")).ends_with("from a\n"));
    assert_eq!(at_top(&ws, cx, note.folder()), first);
    history(&ws, cx, "cmd-shift-z");
    moved(&a, &b);
}

/// The open note's comments and Connections are asked for in the main folder it is in now.
#[gpui::test]
fn between_two_main_folders_the_open_note_is_followed(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_mains(cx);
    let [one, main_b] = [("a", "One.md"), ("b", "")].map(|(m, rel)| key_in(&ws, cx, m, rel));
    ws.update_in(cx, |w, window, cx| w.open(one.id(), window, cx));
    cx.run_until_parked();
    move_to(&ws, cx, &[&one], &main_b);
    cx.run_until_parked();
    let now = key_in(&ws, cx, "b", "One.md");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current_entry().map(|e| e.key()), Some(now.clone()));
        assert_eq!(w.reader.top.as_deref(), Some(now.folder()));
        assert_eq!(w.reader.path.as_deref(), Some("One.md"));
    });
}

/// Beta's folder cannot be changed while the first move is made, and can by the second.
#[cfg(unix)]
#[gpui::test]
fn a_move_queued_behind_a_refused_one_undoes_from_where_its_pages_really_were(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = library(
        cx,
        &["Alpha", "Held/Beta", "Gamma", "Dest/Keep", "Other/Keep"],
    );
    let root = dir(&ws, cx);
    let [alpha, beta, gamma, dest, other] =
        ["Alpha.md", "Held/Beta.md", "Gamma.md", "Dest", "Other"].map(|rel| key(&ws, cx, rel));
    let mut guard = PermGuard::new();
    guard.freeze(&root.join("Held"), 0o555);
    // the second is asked for before anything of the first has landed
    move_to(&ws, cx, &[&alpha, &beta], &dest);
    move_to(&ws, cx, &[&beta, &gamma], &other);
    // the first move's message comes before the second's first write is made
    while toasts(cx).is_empty() {
        assert!(cx.executor().tick(), "the first move is answered");
    }
    assert_one_toast(cx, "Moved 1 of 2. ");
    guard.thaw();
    cx.run_until_parked();

    let all = [
        "Alpha.md",
        "Held/Beta.md",
        "Gamma.md",
        "Dest/Alpha.md",
        "Dest/Beta.md",
        "Other/Beta.md",
        "Other/Gamma.md",
    ];
    assert_eq!(
        there(&root, &all),
        ["Dest/Alpha.md", "Other/Beta.md", "Other/Gamma.md"]
    );
    assert_one_toast(cx, "Moved 1 of 2. ");

    history(&ws, cx, "cmd-z");
    assert_eq!(
        there(&root, &all),
        ["Held/Beta.md", "Gamma.md", "Dest/Alpha.md"]
    );
    history(&ws, cx, "cmd-z");
    assert_eq!(there(&root, &all), all[..3]);
}

/// The window narrowed until the sidebar is a drawer, and the drawer slid in.
fn drawer_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    draw(cx, ws, NARROW);
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    draw(cx, ws, NARROW);
    crate::clock::advance(std::time::Duration::from_millis(600));
    draw(cx, ws, NARROW);
}

fn drawer_is_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, _| w.mobile.drawer)
}

#[gpui::test]
fn in_a_narrow_window_a_row_of_the_drawer_drags_into_a_folder(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Dest/Keep"]);
    let root = dir(&ws, cx);
    let (alpha, dest) = (key(&ws, cx, "Alpha.md"), key(&ws, cx, "Dest"));
    drawer_open(&ws, cx);
    let (from, to) = (at_row(&ws, cx, &alpha), at_row(&ws, cx, &dest));

    // Esc drops the drag, not the drawer.
    hold(&ws, cx, from, to);
    assert!(carrying(&ws, cx) && !lit(&ws, cx).is_empty());
    cx.simulate_keystrokes("escape");
    redraw(&ws, cx);
    assert!(!carrying(&ws, cx) && drawer_is_open(&ws, cx));
    up(&ws, cx, to);
    assert!(root.join("Alpha.md").exists(), "Esc");

    // Over the dimmed note nothing takes it.
    drag(&ws, cx, from, point(px(600.), px(500.)));
    fly_back(&ws, cx);
    assert!(root.join("Alpha.md").exists() && drawer_is_open(&ws, cx));

    drag(&ws, cx, from, to);
    assert!(root.join("Dest/Alpha.md").exists(), "moved");
    assert!(drawer_is_open(&ws, cx), "the drawer stays, showing it");
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(root.join("Alpha.md").exists(), "undone from the drawer");
}
