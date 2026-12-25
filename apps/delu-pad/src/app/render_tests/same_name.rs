//! Two folders that each hold a "Note 00.md" give it one id (docs/spec/note-identity.md): the note
//! that was clicked is the one opened, and only its file is written.

use super::draw;
use super::editor::recovery_files_with;
use crate::app::{Merge, View, Workspace};
use crate::nav_history::Dir;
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

/// A further window of the same app.
fn another_window(cx: &VisualTestContext) -> (Entity<Workspace>, VisualTestContext) {
    let mut app = cx.cx.clone();
    let (ws, cx) = app.add_window_view(Workspace::new);
    cx.run_until_parked();
    (ws, cx.clone())
}

/// The note each window has open, in the order the windows opened.
fn open_notes(cx: &VisualTestContext) -> Vec<Option<EntryKey>> {
    let app = cx.cx.clone();
    app.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Workspace>())
            .filter_map(|w| w.update(cx, |w, _, _| w.open_note_key()).ok())
            .collect()
    })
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

    let (ws2, mut cx2) = another_window(cx);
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
        assert!(
            w.store
                .save_version_now(&w.store.key(b.id()))
                .expect("a version")
        );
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
    let (first, second) = ws.update(cx, |w, _| {
        w.trash = w.store.list_trash();
        assert_eq!(w.trash.len(), 2);
        assert_eq!(w.trash[0].id, w.trash[1].id);
        (w.trash[0].key(), w.trash[1].key())
    });
    ws.update(cx, |w, cx| w.purge_row(&first, cx));
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        let left = w.store.list_trash();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].key(), second, "the namesake is still there");
    });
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

/// The names of the notes on disk in `dir`.
fn notes(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("temp library")
        .filter_map(|f| f.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
}

/// Delete on the second row, with the first open, trashes the second only; undone, the second
/// is the one that comes back.
#[gpui::test]
fn delete_on_a_row_never_takes_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    click(&ws, cx, &a);
    ws.update_in(cx, |w, window, cx| {
        w.ask_delete_row(&b, cx);
        w.confirm_ok(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(notes(&dirs[0]), ["Note 00.md"]);
    assert_eq!(file(&dirs[0]), "from a\n");
    assert_eq!(notes(&dirs[1]), Vec::<String>::new());

    ws.update_in(cx, |w, window, cx| {
        let root = w.focus.clone();
        window.focus(&root, cx);
    });
    draw(cx, &ws, DESK);
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(file(&dirs[0]), "from a\n");
    assert_eq!(file(&dirs[1]), "from b\n");
}

/// A checked row in 批量管理 is its own folder's: the namesake is not deleted with it.
#[gpui::test]
fn a_checked_row_deletes_its_own_folders_note(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    ws.update_in(cx, |w, window, cx| {
        w.batch = Some(vec![b.clone()]);
        w.batch_top = Some(b.folder().to_string());
        w.ask_batch_delete(cx);
        w.confirm_ok(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(file(&dirs[0]), "from a\n");
    assert_eq!(notes(&dirs[1]), Vec::<String>::new());
}

/// Pin, Duplicate, Copy Path and Rename on the second row, with the first open, reach the second
/// only.
#[gpui::test]
fn a_rows_menu_acts_on_its_own_note(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    click(&ws, cx, &a);

    ws.update(cx, |w, cx| w.toggle_pin_row(&b, cx));
    ws.read_with(cx, |w, _| {
        let pinned = |k| w.entry_at(k).expect("listed").meta.pinned;
        assert!(pinned(&b) && !pinned(&a));
        let path = w.disk_path(&b).expect("on disk");
        assert!(path.ends_with("b/Note 00.md"), "{}", path.display());
    });

    ws.update_in(cx, |w, window, cx| w.duplicate_row(&b, window, cx));
    cx.run_until_parked();
    assert_eq!(notes(&dirs[0]), ["Note 00.md"]);
    let copies = notes(&dirs[1]);
    assert_eq!(copies.len(), 2, "{copies:?}");

    click(&ws, cx, &a);
    ws.update_in(cx, |w, window, cx| {
        w.start_rename_row(&b, window, cx);
        let field = w.rename.as_ref().expect("a field").field.clone();
        field.update(cx, |f, cx| f.set_text("Renamed", cx));
        w.finish_rename(true, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(notes(&dirs[0]), ["Note 00.md"]);
    assert_eq!(file(&dirs[0]), "from a\n");
    assert!(dirs[1].join("Renamed.md").exists(), "{:?}", notes(&dirs[1]));
    assert!(
        !dirs[1].join("Note 00.md").exists(),
        "{:?}",
        notes(&dirs[1])
    );
}

/// F2 with the keyboard on the second row renames that row, though the first is the one open.
#[gpui::test]
fn the_keys_act_on_the_row_they_are_on(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    click(&ws, cx, &a);
    ws.update_in(cx, |w, window, cx| {
        w.set_tree_cursor(b.folder(), b.id());
        w.focus_tree(window, cx);
    });
    draw(cx, &ws, DESK);
    cx.simulate_keystrokes("f2");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.rename.as_ref().map(|r| &r.row), Some(&b));
    });
}

/// With both in Trash, Restore and Delete for good take the row that was picked.
#[gpui::test]
fn trash_takes_the_row_that_was_picked(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        let mut s = delu_doc::store::Store::open_top_folder(dir).expect("library");
        let id = s.list()[0].id.clone();
        s.delete(&id, None).expect("to the Trash");
    });
    let (first, second) = ws.update(cx, |w, _| {
        w.trash = w.store.list_trash();
        let of = |end: &str| {
            let at = |t: &&crate::store::TrashEntry| {
                w.store.top_path(&t.top).is_some_and(|p| p.ends_with(end))
            };
            w.trash.iter().find(at).expect("in Trash").key()
        };
        (of("a"), of("b"))
    });
    ws.update(cx, |w, cx| w.restore_row(&second, cx));
    cx.run_until_parked();
    assert_eq!(notes(&dirs[0]), Vec::<String>::new());
    assert_eq!(file(&dirs[1]), "from b\n");
    ws.update(cx, |w, cx| w.purge_row(&first, cx));
    cx.run_until_parked();
    ws.update(cx, |w, _| assert_eq!(w.store.list_trash().len(), 0));
    assert_eq!(file(&dirs[1]), "from b\n");
}

/// Every byte kept under `dir`, comments and all, as text.
fn kept(dir: &std::path::Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return std::fs::read(dir).map_or_else(
            |_| String::new(),
            |b| String::from_utf8_lossy(&b).into_owned(),
        );
    };
    entries.flatten().map(|e| kept(&e.path())).collect()
}

/// With the second of two "Note 00.md" open after the first, a check sends the second folder's
/// words and none of the first's, and a comment on it is kept in the second folder.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_and_a_comment_stay_in_the_rows_folder(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        let mark = if dir.ends_with("a") { "ALPHA" } else { "BRAVO" };
        let note = format!("The {mark} harbour plan costs too much.\n");
        std::fs::write(dir.join("Note 00.md"), note).expect("note");
        let other = format!("An earlier {mark} note about the harbour.\n");
        std::fs::write(dir.join("Other.md"), other).expect("note");
    });
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    click(&ws, cx, &b);
    let first = kept(&dirs[0]);

    let log = super::check_nav::recording_bridge_with(&ws, cx, delu_ai::MockLlm::new());
    ws.update(cx, |w, cx| {
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader_check_me(cx);
    });
    super::ai::pump_sync(cx);
    let sent: Vec<String> = log.calls().into_iter().map(|c| c.text).collect();
    assert!(
        sent.iter().any(|t| t.contains("BRAVO harbour plan")),
        "{sent:?}"
    );
    assert!(sent.iter().all(|t| !t.contains("ALPHA")), "{sent:?}");

    draw(cx, &ws, (1440., 900.));
    super::ai::own_comment_on(&ws, cx, "harbour");
    super::ai::pump_sync(cx);
    assert!(kept(&dirs[1]).contains("my own words"));
    assert!(!kept(&dirs[0]).contains("my own words"));
    assert_eq!(
        kept(&dirs[0]).len(),
        first.len(),
        "nothing written in the other folder"
    );
}

fn shown(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        let editor = w.editor.as_ref().expect("open").read(cx);
        editor.core.doc.plain_text()
    })
}

/// Back and Forward tell the two apart: each returns to the one that was on screen.
#[gpui::test]
fn back_and_forward_return_to_the_right_one_of_two(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    click(&ws, cx, &b);

    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    draw(cx, &ws, DESK);
    assert!(shown(&ws, cx).contains("from a"), "{}", shown(&ws, cx));
    ws.update_in(cx, |w, window, cx| w.go(Dir::Forward, window, cx));
    draw(cx, &ws, DESK);
    assert!(shown(&ws, cx).contains("from b"), "{}", shown(&ws, cx));
}

/// Reads only the note of folder `read` (0: "a", 1: "b"), quits and launches again: what is
/// on screen then.
fn restarted_after_reading(cx: &mut TestAppContext, read: usize) -> String {
    // The first launch opens no note, so the one clicked is the only one with a time on it.
    let start_on_folders = |start_folder| {
        let mut prefs = crate::settings::prefs();
        prefs.start_folder = start_folder;
        crate::settings::set_prefs_for_test(prefs);
    };
    let (ws, cx, _) = two_folders(cx, |_| start_on_folders(true));
    let rows = [0, 1].map(|folder| row(&ws, cx, folder, "Note 00.md"));
    click(&ws, cx, &rows[read]);
    save(&ws, cx);

    // Quit writes when the note was read, and the next launch opens the folders under the
    // same keys.
    let folders = ws.update(cx, |w, cx| {
        assert!(w.flush_view_state(cx), "written");
        rows.each_ref()
            .map(|key| delu_doc::top_folders::TopFolderEntry {
                key: key.folder().to_owned(),
                path: w.store.top_path(key.folder()).expect("open"),
                bookmark: None,
                added: 0,
            })
    });
    start_on_folders(false);
    cx.update(|_, cx| {
        let tops = delu_doc::top_folders::TopFolders::open(folders.into(), true);
        cx.set_global(SharedStore::with_top_folders(tops));
        // As a launch does: the folder last read in is in front again.
        crate::settings::restore_front(cx);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    shown(&ws, cx)
}

/// A restart opens the note that was read last, in whichever of the two folders it is.
#[gpui::test]
fn a_restart_opens_the_one_read_last(cx: &mut TestAppContext) {
    let shown = restarted_after_reading(cx, 1);
    assert!(shown.contains("from b"), "{shown}");
}

#[gpui::test]
fn a_restart_opens_the_first_folders_note_when_that_was_read(cx: &mut TestAppContext) {
    let shown = restarted_after_reading(cx, 0);
    assert!(shown.contains("from a"), "{shown}");
}

/// Two subfolders of one name each unfold alone, and each page shows its own notes.
#[gpui::test]
fn same_named_subfolders_keep_their_own_notes(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        std::fs::create_dir_all(dir.join("Daily")).expect("subfolder");
        let name = if dir.ends_with("a") { "Mon" } else { "Tue" };
        std::fs::write(dir.join("Daily").join(format!("{name}.md")), "a day\n").expect("note");
    });
    let a = row(&ws, cx, 0, "Daily");
    let b = row(&ws, cx, 1, "Daily");
    assert_eq!(a.id(), b.id(), "one id in both");

    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.expanded.clear();
        w.expanded.insert(a.clone());
        cx.notify();
    });
    draw(cx, &ws, DESK);
    let listed = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.sidebar_model
                .rows
                .iter()
                .map(|r| (r.top.clone(), r.title.to_string(), r.open))
                .collect::<Vec<_>>()
        })
    };
    let rows = listed(&ws, cx);
    let of = |top: &str, title: &str| {
        rows.iter()
            .find(|r| r.0 == top && r.1 == title)
            .map(|r| r.2)
    };
    assert_eq!(of(a.folder(), "Daily"), Some(true), "{rows:?}");
    assert_eq!(of(b.folder(), "Daily"), Some(false), "{rows:?}");
    assert!(of(a.folder(), "Mon").is_some(), "{rows:?}");
    assert!(!rows.iter().any(|r| r.1 == "Tue"), "{rows:?}");

    for (key, own) in [(&a, "Mon"), (&b, "Tue")] {
        ws.update_in(cx, |w, window, cx| w.open_key(key, window, cx));
        cx.run_until_parked();
        draw(cx, &ws, DESK);
        let page: Vec<String> = ws.read_with(cx, |w, _| {
            w.level_entries(Some(key.id()))
                .iter()
                .map(|e| e.title.to_string())
                .collect()
        });
        assert_eq!(page, [own]);
    }
}

/// A link in a note opens the note of that id in the same folder.
#[gpui::test]
fn a_link_stays_in_its_notes_folder(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        let text = if dir.ends_with("a") {
            "other a\n"
        } else {
            "other b\n"
        };
        std::fs::write(dir.join("Other.md"), text).expect("note");
    });
    let b = row(&ws, cx, 1, "Note 00.md");
    let other = row(&ws, cx, 1, "Other.md");
    click(&ws, cx, &b);
    ws.update_in(cx, |w, window, cx| w.open_linked(other.id(), window, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(shown(&ws, cx).contains("other b"), "{}", shown(&ws, cx));
}

/// Rows are being ticked on the first folder's page and the second folder's page is opened: its
/// note has the same id, and ticking it must not reach the first folder's.
#[gpui::test]
fn a_tick_in_the_other_folder_never_takes_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    let page = |note: &EntryKey| EntryKey::new(note.folder(), &top_row(note.folder()));
    // What "Batch manage" in a folder page's menu sets, and then the other folder's row.
    ws.update_in(cx, |w, window, cx| {
        assert!(w.open_folder(&page(&a), window, cx));
        w.batch = Some(Vec::new());
        w.batch_top = Some(a.folder().to_string());
        assert!(w.open_folder(&page(&b), window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, DESK);

    ws.update_in(cx, |w, window, cx| {
        w.card_click_entry(&b, window, cx);
        w.ask_batch_delete(cx);
        w.confirm_ok(window, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        notes(&dirs[0]),
        ["Note 00.md"],
        "the first folder's note was never ticked"
    );
}

/// The earlier note named on a card opens from the folder of the note that carries the card.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_cards_earlier_note_opens_in_its_own_folder(cx: &mut TestAppContext) {
    let (ws, cx, _dirs) = two_folders(cx, |dir| {
        let mark = if dir.ends_with("a") { "ALPHA" } else { "BRAVO" };
        let other = format!("An earlier {mark} note about the harbour.\n");
        std::fs::write(dir.join("Other.md"), other).expect("note");
    });
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    super::check_nav::recording_bridge_with(&ws, cx, delu_ai::MockLlm::new());
    ws.update(cx, |w, cx| {
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader_check_me(cx);
    });
    super::ai::pump_sync(cx);
    ws.read_with(cx, |w, _| {
        let bridge = w.reader.bridge.as_ref().expect("the reader's mirror");
        let source = delu_annot::NoteId::new("Other.md");
        assert_eq!(bridge.note_path(&source).as_deref(), Some("Other.md"));
    });

    ws.update_in(cx, |w, window, cx| {
        w.reader_open_source("Other.md", "harbour", window, cx);
    });
    cx.run_until_parked();

    let shown = ws.read_with(cx, |w, cx| {
        let editor = w.editor.as_ref().expect("open").read(cx);
        editor.core.doc.plain_text()
    });
    assert!(shown.contains("BRAVO"), "{shown}");
}

/// A card shows its own note's words, whichever of the two was opened last.
#[gpui::test]
fn a_card_shows_its_own_notes_words(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let words = ws.read_with(cx, |w, _| [w.card_words(&a), w.card_words(&b)]);
    assert!(words[0].contains("from a"), "{words:?}");
    assert!(words[1].contains("from b"), "{words:?}");
}

/// Reading mode is set on the open note's row, not its namesake's.
#[gpui::test]
fn reading_mode_stays_with_the_open_note(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    ws.update_in(cx, |w, window, cx| w.set_mode(true, window, cx));
    cx.run_until_parked();
    let reading =
        |key: &EntryKey| ws.read_with(cx, |w, _| w.entry_at(key).is_some_and(|e| e.meta.reading));
    assert_eq!([reading(&a), reading(&b)], [false, true]);
}

/// A press that waits on a look at the local server is dropped when the namesake is on screen by
/// then: its text was never asked about.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_waiting_press_never_checks_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, DESK);
    click(&ws, cx, &b);
    super::check_nav::recording_bridge_with(&ws, cx, delu_ai::MockLlm::new());
    let pressed_in = |top: &str, cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| {
            w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
            let note_key = w.reader.note_key().expect("a note").to_owned();
            let provider =
                crate::delu_settings::effective_provider(&crate::settings::prefs().reader);
            let window = cx.entity().downgrade();
            cx.global_mut::<crate::delu_settings::ReaderUi>()
                .press_recheck = Some(crate::delu_settings::PressRecheck {
                kind: crate::delu_reader::CheckKind::Whole,
                probe_gen: 0,
                started_ms: crate::delu_reader::clock::now_ms(),
                note_key,
                top: Some(top.to_owned()),
                provider,
                window,
            });
            w.shell.check_at.set(None);
            w.reader_after_models_looked(cx);
            w.shell.check_at.get().is_some()
        })
    };
    assert!(!pressed_in(a.folder(), cx), "pressed on the namesake");
    assert!(pressed_in(b.folder(), cx), "pressed on this note");
}

/// A link names its folder, and that folder's note opens.
#[gpui::test]
fn a_delu_link_opens_the_folder_it_names(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    let url = delu_doc::app_url::Target::Doc {
        top: Some(b.folder().to_owned()),
        doc: b.id().to_owned(),
        block: None,
    }
    .to_url();
    ws.update_in(cx, |w, window, cx| w.open_link(&url, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(shown(&ws, cx).contains("from b"), "{}", shown(&ws, cx));
}

/// A link whose folder no longer has the note opens it where it is, when one folder has it.
#[gpui::test]
fn a_delu_link_finds_a_note_its_folder_no_longer_has(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            std::fs::write(dir.join("Other.md"), "other a\n").expect("note");
        }
    });
    let other = row(&ws, cx, 0, "Other.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let url = delu_doc::app_url::Target::Doc {
        top: Some(b.folder().to_owned()),
        doc: other.id().to_owned(),
        block: None,
    }
    .to_url();
    ws.update_in(cx, |w, window, cx| w.open_link(&url, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(shown(&ws, cx).contains("other a"), "{}", shown(&ws, cx));
}

/// An id with no folder that two folders have opens neither, from a link or a mention.
#[gpui::test]
fn an_id_in_two_folders_opens_none(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.update_in(cx, |w, window, cx| {
        // No note in front: nothing says which folder is meant.
        (w.current, w.editor) = (None, None);
        let url = delu_doc::app_url::Target::Doc {
            top: None,
            doc: b.id().to_owned(),
            block: None,
        };
        w.open_link(&url.to_url(), window, cx);
        assert_eq!(w.current, None, "a link");
        w.open_linked(b.id(), window, cx);
        assert_eq!(w.current, None, "a mention");
    });
}

/// A note moved into a folder that has one of its name keeps both: it takes a free name, stays
/// open there, what is typed goes into it, and Undo puts it back under its own name.
#[gpui::test]
fn a_move_beside_a_namesake_keeps_both_and_undoes(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    let moved = dirs[1].join("Note 00 (2).md");
    let text = |p: &std::path::Path| std::fs::read_to_string(p).expect("a note");
    click(&ws, cx, &a);
    // Not saved yet when it is moved.
    type_at_end(&ws, cx, " typed");
    ws.update(cx, |w, cx| {
        let into = EntryKey::new(b.folder(), &top_row(b.folder()));
        w.move_keys(std::slice::from_ref(&a), Some(into), cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    // The message names the note that moved, not its namesake.
    let said = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        said.iter().any(|t| t.ends_with("as “Note 00 (2)”")),
        "{said:?}"
    );
    assert_eq!(file(&dirs[1]), "from b\n");
    assert!(text(&moved).contains("from a typed"), "{}", text(&moved));
    assert!(!dirs[0].join("Note 00.md").exists());
    type_at_end(&ws, cx, " on");
    save(&ws, cx);
    assert!(text(&moved).contains("typed on"), "{}", text(&moved));
    assert_eq!(file(&dirs[1]), "from b\n");

    // The keys are the folders' once no note holds them.
    ws.update_in(cx, |w, window, cx| {
        window.focus(&w.focus, cx);
        w.capture_file_history(false, window, cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(file(&dirs[0]).contains("typed on"), "{}", file(&dirs[0]));
    assert!(!moved.exists());
    assert_eq!(file(&dirs[1]), "from b\n");
    assert!(shown(&ws, cx).contains("from a"), "{}", shown(&ws, cx));
    ws.read_with(cx, |w, _| assert_eq!(w.current.as_deref(), Some(a.id())));
}

/// A crumb and a new note stay in the folder of the note on screen, whichever "Daily" was last
/// looked at.
#[gpui::test]
fn a_crumb_and_a_new_note_stay_in_the_folder_on_screen(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        std::fs::create_dir_all(dir.join("Daily")).expect("subfolder");
        std::fs::write(dir.join("Daily").join("Log.md"), "a day\n").expect("note");
    });
    let first = row(&ws, cx, 0, "Daily");
    let daily = row(&ws, cx, 1, "Daily");
    assert_eq!(first.id(), daily.id(), "one id in both");
    let log = row(&ws, cx, 1, "Daily/Log.md");
    let count = |dir: &PathBuf| notes(&dir.join("Daily")).len();

    // The first folder's page was looked at, then a note of the second's is read.
    let look = |cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| w.open_key(&first, window, cx));
        cx.run_until_parked();
        click(&ws, cx, &log);
    };
    look(cx);
    ws.update_in(cx, |w, window, cx| w.open_above(daily.id(), window, cx));
    cx.run_until_parked();
    let at = ws.read_with(cx, |w, _| w.store.key(daily.id()));
    assert_eq!(at, daily, "the crumb");

    look(cx);
    ws.update_in(cx, |w, window, cx| w.new_doc(window, cx));
    cx.run_until_parked();
    cx.simulate_input("a");
    cx.run_until_parked();
    save(&ws, cx);
    assert_eq!((count(&dirs[0]), count(&dirs[1])), (1, 2), "the new note");
}

/// What Delu said of one note is not shown on its namesake, and a check out on one does not show
/// the other as being read.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_read_and_its_trouble_stay_with_their_note(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, DESK);
    click(&ws, cx, &a);
    super::check_nav::recording_bridge_with(&ws, cx, delu_ai::MockLlm::new());
    let why = "could not read it";
    ws.update(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.set_trouble_at(&key, why.to_owned());
        w.seed_run_for_test(&key);
    });
    let said = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            assert!(w.reader.note_key().is_some(), "a note");
            (w.reader.error().map(str::to_owned), w.reader.reading())
        })
    };

    click(&ws, cx, &b);
    let (line, reading) = said(cx);
    assert_ne!(line.as_deref(), Some(why), "said of the other");
    assert!(!reading, "the other is being read");

    click(&ws, cx, &a);
    assert_eq!(said(cx), (Some(why.to_owned()), true));
}

/// With one of the two open in each window, a keystroke in one neither shows in the other nor
/// leaves it with something to save.
#[gpui::test]
fn typing_in_one_window_leaves_the_namesakes_window_alone(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let (ws2, mut cx2) = another_window(cx);
    click(&ws2, &mut cx2, &a);

    type_at_end(&ws, cx, " typed");
    let text = shown(&ws2, &mut cx2);
    assert!(text.contains("from a") && !text.contains("typed"), "{text}");
    ws2.read_with(&cx2, |w, _| {
        assert!(!w.unsaved, "nothing to save");
    });
    save(&ws, cx);
    assert_eq!(file(&dirs[0]), "from a\n");
}

/// "Restored that version · Undo" stays on screen while the namesake is typed in elsewhere.
#[gpui::test]
fn an_undo_message_outlives_typing_in_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let (ws2, mut cx2) = another_window(cx);
    click(&ws2, &mut cx2, &a);
    ws2.update(&mut cx2, |w, _| w.restore_undo_up = true);
    type_at_end(&ws, cx, " typed");
    ws2.read_with(&cx2, |w, _| assert!(w.restore_undo_up));
}

/// One file open through two nested folders, and a third folder's note under the id it has in the
/// inner one: a new title goes to the file's two rows and windows, not to the third.
#[gpui::test]
fn a_title_typed_through_nested_folders_never_names_a_third_note(cx: &mut TestAppContext) {
    let (_, cx, dirs) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            std::fs::create_dir_all(dir.join("in")).expect("subfolder");
            std::fs::write(dir.join("in").join("Note 00.md"), "inner\n").expect("note");
        }
    });
    cx.update(|_, cx| {
        let store = cx.global::<SharedStore>().clone();
        store.add_folder(&dirs[0].join("in")).expect("added");
    });
    let (outer, mut outer_cx) = another_window(cx);
    let (inner, mut inner_cx) = another_window(cx);
    let (third, mut third_cx) = another_window(cx);
    let through_outer = row(&outer, &mut outer_cx, 0, "in/Note 00.md");
    let through_inner = outer.read_with(&outer_cx, |w, _| {
        let in_inner = |top: &str| w.store.top_path(top).is_some_and(|p| p.ends_with("in"));
        let entry = w
            .entries
            .iter()
            .find(|e| e.meta.rel == "Note 00.md" && in_inner(&e.top));
        entry.expect("listed").key()
    });
    let b = row(&third, &mut third_cx, 1, "Note 00.md");
    assert_eq!(through_inner.id(), b.id(), "one id in both");
    click(&inner, &mut inner_cx, &through_inner);
    click(&third, &mut third_cx, &b);
    click(&outer, &mut outer_cx, &through_outer);

    let editor = outer.read_with(&outer_cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(&mut outer_cx, |e, window, cx| {
        let end = e.core.doc.title.text.len();
        e.core.sel = Selection::caret(Pos::new(TITLE, end));
        e.replace_text_in_range(None, " typed", window, cx);
    });
    outer_cx.run_until_parked();
    let title = |w: &Workspace, key: &EntryKey| w.entry_at(key).expect("listed").title.to_string();
    inner.read_with(&inner_cx, |w, _| {
        assert_eq!(title(w, &through_inner), "Note 00 typed");
        assert!(w.unsaved, "the same file");
    });
    third.read_with(&third_cx, |w, _| {
        assert_eq!(title(w, &b), "Note 00");
        assert!(!w.unsaved, "nothing to save");
    });
}

/// A file of the first folder that is not text does not stop the second folder's note under the
/// same id from being saved, and keeps its badge.
#[gpui::test]
fn a_namesake_that_is_not_text_never_stops_a_save(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            let bytes = [0xff, 0xfe, b'#', 0, b'x', 0];
            std::fs::write(dir.join("Note 00.md"), bytes).expect("note");
        }
    });
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.read_with(cx, |w, _| {
        let refused: Vec<&str> = w.refused.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(refused, [b.id()], "the first folder's");
    });
    click(&ws, cx, &b);
    type_at_end(&ws, cx, " typed");
    save(&ws, cx);
    assert!(
        file(&dirs[1]).contains("from b typed"),
        "{}",
        file(&dirs[1])
    );

    // Changed outside and read in again: the other's file is still not text.
    std::fs::write(dirs[1].join("Note 00.md"), "from b outside\n").expect("written");
    ws.update(cx, |w, cx| w.refresh_external(None, cx));
    // It changes the line just typed in, so it lands at the writer's pause.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1500));
    cx.run_until_parked();
    assert!(shown(&ws, cx).contains("outside"), "{}", shown(&ws, cx));
    ws.read_with(cx, |w, _| assert_eq!(w.refused.len(), 1, "its badge"));
}

/// "Open in new window" opens the note this window shows, though its namesake was opened last in
/// another window.
#[gpui::test]
fn a_window_of_its_own_shows_the_note_it_was_asked_from(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    let (ws2, mut cx2) = another_window(cx);
    click(&ws2, &mut cx2, &b);
    ws.update_in(cx, |w, window, cx| w.open_current_in_new_window(window, cx));
    cx.run_until_parked();
    assert_eq!(open_notes(cx), [Some(a.clone()), Some(b), Some(a)]);
}

/// A note asked for by another part of the app gets its own window: the one showing its namesake
/// does not come forward for it.
#[gpui::test]
fn a_note_asked_for_is_never_answered_with_its_namesakes_window(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    let app = cx.cx.clone();
    app.update(|cx| crate::quick_note::show_document(b.clone(), None, cx));
    app.run_until_parked();
    assert_eq!(open_notes(cx), [Some(a.clone()), Some(b.clone())]);
    // Asked for again, that window is the one.
    app.update(|cx| crate::quick_note::show_document(b.clone(), None, cx));
    app.run_until_parked();
    assert_eq!(open_notes(cx), [Some(a), Some(b)]);
}

/// The Dock's "last note" is the one that was read last, not its namesake.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_last_note_is_the_one_that_was_read(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    let app = cx.cx.clone();
    app.update(|cx| {
        crate::quick_note::used(b.clone(), cx);
        crate::quick_note::open_last(cx);
    });
    app.run_until_parked();
    assert_eq!(open_notes(cx), [Some(a), Some(b)]);
}

/// Each folder's reminder is its own, whichever of the two notes is open.
#[gpui::test]
fn a_reminder_is_its_own_notes(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        let at = if dir.ends_with("a") { 1000 } else { 2000 };
        let text = format!(
            "<title>Due</title>\n<p><time expire-time=\"9000\" notify-time=\"{at}\" should-notify=\"true\">x</time></p>\n"
        );
        std::fs::write(dir.join("Due.xml"), text).expect("note");
    });
    let a = row(&ws, cx, 0, "Due.xml");
    let b = row(&ws, cx, 1, "Due.xml");
    assert_eq!(a.id(), b.id(), "one id in both");
    click(&ws, cx, &b);
    cx.update(|_, cx| cx.set_app_identity("app.delu.test", "Delupad"));
    ws.update(cx, |w, cx| w.check_reminders(0, 5000, cx));
    let mut posted: Vec<String> = cx
        .cx
        .delivered_system_notifications()
        .into_iter()
        .map(|n| n.tag.to_string())
        .collect();
    let tag = |key: &EntryKey, at| format!("reminder:{}:{}:{at}", key.folder(), key.id());
    let mut own = vec![tag(&a, 1000), tag(&b, 2000)];
    posted.sort();
    own.sort();
    assert_eq!(posted, own);
}

/// The arrows in the page width menu start from the open note's width, not its namesake's.
#[gpui::test]
fn the_width_keys_start_from_the_open_notes_width(cx: &mut TestAppContext) {
    use crate::store::PageWidth;
    let (ws, cx, _) = two_folders(cx, |_| {});
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    ws.update_in(cx, |w, window, cx| {
        w.set_page_width(PageWidth::Wide, cx);
        assert!(w.page_width_key("right", window, cx));
        assert_eq!(w.entry_at(&b).expect("listed").meta.width, PageWidth::Full);
    });
}

/// With the first folder's "Daily" on screen, a click on the second's opens that one: its folder
/// comes to the front, where a new note goes.
#[gpui::test]
fn a_click_on_the_other_folders_subfolder_opens_it(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        std::fs::create_dir_all(dir.join("Daily")).expect("subfolder");
        std::fs::write(dir.join("Daily").join("Log.md"), "a day\n").expect("note");
    });
    let a = row(&ws, cx, 0, "Daily");
    let b = row(&ws, cx, 1, "Daily");
    assert_eq!(a.id(), b.id(), "one id in both");
    for key in [&a, &b] {
        ws.update_in(cx, |w, window, cx| w.sidebar_click_row(key, window, cx));
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            assert_eq!(w.folder_page_key().as_ref(), Some(key));
            assert_eq!(w.store.active_top().as_deref(), Some(key.folder()));
            assert_eq!(w.creation_parent().as_ref(), Some(key));
        });
    }
}

/// "Also check on manual saves" reads the second folder's note though the first's file under the
/// same id is not text.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_namesake_that_is_not_text_never_stops_a_check_on_save(cx: &mut TestAppContext) {
    let (ws, cx, _) = two_folders(cx, |dir| {
        let text: &[u8] = if dir.ends_with("a") {
            &[0xff, 0xfe, b'#', 0, b'x', 0]
        } else {
            b"Cities keep copying the same parking quota from each other and nobody checks the \
              numbers, so every new cafe opens with more spaces than seats and the rent carries \
              the bill for all of us.\n"
        };
        std::fs::write(dir.join("Note 00.md"), text).expect("note");
    });
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &b);
    let log = super::check_nav::recording_bridge_with(&ws, cx, delu_ai::MockLlm::new());
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.on_save_check = true, cx);
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.window_active = true;
    });
    type_at_end(&ws, cx, " Every city, always.");
    ws.update(cx, |w, cx| {
        assert!(w.flush(cx), "saved");
        w.reader_after_save(cx);
    });
    super::ai::pump_sync(cx);
    crate::delu_reader::env::set_power_for_test(None);
    assert!(!log.calls().is_empty(), "read on save");
}

/// Undo on "Kept the first" puts back the note it was said of, though its namesake is on screen by
/// then.
#[gpui::test]
fn undoing_a_choice_of_versions_never_writes_the_namesake(cx: &mut TestAppContext) {
    let pair = "<!-- delu-clash -->\nOne here.\n<!-- delu-clash-also -->\nOne there.\n<!-- /delu-clash -->\n";
    let (ws, cx, dirs) = two_folders(cx, |dir| {
        if dir.ends_with("a") {
            std::fs::write(dir.join("Note 00.md"), pair).expect("note");
        }
    });
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    ws.update_in(cx, |w, window, cx| {
        w.resolve_clash(0, crate::editor::view::ClashChoice::KeepFirst, window, cx);
    });
    assert_eq!(file(&dirs[0]), "One here.\n");
    click(&ws, cx, &b);
    // As the toast's button calls it.
    ws.update_in(cx, |w, window, cx| w.undo_clash_text(&a, pair, window, cx));
    cx.run_until_parked();
    assert_eq!(file(&dirs[0]), pair);
    assert_eq!(file(&dirs[1]), "from b\n");
    assert!(shown(&ws, cx).contains("from b"), "{}", shown(&ws, cx));
}

/// Undo on "Merged changes made outside Delupad", the same way.
#[gpui::test]
fn undoing_a_merge_never_reaches_the_namesake(cx: &mut TestAppContext) {
    let (ws, cx, dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    click(&ws, cx, &a);
    type_at_end(&ws, cx, " typed");
    std::fs::write(dirs[0].join("Note 00.md"), "from a\n\noutside\n").expect("written");
    ws.update(cx, |w, cx| {
        assert_eq!(w.merge_refused_save(a.id(), false, cx), Merge::Landed)
    });
    let merged = file(&dirs[0]);
    assert!(
        merged.contains("typed") && merged.contains("outside"),
        "{merged}"
    );
    click(&ws, cx, &b);
    ws.update(cx, |w, cx| {
        w.undo_merge(&a, "from a typed\n".into(), merged, cx)
    });
    cx.run_until_parked();
    assert_eq!(file(&dirs[0]), "from a typed\n");
    assert_eq!(file(&dirs[1]), "from b\n");
    assert!(shown(&ws, cx).contains("from b"), "{}", shown(&ws, cx));
}

/// Trash is one list, the last deleted first whichever folder it was in, and each row says how long it has.
#[gpui::test]
fn the_trash_of_two_folders_is_newest_first_and_says_how_long(cx: &mut TestAppContext) {
    let (ws, cx, _dirs) = two_folders(cx, |_| {});
    let a = row(&ws, cx, 0, "Note 00.md");
    let b = row(&ws, cx, 1, "Note 00.md");
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(std::slice::from_ref(&a), window, cx)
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
        cx.debug_bounds("trash-goes-in").is_some(),
        "no time on the row"
    );
}
