//! Two folders that each hold a "Note 00.md" give it one id (docs/spec/note-identity.md): until the
//! open note knows its folder, nothing is written through the other one.

use super::draw;
use super::editor::recovery_files_with;
use crate::app::{Confirm, SaveStatus, Workspace};
use crate::shared_store::SharedStore;
use delu_doc::editor::core::{Pos, Selection, TITLE};
use delu_doc::model::{Block, Document, RichText};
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

/// Refused for a namesake: the dialog's own button saves a copy, and both files stay.
#[gpui::test]
fn the_dialog_for_a_namesake_saves_a_copy(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let (_, home) = open_note(&ws, cx);
    turn_away(&ws, cx, home);
    type_at_end(&ws, cx, false);
    let notes = ws.update_in(cx, |w, window, cx| {
        let notes = w.entries.len();
        assert!(!w.save_before(cx, |_, _, _| {}));
        assert!(w.save_refused_for_namesake());
        w.confirm_ok(window, cx);
        notes
    });
    cx.run_until_parked();
    ws.update(cx, |w, _| assert_eq!(w.entries.len(), notes + 1));
    assert_eq!(file(&dirs[0]), "from a\n");
    assert_eq!(file(&dirs[1]), "from b\n");
}

/// Two windows on a DocxXML page with words to save at a system quit: both save; neither is
/// refused because the other let go of the opened text.
#[gpui::test]
fn a_quit_with_two_windows_on_a_page_saves_both(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            let mut s = delu_doc::store::Store::open_top_folder(dir).expect("library");
            let page = Document {
                title: RichText::plain("Paper"),
                blocks: vec![Block::text("page")],
                ..Default::default()
            };
            s.create_from(&page).expect("page");
        }
    });
    let id = ws.read_with(cx, |w, _| {
        let page = w.entries.iter().find(|e| e.title == "Paper");
        page.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let mut app = cx.cx.clone();
    let (other, other_cx) = app.add_window_view(Workspace::new);
    other_cx.run_until_parked();
    other.update_in(other_cx, |w, window, cx| w.open(&id, window, cx));
    other_cx.run_until_parked();
    type_at_end(&ws, cx, false);
    type_at_end(&other, other_cx, false);
    ws.update(cx, |w, cx| w.before_quit(cx));
    other.update(other_cx, |w, cx| w.before_quit(cx));
    assert!(recovery_files_with("typed").is_empty());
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

/// Opens "Note 00": its id, and which folder's note is on screen (0: "a").
fn open_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, usize) {
    let id = ws.read_with(cx, |w, _| {
        let note = w.entries.iter().find(|e| e.meta.rel == "Note 00.md");
        note.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    cx.run_until_parked();
    draw(cx, ws, DESK);
    let home = on_screen(ws, cx);
    (id, home)
}

fn on_screen(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    let text = ws.read_with(cx, |w, cx| {
        let editor = w.editor.as_ref().expect("open");
        editor.read(cx).core.doc.plain_text()
    });
    usize::from(text.contains("from b"))
}

/// Turns the guess for the id to the folder whose note is not on screen.
fn turn_away(ws: &Entity<Workspace>, cx: &mut VisualTestContext, home: usize) {
    ws.update(cx, |w, _| {
        if home == 0 {
            w.store.list();
        } else {
            w.store.moved_across();
        }
    });
}

/// Types " typed" at the end of the first paragraph, or of the title.
fn type_at_end(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: bool) {
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        let (block, at) = if title {
            (TITLE, e.core.doc.title.text.len())
        } else {
            let first = &e.core.doc.blocks[0];
            (first.id, first.text.len())
        };
        e.core.sel = Selection::caret(Pos::new(block, at));
        e.replace_text_in_range(None, " typed", window, cx);
    });
}

/// A background save that finds its own file changed outside merges what it finds by the id
/// alone: the merge must not land in the folder the id has come to answer meanwhile.
#[gpui::test]
fn a_merge_after_a_background_save_stays_in_its_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let (id, home) = open_note(&ws, cx);
    let other = 1 - home;
    let before = file(&dirs[other]);
    type_at_end(&ws, cx, false);
    ws.update(cx, |w, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    turn_away(&ws, cx, home);
    // The other note is read meanwhile, as a second window on it would.
    ws.update(cx, |w, _| {
        w.store.load_for_edit(&id, false).expect("read");
    });
    std::fs::write(dirs[home].join("Note 00.md"), "changed outside\n").expect("written");
    cx.run_until_parked();
    assert_eq!(file(&dirs[other]), before);
}

/// The rename a background save owes is made by the id alone: it must not name the other note.
#[gpui::test]
fn a_rename_owed_by_a_background_save_never_names_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let (_, home) = open_note(&ws, cx);
    type_at_end(&ws, cx, true);
    ws.update(cx, |w, cx| {
        w.finish_title(cx);
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    turn_away(&ws, cx, home);
    cx.run_until_parked();
    assert!(
        dirs[1 - home].join("Note 00.md").exists(),
        "the other folder's note keeps its name"
    );
}

/// Reload is the way out of a refusal: once is enough, and the note then on screen saves again.
#[gpui::test]
fn one_reload_after_a_refusal_lets_the_note_save_again(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let (_, mut home) = open_note(&ws, cx);
    // Twice, so that the guess is turned each way.
    for round in 0..2 {
        turn_away(&ws, cx, home);
        type_at_end(&ws, cx, false);
        ws.update_in(cx, |w, window, cx| {
            assert!(!w.flush(cx), "round {round}: refused");
            w.resolve_save_failed(false, window, cx);
        });
        cx.run_until_parked();
        home = on_screen(&ws, cx);
        type_at_end(&ws, cx, false);
        ws.update(cx, |w, cx| {
            assert!(w.flush(cx), "round {round}: saves after Reload");
        });
        assert!(file(&dirs[0]).starts_with("from a"), "round {round}");
        assert!(file(&dirs[1]).starts_with("from b"), "round {round}");
    }
}

/// Going to the background may be the last a phone hears of the app: a save refused there still
/// leaves the typed words on disk.
#[gpui::test]
fn a_refused_save_going_to_the_background_leaves_a_recovery_copy(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let (_, home) = open_note(&ws, cx);
    turn_away(&ws, cx, home);
    type_at_end(&ws, cx, false);
    ws.update_in(cx, |w, window, cx| w.flush_on_window_inactive(window, cx));
    assert!(!recovery_files_with("typed").is_empty());
}
