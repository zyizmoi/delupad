//! A title renames its file once, when the person is done with it (`title_rename.rs`,
//! CONSTITUTION Article 7); and a note a delete or a move leaves on screen has no caret until a
//! tap or a click.

use super::{draw, editor_focused, open_files};
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use delu_doc::editor::core::{Pos, Selection, TITLE};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use std::time::Duration;

const DESK: (f32, f32) = (1360., 900.);

/// Typing pauses long enough for every save and rename to land.
fn pause(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn id_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("{rel} is listed"))
            .id
            .clone()
    })
}

fn open_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) {
    let id = id_of(ws, cx, rel);
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    pause(cx);
    draw(cx, ws, DESK);
}

/// A window in front over these notes, the first of them open, and the library's folder.
fn front<'a>(
    cx: &'a mut TestAppContext,
    files: &[(&str, &str)],
) -> (Entity<Workspace>, &'a mut VisualTestContext, PathBuf) {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    open_note(&ws, cx, &format!("{}.md", files[0].0));
    let dir = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let file = w.store.file_path(&w.store.key(&id)).expect("its file");
        file.parent().expect("the library").to_path_buf()
    });
    (ws, cx, dir)
}

/// The Markdown files at the library's root.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("the library")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md"))
        .collect();
    names.sort();
    names
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).expect("the note's file")
}

fn title(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("a note is open");
        ed.read(cx).core.doc.title.text.clone()
    })
}

/// The keys in the note and the selection where `place` puts it.
fn select(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    place: impl FnOnce(&delu_doc::editor::core::Core) -> Selection,
) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("a note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel = place(&e.core);
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// A tap at the end of the title.
fn tap_title(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    select(ws, cx, |core| {
        Selection::caret(Pos::new(TITLE, core.doc.title.text.len()))
    });
}

fn select_title(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    select(ws, cx, |core| Selection {
        anchor: Pos::new(TITLE, 0),
        head: Pos::new(TITLE, core.doc.title.text.len()),
    });
}

/// A tap in the first paragraph: the caret leaves the title.
fn into_the_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    select(ws, cx, |core| {
        let mut first = None;
        core.doc.for_each_block(|b| {
            if first.is_none() && b.kind.has_text() {
                first = Some(b.id);
            }
        });
        Selection::caret(Pos::new(first.expect("a paragraph"), 0))
    });
    pause(cx);
}

const PLAN: [(&str, &str); 2] = [("Plan", "Body.\n"), ("Home", "See [[Plan]].\n")];

/// Found on a phone: a word typed into an empty title and taken out again left the file named
/// by its first letter, its own name gone.
#[gpui::test]
fn a_word_typed_into_an_empty_title_and_taken_out_renames_nothing(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Untitled", "One two three\n")]);
    tap_title(&ws, cx);
    cx.simulate_input("Trash");
    pause(cx);
    assert_eq!(
        names(&dir),
        ["Untitled.md"],
        "nothing moves while it is typed"
    );
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
    pause(cx);
    into_the_text(&ws, cx);
    assert_eq!(names(&dir), ["Untitled.md"]);
    assert_eq!(text(&dir, "Untitled.md"), "One two three\n");
}

#[gpui::test]
fn a_title_emptied_and_left_shows_the_old_name_again(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("One two three", "Body.\n")]);
    select_title(&ws, cx);
    cx.simulate_keystrokes("backspace");
    pause(cx);
    assert_eq!(title(&ws, cx), "");
    assert_eq!(names(&dir), ["One two three.md"]);
    into_the_text(&ws, cx);
    assert_eq!(title(&ws, cx), "One two three");
    assert_eq!(names(&dir), ["One two three.md"]);
    assert_eq!(text(&dir, "One two three.md"), "Body.\n");
}

#[gpui::test]
fn a_title_renames_once_when_the_person_presses_enter(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &PLAN);
    select_title(&ws, cx);
    cx.simulate_input("Report");
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Plan.md"]);
    assert_eq!(text(&dir, "Home.md"), "See [[Plan]].\n");
    cx.simulate_keystrokes("enter");
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Report.md"]);
    assert_eq!(text(&dir, "Home.md"), "See [[Report]].\n");
}

#[gpui::test]
fn opening_another_note_ends_the_title(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &PLAN);
    select_title(&ws, cx);
    cx.simulate_input("Report");
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Plan.md"]);
    open_note(&ws, cx, "Home.md");
    assert_eq!(names(&dir), ["Home.md", "Report.md"]);
    assert_eq!(text(&dir, "Home.md"), "See [[Report]].\n");
}

/// A phone may end the app without a word once it is behind another: that is leaving the title,
/// and typing on after coming back is a new edit.
#[gpui::test]
fn going_to_the_background_ends_the_title(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &PLAN);
    select_title(&ws, cx);
    cx.simulate_input("Report");
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Plan.md"]);
    cx.deactivate_window();
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Report.md"]);
    cx.update(|window, _| window.activate_window());
    pause(cx);
    draw(cx, &ws, DESK);
    cx.simulate_input("s");
    pause(cx);
    assert_eq!(
        names(&dir),
        ["Home.md", "Report.md"],
        "a new edit, not done yet"
    );
    into_the_text(&ws, cx);
    assert_eq!(names(&dir), ["Home.md", "Reports.md"]);
}

#[gpui::test]
fn closing_the_window_ends_the_title(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &PLAN);
    select_title(&ws, cx);
    cx.simulate_input("Report");
    pause(cx);
    assert_eq!(names(&dir), ["Home.md", "Plan.md"]);
    ws.update(cx, |w, cx| assert!(w.save_for_close(cx, |_, _, _| {})));
    // With no pause: the window may be gone at once.
    assert_eq!(names(&dir), ["Home.md", "Report.md"]);
    assert_eq!(text(&dir, "Home.md"), "See [[Report]].\n");
}

/// The app ended mid-title: the file has its old name, and the next open has the letters.
#[gpui::test]
fn letters_typed_before_the_app_was_ended_come_back(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &PLAN);
    select_title(&ws, cx);
    cx.simulate_input("Report");
    pause(cx);
    // Ended without a word: nothing is left or closed.
    ws.update(cx, |w, _| {
        w.editor = None;
        w.editor_sub = None;
        w.title_subs.clear();
        w.current = None;
    });
    assert_eq!(names(&dir), ["Home.md", "Plan.md"]);
    open_note(&ws, cx, "Plan.md");
    assert_eq!(title(&ws, cx), "Report");
    assert_eq!(names(&dir), ["Home.md", "Plan.md"], "not renamed at launch");
    open_note(&ws, cx, "Home.md");
    assert_eq!(names(&dir), ["Home.md", "Report.md"]);
}

#[gpui::test]
fn a_rename_made_outside_the_open_note_stands(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Body.\n")]);
    tap_title(&ws, cx);
    std::fs::rename(dir.join("Plan.md"), dir.join("Roadmap.md")).expect("renamed outside");
    cx.deactivate_window();
    pause(cx);
    cx.update(|window, _| window.activate_window());
    pause(cx);
    assert_eq!(title(&ws, cx), "Roadmap");
    into_the_text(&ws, cx);
    cx.simulate_input("x");
    pause(cx);
    assert_eq!(names(&dir), ["Roadmap.md"]);
}

/// Deletes the open Plan note with the caret in its text, and returns once Home is shown.
fn delete_plan(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, PathBuf) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Home", "Home body.\n")]);
    into_the_text(&ws, cx);
    assert!(editor_focused(&ws, cx));
    let plan = id_of(&ws, cx, "Plan.md");
    ws.update_in(cx, |w, window, cx| {
        w.delete_docs(std::slice::from_ref(&plan), window, cx)
    });
    pause(cx);
    draw(cx, &ws, DESK);
    (ws, cx, dir)
}

/// Typing and the arrows, as they come right after. (↩ on a sidebar row opens that note, as a
/// click does.)
fn keys(cx: &mut VisualTestContext) {
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace down right up left");
    cx.simulate_input("y");
    pause(cx);
}

/// Found on a phone: the next key after a delete changed a note the person never chose.
#[gpui::test]
fn after_a_delete_no_key_changes_the_note_shown(cx: &mut TestAppContext) {
    let (ws, cx, dir) = delete_plan(cx);
    assert_eq!(title(&ws, cx), "Home", "the neighbour is shown");
    assert!(!editor_focused(&ws, cx));
    keys(cx);
    assert_eq!(names(&dir), ["Home.md"]);
    assert_eq!(text(&dir, "Home.md"), "Home body.\n");
    // A tap gives it the caret.
    into_the_text(&ws, cx);
    assert!(editor_focused(&ws, cx));
}

#[gpui::test]
fn after_the_undo_of_a_delete_nothing_has_the_caret(cx: &mut TestAppContext) {
    let (ws, cx, dir) = delete_plan(cx);
    cx.simulate_keystrokes("cmd-z");
    pause(cx);
    draw(cx, &ws, DESK);
    assert_eq!(
        names(&dir),
        ["Home.md", "Plan.md"],
        "the note and its place"
    );
    assert!(!editor_focused(&ws, cx));
    keys(cx);
    assert_eq!(text(&dir, "Home.md"), "Home body.\n");
    assert_eq!(text(&dir, "Plan.md"), "Plan body.\n");
}

/// Moving a note never gave another the caret; this keeps it so.
#[gpui::test]
fn after_a_move_nothing_has_the_caret(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    into_the_text(&ws, cx);
    let plan = id_of(&ws, cx, "Plan.md");
    let work = ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.title == "Work");
        e.expect("the folder").id.clone()
    });
    ws.update_in(cx, |w, window, cx| {
        w.open_move(vec![plan.clone()], window, cx)
    });
    pause(cx);
    draw(cx, &ws, DESK);
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&plan), Some(work), cx)
    });
    cx.simulate_keystrokes("escape");
    pause(cx);
    draw(cx, &ws, DESK);
    assert!(!editor_focused(&ws, cx));
    keys(cx);
    assert_eq!(text(&dir.join("Work"), "Plan.md"), "Plan body.\n");
}

/// Every note file under the library, by its path from the root.
fn note_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("a folder").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if entry.path().is_dir() {
                walk(&entry.path(), &format!("{rel}{name}/"), out);
            } else if name.ends_with(".md") {
                out.push(format!("{rel}{name}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    out
}

fn folder_id(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) -> String {
    ws.read_with(cx, |w, _| {
        let entry = w.entries.iter().find(|e| e.title == title);
        entry.expect("the folder").id.clone()
    })
}

/// The library's own row, the Move dialog's top level.
fn top_row(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        let row = w.entries.iter().find(|e| e.meta.parent.is_none());
        row.expect("the library's row").id.clone()
    })
}

/// Every task and timer, one at a time, the disk checked after each: what it shows then is what
/// an app killed there leaves behind.
fn step_to_the_end(cx: &mut VisualTestContext, check: &dyn Fn(&str)) {
    check("at the press");
    for _ in 0..100 {
        while cx.executor().tick() {
            check("after a task");
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        check("after a timer");
    }
}

/// The note whose name starts "Plan" is one file.
fn one_plan(dir: &Path, what: &str) {
    let files = note_files(dir);
    let plans = files.iter().filter(|f| {
        let name = f.rsplit('/').next().unwrap_or(f);
        name.starts_with("Plan")
    });
    assert_eq!(plans.count(), 1, "{what}: {files:?}");
}

/// A move inside one library is one rename: after every task and every timer the note is one
/// file, never none and never two, so an app killed at any of them leaves one note. Also with
/// words just typed and their save at each stage of its way.
#[gpui::test]
fn a_moved_note_is_one_file_at_every_step(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    let work = folder_id(&ws, cx, "Work");
    let top = top_row(&ws, cx);
    let mut at = "Plan.md";
    for ticks in 0..16 {
        into_the_text(&ws, cx);
        cx.simulate_input("x");
        cx.executor().advance_clock(Duration::from_secs(1));
        for _ in 0..ticks {
            cx.executor().tick();
        }
        let (to, next) = match at {
            "Plan.md" => (work.clone(), "Work/Plan.md"),
            _ => (top.clone(), "Plan.md"),
        };
        let id = id_of(&ws, cx, at);
        ws.update(cx, |w, cx| {
            w.move_docs(std::slice::from_ref(&id), Some(to), cx)
        });
        step_to_the_end(cx, &|step| {
            one_plan(&dir, &format!("{ticks} ticks, {step}"));
        });
        draw(cx, &ws, DESK);
        let mut want = [next, "Work/Other.md"];
        want.sort_unstable();
        assert_eq!(note_files(&dir), want, "{ticks} ticks");
        // the sidebar lists it once, and no typed letter is lost
        let listed = ws.read_with(cx, |w, _| {
            let plan = w.entries.iter().filter(|e| e.meta.rel.ends_with("Plan.md"));
            plan.count()
        });
        assert_eq!(listed, 1, "{ticks} ticks");
        assert_eq!(text(&dir, next).matches('x').count(), ticks + 1);
        at = next;
    }
}

/// Retitled a moment before the move, so that the file's new name is still to come.
#[gpui::test]
fn a_note_retitled_just_before_a_move_is_one_file(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    let work = folder_id(&ws, cx, "Work");
    let top = top_row(&ws, cx);
    let (mut at, mut to) = (work, top);
    for ticks in 0..16 {
        tap_title(&ws, cx);
        cx.simulate_input("s");
        cx.executor().advance_clock(Duration::from_secs(1));
        for _ in 0..ticks {
            cx.executor().tick();
        }
        let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
        ws.update(cx, |w, cx| {
            w.move_docs(std::slice::from_ref(&id), Some(at.clone()), cx)
        });
        step_to_the_end(cx, &|step| {
            one_plan(&dir, &format!("{ticks} ticks, {step}"));
        });
        draw(cx, &ws, DESK);
        std::mem::swap(&mut at, &mut to);
    }
    into_the_text(&ws, cx);
    pause(cx);
    let name = format!("Plan{}.md", "s".repeat(16));
    let mut want = [name, "Work/Other.md".to_owned()];
    want.sort();
    assert_eq!(note_files(&dir), want);
}

/// There and back before the first write has landed.
#[gpui::test]
fn a_note_moved_back_and_forth_at_once_is_one_file(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    let work = folder_id(&ws, cx, "Work");
    let top = top_row(&ws, cx);
    for ticks in 0..8 {
        into_the_text(&ws, cx);
        cx.simulate_input("x");
        for to in [&work, &top, &work, &top] {
            let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
            ws.update(cx, |w, cx| {
                w.move_docs(std::slice::from_ref(&id), Some(to.clone()), cx)
            });
            for _ in 0..ticks {
                cx.executor().tick();
                one_plan(&dir, &format!("{ticks} ticks apart"));
            }
        }
        step_to_the_end(cx, &|step| {
            one_plan(&dir, &format!("{ticks} ticks apart, {step}"));
        });
        draw(cx, &ws, DESK);
        assert_eq!(note_files(&dir), ["Plan.md", "Work/Other.md"], "{ticks}");
        assert_eq!(text(&dir, "Plan.md").matches('x').count(), ticks + 1);
    }
}

/// What a library read from the folder now lists: what the next start's sidebar and search see.
fn listed_plans(dir: &Path) -> Vec<String> {
    let mut store = SharedStore::with_top_folders(delu_doc::top_folders::TopFolders::transient());
    store.add_folder(dir).expect("the library opens");
    let rows = store.list();
    let plans = rows.iter().filter(|e| e.meta.rel.ends_with("Plan.md"));
    plans.map(|e| e.meta.rel.clone()).collect()
}

/// The app killed right after the press, with a save still waiting: nothing of the move has run,
/// and the next start finds one note, where it was.
#[gpui::test]
fn an_app_killed_right_after_a_move_leaves_one_note(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    let work = folder_id(&ws, cx, "Work");
    let plan = id_of(&ws, cx, "Plan.md");
    into_the_text(&ws, cx);
    cx.simulate_input("x");
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&plan), Some(work), cx)
    });
    // no task and no timer runs from here to the look at the folder
    assert_eq!(note_files(&dir), ["Plan.md", "Work/Other.md"]);
    assert_eq!(listed_plans(&dir), ["Plan.md"]);
}

/// The window closed right after the press: the move is made on the way out, the words go with
/// it and nothing is left at the old place.
#[gpui::test]
fn a_window_closed_right_after_a_move_leaves_one_note(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[("Plan", "Plan body.\n"), ("Work/Other", "Other.\n")]);
    let work = folder_id(&ws, cx, "Work");
    let plan = id_of(&ws, cx, "Plan.md");
    into_the_text(&ws, cx);
    cx.simulate_input("x");
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&plan), Some(work), cx)
    });
    assert!(ws.update(cx, |w, cx| w.may_close(cx)), "it may close");
    assert_eq!(note_files(&dir), ["Work/Other.md", "Work/Plan.md"]);
    assert_eq!(text(&dir, "Work/Plan.md"), "xPlan body.\n");
    assert_eq!(listed_plans(&dir), ["Work/Plan.md"]);
}
