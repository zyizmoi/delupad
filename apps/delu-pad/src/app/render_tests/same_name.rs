//! Two folders that each hold a "Note 00.md" give it one id (docs/spec/note-identity.md): the note
//! that was clicked is the one opened, and only its file is written.

use super::draw;
use super::editor::recovery_files_with;
use crate::app::{View, Workspace};
use crate::shared_store::{SharedStore, top_row};
use crate::store::EntryKey;
use delu_doc::editor::core::{Pos, Selection, TITLE};
use delu_doc::model::{Block, Document, RichText};
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use std::path::PathBuf;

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

/// The row of "a" (0) or "b" (1) for the file `name`.
fn row(ws: &Entity<Workspace>, cx: &mut VisualTestContext, folder: usize, name: &str) -> EntryKey {
    let end = ["a", "b"][folder];
    ws.read_with(cx, |w, _| {
        let at = |e: &&crate::store::Entry| {
            e.meta.rel == name && w.store.top_path(&e.top).is_some_and(|p| p.ends_with(end))
        };
        w.entries.iter().find(at).expect("listed").key()
    })
}

/// A click on `key`'s row.
fn click(ws: &Entity<Workspace>, cx: &mut VisualTestContext, key: &EntryKey) {
    ws.update_in(cx, |w, window, cx| w.open_entry(key, window, cx));
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// Types `text` at the end of the note's last line.
fn type_at_end(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        let last = e.core.doc.blocks.last().expect("a line").id;
        e.core.caret_to_end_of(last);
        e.replace_text_in_range(None, text, window, cx);
    });
    cx.run_until_parked();
}

/// A change to the open note of one folder lands there and nowhere near the other folder's note
/// of the same name.
#[gpui::test]
fn a_change_arriving_in_one_note_of_a_name_leaves_the_other_alone(cx: &mut TestAppContext) {
    let (ws, cx, [a, b]) = two_folders(cx, |_| {});
    let in_a = row(&ws, cx, 0, "Note 00.md");
    click(&ws, cx, &in_a);
    type_at_end(&ws, cx, " typed");
    save(&ws, cx);
    std::fs::write(b.join("Note 00.md"), "from b, changed\n").expect("another program");
    std::fs::write(a.join("Note 00.md"), "a new top\n\nfrom a typed\n").expect("another program");
    ws.update_in(cx, |w, window, cx| {
        let on = window.window_handle().window_id();
        w.refresh_external(Some(on), cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1500));
    cx.run_until_parked();
    type_at_end(&ws, cx, " more");
    save(&ws, cx);
    assert_eq!(file(&a), "a new top\n\nfrom a typed more\n");
    assert_eq!(file(&b), "from b, changed\n");
}

fn save(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| assert!(w.flush(cx), "saved"));
    cx.run_until_parked();
}

/// Each row opens its own folder's note, what is typed goes into that file only, and only that
/// row is marked.
#[gpui::test]
fn the_clicked_note_is_the_one_opened_and_saved(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    assert_eq!(a.id(), b.id(), "one id in both");

    click(&ws, cx, &b);
    type_at_end(&ws, cx, " second");
    save(&ws, cx);
    assert_eq!(file(&dirs[0]), "from a\n");
    assert!(
        file(&dirs[1]).contains("from b second"),
        "{}",
        file(&dirs[1])
    );
    ws.read_with(cx, |w, _| {
        let marked: Vec<&str> = w
            .sidebar_model
            .rows
            .iter()
            .filter(|r| w.current.as_deref() == Some(r.id.as_str()) && w.is_open_row(r))
            .map(|r| r.top.as_str())
            .collect();
        assert_eq!(marked, [b.folder()]);
    });

    // Straight from one to the other, typed and not yet saved.
    type_at_end(&ws, cx, " more");
    click(&ws, cx, &a);
    type_at_end(&ws, cx, " first");
    save(&ws, cx);
    assert!(
        file(&dirs[0]).contains("from a first"),
        "{}",
        file(&dirs[0])
    );
    assert!(!file(&dirs[0]).contains("second"), "{}", file(&dirs[0]));
    assert!(file(&dirs[1]).contains("second more"), "{}", file(&dirs[1]));
    assert!(!file(&dirs[1]).contains("first"), "{}", file(&dirs[1]));
    // Undo in the second does not reach into the first.
    click(&ws, cx, &b);
    let shown = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("open")
            .read(cx)
            .core
            .doc
            .plain_text()
    });
    assert!(
        shown.contains("from b") && !shown.contains("from a"),
        "{shown}"
    );
}

/// A second window on the other folder's note, then a move of an unrelated note between folders:
/// both keep saving to their own files.
#[gpui::test]
fn a_second_window_and_a_move_leave_the_open_note_in_its_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            std::fs::write(dir.join("Other.md"), "other\n").expect("note");
        }
    });
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    let other = row(&ws, cx, 0, "Other.md");
    click(&ws, cx, &b);
    type_at_end(&ws, cx, " one");

    let mut app = cx.cx.clone();
    let (ws2, cx2) = app.add_window_view(Workspace::new);
    let mut cx2 = cx2.clone();
    cx2.run_until_parked();
    click(&ws2, &mut cx2, &a);
    type_at_end(&ws2, &mut cx2, " two");
    save(&ws2, &mut cx2);
    type_at_end(&ws, cx, " three");
    save(&ws, cx);
    assert!(file(&dirs[0]).contains("from a two"), "{}", file(&dirs[0]));
    assert!(
        file(&dirs[1]).contains("from b one three"),
        "{}",
        file(&dirs[1])
    );

    let target = top_row(b.folder());
    ws.update(cx, |w, cx| {
        w.move_docs(&[other.id().to_string()], Some(target), cx);
    });
    cx.run_until_parked();
    type_at_end(&ws, cx, " four");
    save(&ws, cx);
    assert!(file(&dirs[1]).contains("three four"), "{}", file(&dirs[1]));
    assert!(!file(&dirs[0]).contains("four"), "{}", file(&dirs[0]));
}

/// A version restored goes into the clicked note's own file, and typing goes on there.
#[gpui::test]
fn a_restored_version_stays_in_its_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    type_at_end(&ws, cx, " kept");
    save(&ws, cx);
    ws.update(cx, |w, _| {
        assert!(w.store.save_version_now(b.id()).expect("a version"));
    });
    type_at_end(&ws, cx, " later");
    save(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.open_history(b.id(), window, cx);
        let history = w.history.as_mut().expect("History is open");
        let oldest = history.versions.last().expect("a version").name.clone();
        history.selected = Some(oldest);
        w.restore_selected(window, cx);
        w.close_history(cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    type_at_end(&ws, cx, " after");
    save(&ws, cx);
    assert_eq!(file(&dirs[0]), "from a\n");
    assert!(!file(&dirs[1]).contains("later"), "{}", file(&dirs[1]));
    assert!(file(&dirs[1]).contains("after"), "{}", file(&dirs[1]));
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
    type_at_end(&ws, cx, " typed");
    type_at_end(&other, other_cx, " typed");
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

/// Lists again and forgets which folder each id was found in, one way and then the other: what
/// the clicked note is saved to must not move with it.
fn relist(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, _| {
        w.store.list();
        w.store.moved_across();
    });
}

/// A background save that finds its own file changed outside merges it in the clicked note's
/// folder, whatever was listed meanwhile.
#[gpui::test]
fn a_merge_after_a_background_save_stays_in_its_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    type_at_end(&ws, cx, " typed");
    ws.update(cx, |w, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    relist(&ws, cx);
    std::fs::write(dirs[1].join("Note 00.md"), "changed outside\n").expect("written");
    // Past the pause a change to the paragraph being written waits for.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(file(&dirs[0]), "from a\n");
    assert!(file(&dirs[1]).contains("outside"), "{}", file(&dirs[1]));
}

/// The rename a background save owes names the clicked note, not its namesake.
#[gpui::test]
fn a_rename_owed_by_a_background_save_never_names_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        let end = e.core.doc.title.text.len();
        e.core.sel = Selection::caret(Pos::new(TITLE, end));
        e.replace_text_in_range(None, " typed", window, cx);
    });
    ws.update(cx, |w, cx| {
        w.finish_title(cx);
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    relist(&ws, cx);
    cx.run_until_parked();
    assert_eq!(
        file(&dirs[0]),
        "from a\n",
        "the other folder's note keeps its name"
    );
    assert!(
        !dirs[1].join("Note 00.md").exists(),
        "the clicked one is renamed"
    );
}

/// Going to the background may be the last a phone hears of the app: a save that fails there
/// still leaves the typed words on disk.
#[cfg(unix)]
#[gpui::test]
fn a_refused_save_going_to_the_background_leaves_a_recovery_copy(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    type_at_end(&ws, cx, " typed");
    let mode = |m| std::fs::set_permissions(&dirs[1], std::fs::Permissions::from_mode(m));
    mode(0o555).expect("read-only");
    ws.update_in(cx, |w, window, cx| w.flush_on_window_inactive(window, cx));
    mode(0o755).expect("writable again");
    assert!(!recovery_files_with("typed").is_empty());
}

/// Trash is one list, the last deleted first whichever folder it was in, and each row says when.
#[gpui::test]
fn the_trash_of_two_folders_is_newest_first_and_says_when(cx: &mut TestAppContext) {
    let (ws, cx, _dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.update_in(cx, |w, window, cx| {
        w.delete_docs(&[a.id().to_string()], window, cx)
    });
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        let one = w.store.list_trash().first().expect("in the Trash").clone();
        let at = |deleted| {
            let mut t = one.clone();
            t.deleted = deleted;
            t
        };
        w.store.merge_trash(a.folder(), vec![at(20), at(10)]);
        let all = w.store.merge_trash(b.folder(), vec![at(30), at(5)]);
        let order: Vec<u64> = all.iter().map(|t| t.deleted).collect();
        assert_eq!(order, [30, 20, 10, 5]);
    });
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(
        cx.debug_bounds("trash-deleted").is_some(),
        "no time on the row"
    );
}
