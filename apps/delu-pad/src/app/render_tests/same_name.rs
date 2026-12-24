//! Two folders that each hold a "Note 00.md" give it one id (docs/spec/note-identity.md): until the
//! open note knows its folder, nothing is written through the other one.

use super::draw;
use crate::app::{Confirm, SaveStatus, Workspace};
use crate::shared_store::SharedStore;
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use std::path::PathBuf;
use std::time::Duration;

const DESK: (f32, f32) = (1360., 900.);

/// A window over folders "a" and "b", each with a "Note 00.md" saying which it is.
fn two_folders(
    cx: &mut TestAppContext,
    before: impl Fn(&std::path::Path),
) -> (Entity<Workspace>, &mut VisualTestContext, [PathBuf; 2]) {
    crate::test_state::fresh(cx);
    let root = delu_doc::test_dir::test_dir("delu-same-name");
    let dirs = [root.join("a"), root.join("b")];
    for (dir, text) in dirs.iter().zip(["from a\n", "from b\n"]) {
        std::fs::create_dir_all(dir).expect("temp library");
        std::fs::write(dir.join("Note 00.md"), text).expect("note");
        before(dir);
    }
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
    cx.run_until_parked();
    (ws, cx, dirs)
}

fn file(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("Note 00.md")).expect("the note's file")
}

/// The note is open, the folder its id answers changes, and the person types on: the save is
/// refused with the usual choices, both files stay and the typed text stays in the window.
#[gpui::test]
fn a_save_refused_for_a_namesake_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let id = ws.read_with(cx, |w, _| {
        let note = w.entries.iter().find(|e| e.meta.rel == "Note 00.md");
        note.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    let shown = editor.read_with(cx, |e, _| e.core.doc.plain_text());
    // Turn the guess to the folder whose note is not on screen.
    ws.update(cx, |w, _| {
        if shown.contains("from a") {
            w.store.list();
        } else {
            w.store.moved_across();
        }
    });
    editor.update_in(cx, |e, window, cx| {
        e.replace_text_in_range(None, "typed", window, cx)
    });
    for _ in 0..6 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert_eq!(file(&dirs[0]), "from a\n");
    assert_eq!(file(&dirs[1]), "from b\n");
    let held = editor.read_with(cx, |e, _| {
        format!("{} {}", e.core.doc.title.text, e.core.doc.plain_text())
    });
    assert!(held.contains("typed"), "{held}");
    ws.update(cx, |w, cx| {
        assert!(matches!(w.status, SaveStatus::Failed(_)));
        assert!(!w.save_before(cx, |_, _, _| {}), "nothing is left behind");
        assert!(matches!(w.confirm, Some(Confirm::SaveFailed)));
    });
}

/// Two folders' notes of one name in the Trash: one row's "Delete for good" cannot say which, so it
/// deletes neither; emptying the Trash takes both.
#[gpui::test]
fn delete_for_good_never_takes_a_namesake(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        let mut s = delu_doc::store::Store::open_top_folder(dir).expect("library");
        let id = s.list()[0].id.clone();
        s.delete(&id, None).expect("to the Trash");
    });
    let id = ws.update(cx, |w, _| {
        w.trash = w.store.list_trash();
        assert_eq!(w.trash.len(), 2);
        assert_eq!(w.trash[0].id, w.trash[1].id);
        w.trash[0].id.clone()
    });
    ws.update(cx, |w, cx| w.purge_doc(&id, cx));
    cx.run_until_parked();
    ws.update(cx, |w, _| assert_eq!(w.store.list_trash().len(), 2));
    ws.update(cx, |w, cx| w.empty_trash(cx));
    cx.run_until_parked();
    ws.update(cx, |w, _| assert_eq!(w.store.list_trash().len(), 0));
}
