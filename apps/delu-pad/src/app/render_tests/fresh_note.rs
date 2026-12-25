//! A new note before its first letter is a page in the window and nothing else: no file, no row,
//! nothing to clean up. The first letter makes the file, and no file that is there is touched.

use super::{draw, open_files, open_in_subfolder};
use crate::app::{View, Workspace};
use gpui::{Context, Entity, TestAppContext, VisualTestContext, Window};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const DESK: (f32, f32) = (1280., 800.);

fn act(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    cx.update(|window, app| ws.update(app, |w, cx| f(w, window, cx)));
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

fn library(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, PathBuf) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".into(), "# Parking\n\nWords.\n".into()),
            ("Rent".into(), "# Rent\n\nMore words.\n".into()),
        ],
    );
    draw(cx, &ws, DESK);
    let dir = ws.read_with(cx, |w, _| {
        let top = w.store.active_top().expect("a library");
        w.store.top_path(&top).expect("its folder")
    });
    (ws, cx, dir)
}

/// Every note file under `dir` with its bytes, the hidden library data left out.
fn on_disk(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).expect("a folder").flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).expect("inside");
                out.insert(
                    rel.to_string_lossy().into_owned(),
                    std::fs::read(&path).expect("a file"),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Time for a pause's save, and for the rename a finished title asks for.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
}

fn id_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == title)
            .map(|e| e.id.clone())
            .expect("listed")
    })
}

#[gpui::test]
fn a_new_note_left_empty_leaves_no_file_and_no_row(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    let (before, rows) = (on_disk(&dir), ws.read_with(cx, |w, _| w.entries.len()));
    let rent = id_of(&ws, cx, "Rent");
    for _ in 0..3 {
        cx.simulate_keystrokes("cmd-n");
        cx.run_until_parked();
        draw(cx, &ws, DESK);
        assert!(ws.read_with(cx, |w, _| w.fresh_note().is_some()));
        // Enter, a pause and a save say nothing either
        cx.simulate_keystrokes("enter enter cmd-s");
        settle(cx);
        act(&ws, cx, |w, window, cx| w.open(&rent, window, cx));
    }
    settle(cx);
    assert_eq!(on_disk(&dir), before, "not a file more, not a byte changed");
    assert_eq!(ws.read_with(cx, |w, _| w.entries.len()), rows);
}

#[gpui::test]
fn the_first_letter_makes_the_file_and_keeps_the_page(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    let before = on_disk(&dir);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let page = ws.read_with(cx, |w, _| w.editor.as_ref().expect("a page").entity_id());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("H");
    cx.run_until_parked();
    // no pause, no save: the letter is on disk
    let mut want = before.clone();
    want.insert("Untitled.md".into(), b"H\n".to_vec());
    assert_eq!(on_disk(&dir), want);
    cx.simulate_input("ello there");
    settle(cx);
    want.insert("Untitled.md".into(), b"Hello there\n".to_vec());
    assert_eq!(on_disk(&dir), want, "and it is saved like any note");
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.editor.as_ref().expect("a page").entity_id(),
            page,
            "the same page, so nothing moved under the writer"
        );
        assert!(w.reader.path.is_some(), "Delu has the note");
        assert!(w.entries.iter().any(|e| e.meta.rel == "Untitled.md"));
    });
}

#[gpui::test]
fn a_title_typed_and_left_at_once_names_the_file(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    let rent = id_of(&ws, cx, "Rent");
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    cx.simulate_input("Harbour wall");
    act(&ws, cx, |w, window, cx| w.open(&rent, window, cx));
    settle(cx);
    let files: Vec<String> = on_disk(&dir).into_keys().collect();
    assert_eq!(files, ["Harbour wall.md", "Parking.md", "Rent.md"]);
}

/// Another app writes `Untitled.md` between the press and the first letter: its file stays as it
/// is, and the new note takes the next name.
#[gpui::test]
fn a_new_note_never_takes_the_name_of_a_file_that_is_there(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    std::fs::write(dir.join("Untitled.md"), "Written elsewhere.\n").expect("the other app");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Mine");
    settle(cx);
    let files = on_disk(&dir);
    assert_eq!(files["Untitled.md"], b"Written elsewhere.\n");
    assert_eq!(files["Untitled (2).md"], b"Mine\n");
    assert_eq!(files.len(), 4);
}

#[gpui::test]
fn a_new_note_in_a_folder_that_went_is_written_at_the_top(cx: &mut TestAppContext) {
    let (ws, cx, dir) = open_in_subfolder(cx);
    draw(cx, &ws, DESK);
    let essays = id_of(&ws, cx, "Essays");
    act(&ws, cx, |w, window, cx| w.new_child(&essays, window, cx));
    act(&ws, cx, |w, _, _| {
        w.entries
            .edit()
            .retain(|e| e.id != essays && e.meta.parent.as_deref() != Some(essays.as_str()));
    });
    cx.simulate_input("Kept");
    settle(cx);
    assert!(
        on_disk(&dir).keys().any(|f| !f.contains('/')),
        "{:?}",
        on_disk(&dir).keys()
    );
}

/// The folder refuses the file: the words stay on the page and nothing goes past them, the
/// person is told once, and the next letter that can be written is.
#[cfg(unix)]
#[gpui::test]
fn a_new_note_that_cannot_be_written_keeps_its_words(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (ws, cx, dir) = library(cx);
    let before = on_disk(&dir);
    let rent = id_of(&ws, cx, "Rent");
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    cx.simulate_keystrokes("enter");
    let mode = |m: u32| {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).expect("the folder")
    };
    mode(0o555);
    cx.simulate_input("Words");
    cx.run_until_parked();
    let toasts = cx.update(|_, app| crate::design::toast::titles(app));
    act(&ws, cx, |w, window, cx| w.open(&rent, window, cx));
    let (held, text, asked, failed) = ws.read_with(cx, |w, cx| {
        (
            w.fresh_note().is_some(),
            w.editor
                .as_ref()
                .map(|e| e.read(cx).core.doc.plain_text())
                .unwrap_or_default(),
            w.confirm.is_some(),
            matches!(w.status, crate::app::SaveStatus::Failed(_)),
        )
    });
    mode(0o755);
    assert_eq!(
        toasts
            .iter()
            .filter(|t| t.contains("Could not create note"))
            .count(),
        1,
        "{toasts:?}"
    );
    assert!(held && failed, "the page is not left");
    assert_eq!(text, "Words");
    assert!(asked, "the person is asked what to do");
    assert_eq!(on_disk(&dir), before);

    act(&ws, cx, |w, window, cx| {
        w.confirm = None;
        w.resolve_save_failed(true, window, cx)
    });
    settle(cx);
    assert_eq!(on_disk(&dir)["Untitled.md"], b"Words\n");
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(rent),
        "then on to what was asked for"
    );
}

#[gpui::test]
fn back_from_a_new_note_is_the_note_before_it(cx: &mut TestAppContext) {
    let (ws, cx, _) = library(cx);
    let (parking, rent) = (id_of(&ws, cx, "Parking"), id_of(&ws, cx, "Rent"));
    act(&ws, cx, |w, window, cx| w.open(&parking, window, cx));
    act(&ws, cx, |w, window, cx| w.open(&rent, window, cx));
    let back = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        act(ws, cx, |w, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        });
        ws.read_with(cx, |w, _| w.current.clone())
    };
    // left empty
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert_eq!(back(&ws, cx), Some(rent.clone()));
    // Settings over it, and back to the same empty page
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    act(&ws, cx, |w, _, cx| w.show_view(View::Settings, cx));
    assert_eq!(back(&ws, cx), None);
    assert!(ws.read_with(cx, |w, _| w.view == View::Doc && w.fresh_note().is_some()));
    // written: one step in the history, the note itself
    cx.simulate_input("a");
    cx.run_until_parked();
    let made = ws.read_with(cx, |w, _| w.current.clone()).expect("a note");
    act(&ws, cx, |w, window, cx| w.open(&parking, window, cx));
    assert_eq!(back(&ws, cx), Some(made));
    assert_eq!(back(&ws, cx), Some(rent));
}

#[gpui::test]
fn undo_of_the_first_letter_keeps_the_note(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("a");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-z");
    settle(cx);
    assert!(
        on_disk(&dir).contains_key("Untitled.md"),
        "once made, a file is never taken away"
    );
}

/// Every way out of a new note, with files there that look like leftovers of one: an empty
/// `Untitled.md`, and one with words. Not one of them is emptied, renamed or taken away.
#[gpui::test]
fn no_way_out_of_a_new_note_touches_a_file_that_is_there(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".into(), "# Parking\n\nWords.\n".into()),
            ("Untitled".into(), String::new()),
            ("Untitled (2)".into(), "Words of an older one.\n".into()),
        ],
    );
    draw(cx, &ws, DESK);
    let dir = ws.read_with(cx, |w, _| {
        let top = w.store.active_top().expect("a library");
        w.store.top_path(&top).expect("its folder")
    });
    let before = on_disk(&dir);
    let parking = id_of(&ws, cx, "Parking");
    type Way = (
        &'static str,
        fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>),
    );
    let ways: [Way; 9] = [
        ("another note", |w, id, window, cx| w.open(id, window, cx)),
        ("back", |w, _, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        }),
        ("the trash", |w, _, _, cx| w.show_view(View::Trash, cx)),
        ("settings", |w, _, _, cx| w.show_view(View::Settings, cx)),
        ("a new note again", |w, _, window, cx| {
            w.create_doc(None, window, cx)
        }),
        ("a save", |w, _, _, cx| {
            w.flush(cx);
        }),
        ("a look at the disk", |w, _, _, cx| {
            w.entries.set(w.store.list());
            cx.notify();
        }),
        ("closing the window", |w, _, _, cx| {
            assert!(w.may_close(cx), "nothing to ask about");
        }),
        ("quitting", |w, _, _, cx| w.before_quit(cx)),
    ];
    for (way, leave) in ways {
        act(&ws, cx, |w, window, cx| w.open(&parking, window, cx));
        cx.simulate_keystrokes("cmd-n");
        cx.run_until_parked();
        draw(cx, &ws, DESK);
        assert!(ws.read_with(cx, |w, _| w.fresh_note().is_some()), "{way}");
        act(&ws, cx, |w, window, cx| leave(w, &parking, window, cx));
        settle(cx);
        assert_eq!(on_disk(&dir), before, "{way}");
    }
}

/// The same with a letter typed: one file more, and the others as they were.
#[gpui::test]
fn a_written_new_note_leaves_every_other_file_as_it_was(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    let before = on_disk(&dir);
    let rent = id_of(&ws, cx, "Rent");
    // a title another note has
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    cx.simulate_input("Parking");
    act(&ws, cx, |w, window, cx| w.open(&rent, window, cx));
    settle(cx);
    // words, and the app quits before a pause
    cx.simulate_keystrokes("cmd-n enter");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    cx.simulate_input("Last words");
    act(&ws, cx, |w, _, cx| w.before_quit(cx));
    let after = on_disk(&dir);
    for (name, bytes) in &before {
        assert_eq!(after.get(name), Some(bytes), "{name}");
    }
    assert_eq!(after.len(), before.len() + 2, "{:?}", after.keys());
    assert!(after.values().any(|b| b == b"Last words\n"));
}

/// Two windows, each with a new note: two files, neither over the other.
#[gpui::test]
fn new_notes_of_two_windows_are_two_files(cx: &mut TestAppContext) {
    let (ws, cx, dir) = library(cx);
    let before = on_disk(&dir);
    let mut tcx = cx.cx.clone();
    let (ws2, cx2) = tcx.add_window_view(Workspace::new);
    cx2.run_until_parked();
    draw(cx2, &ws2, DESK);
    act(&ws, cx, |w, window, cx| w.create_doc(None, window, cx));
    act(&ws2, cx2, |w, window, cx| w.create_doc(None, window, cx));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("First");
    cx2.simulate_keystrokes("enter");
    cx2.simulate_input("Second");
    settle(cx);
    settle(cx2);
    let after = on_disk(&dir);
    for (name, bytes) in &before {
        assert_eq!(after.get(name), Some(bytes), "{name}");
    }
    let mut made: Vec<&[u8]> = after
        .iter()
        .filter(|(name, _)| !before.contains_key(*name))
        .map(|(_, bytes)| bytes.as_slice())
        .collect();
    made.sort_unstable();
    assert_eq!(made, [b"First\n".as_slice(), b"Second\n".as_slice()]);
}

/// The file is written and the library's own files cannot be: each letter used to leave another
/// file, "Untitled", "Untitled (2)" … It is one note, and all its words are there.
#[cfg(unix)]
#[gpui::test]
fn a_new_note_that_cannot_be_recorded_is_one_file_with_every_word(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (ws, cx, dir) = library(cx);
    let before = on_disk(&dir);
    let rows = ws.read_with(cx, |w, _| w.entries.len());
    let records = dir.join(".delu/library");
    std::fs::create_dir_all(&records).expect("the library's own files");
    // every folder in it, down to this device's own, where its records are written
    let lock = |mode: u32| {
        let mut dirs = vec![records.clone()];
        while let Some(dir) = dirs.pop() {
            let inside = std::fs::read_dir(&dir).expect("a folder").flatten();
            dirs.extend(inside.map(|e| e.path()).filter(|p| p.is_dir()));
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).expect("the mode");
        }
    };
    cx.simulate_keystrokes("cmd-n enter");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    lock(0o555);
    for letter in ["W", "o", "r", "d", "s"] {
        cx.simulate_input(letter);
        settle(cx);
    }
    let locked = on_disk(&dir);
    let (failed, listed) = ws.read_with(cx, |w, _| {
        let open = w.current.as_ref().expect("the note is made");
        let listed = w.entries.iter().any(|e| e.id == *open);
        (
            matches!(w.status, crate::app::SaveStatus::Failed(_)),
            listed,
        )
    });
    lock(0o755);
    assert_eq!(locked.len(), before.len() + 1, "{:?}", locked.keys());
    assert!(failed, "said as any save that failed");
    assert!(
        listed,
        "a listing in the background left the open note its row"
    );
    act(&ws, cx, |w, _, cx| {
        assert!(w.flush(cx), "saved once it can be");
    });
    settle(cx);
    let mut want = before;
    want.insert("Untitled.md".into(), b"Words\n".to_vec());
    assert_eq!(on_disk(&dir), want);
    assert_eq!(ws.read_with(cx, |w, _| w.entries.len()), rows + 1);
}

/// The empty page is laid out and named as the note it will be: the first letter moves neither the
/// text nor what is under the title, and the folder stands in the top bar from the start.
#[gpui::test]
fn the_first_letter_moves_nothing(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    let wide = (1352., 900.);
    draw(cx, &ws, wide);
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Essays")
            .map(|e| e.key())
            .expect("the folder")
    });
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            let place = crate::fresh_note::FreshPlace::In(Some(essays));
            w.open_fresh(place, window, cx);
        })
    });
    let look = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        for _ in 0..3 {
            draw(cx, &ws, wide);
        }
        let column = ws.read_with(cx, |w, cx| {
            let page = w.editor.as_ref().expect("a page").read(cx);
            page.margin.column.get()
        });
        let line = cx.debug_bounds("note-props").expect("the line's room");
        let crumb = cx.debug_bounds("top-bar-crumb").expect("the folder");
        (column, line.top(), line.size.height, crumb.left())
    };
    let empty = look(cx);
    assert!(ws.read_with(cx, |w, _| w.fresh_note().is_some()));
    assert_eq!(ws.read_with(cx, |w, _| w.crumb_folder().0), "Essays");
    cx.simulate_input("H");
    let made = look(cx);
    assert!(ws.read_with(cx, |w, _| w.fresh_note().is_none()
        && w.reader.path.is_some()));
    assert_eq!(empty, made);
}
