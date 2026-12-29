//! A note moved to another main folder, while open, is shown as if it had just been opened there:
//! the library in front, the Connections panel with its quoted line and count, Back and Forward.

use super::a11y::{listen, said};
use super::{draw, draw_until_graph_built};
use crate::app::Workspace;
use crate::shared_store::{SharedStore, top_row};
use crate::store::EntryKey;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::path::PathBuf;

const DESK: (f32, f32) = (1440., 900.);

/// A window over main folders "Garden" (Trees, and Water which links to it) and "Work".
fn garden_and_work(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, [PathBuf; 2]) {
    crate::test_state::fresh(cx);
    let root = delu_doc::test_dir::test_dir("delu-moved-connections");
    let dirs = [root.join("Garden"), root.join("Work")];
    for dir in &dirs {
        std::fs::create_dir_all(dir).expect("temp library");
    }
    std::fs::write(dirs[0].join("Trees.md"), "About trees.\n").expect("note");
    std::fs::write(dirs[0].join("Water.md"), "See [[Trees]] before digging.\n").expect("note");
    std::fs::write(dirs[1].join("Other.md"), "Something else.\n").expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let store = SharedStore::with_top_folders(delu_doc::top_folders::TopFolders::transient());
        for dir in &dirs {
            store.add_folder(dir).expect("added");
        }
        cx.set_global(store);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (ws, cx, dirs)
}

fn note(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == rel);
        e.expect("listed").key()
    })
}

/// The main folder named `name`, as a move's target.
fn folder(ws: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let top = w.store.shown_tops().into_iter().find(|t| t.1 == name);
        let key = top.expect("a main folder").0;
        EntryKey::new(&key, &top_row(&key))
    })
}

fn open(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) {
    let key = note(ws, cx, rel);
    ws.update_in(cx, |w, window, cx| w.open_entry(&key, window, cx));
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

fn move_to(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rels: &[&str], into: &str) {
    let rows: Vec<EntryKey> = rels.iter().map(|rel| note(ws, cx, rel)).collect();
    let into = folder(ws, cx, into);
    ws.update(cx, |w, cx| w.move_keys(&rows, Some(into), cx));
    cx.run_until_parked();
}

/// What a screen reader gets of the window once the graph is at rest.
fn heard(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    // the graph looks at which notes there are once a move has settled
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    draw(cx, ws, DESK);
    draw_until_graph_built(cx, ws, DESK);
    listen(cx, ws, DESK);
    said(cx)
        .into_iter()
        .map(|s| s.name)
        .filter(|n| !n.is_empty())
        .collect()
}

/// The front library, and every line of the panel that is about the link.
fn shown(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, Vec<String>) {
    let lines = heard(ws, cx)
        .into_iter()
        .filter(|n| {
            [
                "Water",
                "before digging",
                "onnection",
                "Links",
                "Nothing here",
            ]
            .iter()
            .any(|part| n.contains(part))
        })
        .collect();
    let front = ws.read_with(cx, |w, _| {
        let active = w.store.active_top();
        let top = w
            .store
            .shown_tops()
            .into_iter()
            .find(|t| Some(&t.0) == active.as_ref());
        top.map(|t| t.1).unwrap_or_default()
    });
    (front, lines)
}

fn assert_linked(seen: &(String, Vec<String>), front: &str) {
    assert_eq!(seen.0, front, "the library in front: {seen:#?}");
    let has = |part: &str| seen.1.iter().any(|n| n.contains(part));
    assert!(has("before digging"), "the quoted line: {seen:#?}");
    assert!(!has("Nothing here"), "the panel lists Water: {seen:#?}");
}

#[gpui::test]
fn the_panel_is_the_same_after_the_open_note_moves_to_another_main_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = garden_and_work(cx);
    open(&ws, cx, "Trees.md");
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    let before = shown(&ws, cx);
    assert_linked(&before, "Garden");

    move_to(&ws, cx, &["Trees.md"], "Work");
    assert!(dirs[1].join("Trees.md").exists(), "moved");
    let after = shown(&ws, cx);
    assert_linked(&after, "Work");
    assert_eq!(after.1.len(), before.1.len(), "{before:#?}\n{after:#?}");

    cx.update(|window, cx| ws.update(cx, |w, cx| window.focus(&w.focus, cx)));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(dirs[0].join("Trees.md").exists(), "undone");
    assert_eq!(shown(&ws, cx), before);
}

#[gpui::test]
fn a_panel_opened_after_the_move_of_several_notes_lists_the_links(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = garden_and_work(cx);
    open(&ws, cx, "Trees.md");
    move_to(&ws, cx, &["Trees.md", "Water.md"], "Work");
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    let water = std::fs::read_to_string(dirs[1].join("Water.md")).expect("moved");
    assert_eq!(water, "See [Trees](Trees.md) before digging.\n");
    assert_linked(&shown(&ws, cx), "Work");

    cx.update(|window, cx| ws.update(cx, |w, cx| window.focus(&w.focus, cx)));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    let water = std::fs::read_to_string(dirs[0].join("Water.md")).expect("back");
    assert_eq!(water, "See [[Trees]] before digging.\n");
    assert_linked(&shown(&ws, cx), "Garden");
}

#[gpui::test]
fn back_reaches_a_note_moved_to_another_main_folder(cx: &mut TestAppContext) {
    let (ws, cx, _) = garden_and_work(cx);
    open(&ws, cx, "Trees.md");
    open(&ws, cx, "Water.md");
    move_to(&ws, cx, &["Trees.md"], "Work");
    cx.update(|window, cx| ws.update(cx, |w, cx| window.focus(&w.focus, cx)));
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-["
    } else {
        "alt-left"
    });
    cx.run_until_parked();
    let work = folder(&ws, cx, "Work");
    let trees = note(&ws, cx, "Trees.md");
    assert_eq!(trees.folder(), work.folder());
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.open_note_key(),
            Some(trees),
            "Back to Trees, at its new place"
        );
    });
}
