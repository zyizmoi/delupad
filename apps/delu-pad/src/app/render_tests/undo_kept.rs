//! Undo is still there when the person comes back to a note (`undo_kept.rs`).

use super::{draw, open_files};
use crate::app::Workspace;
use delu_doc::editor::core::{Pos, Selection};
use delu_doc::model::{Block, Document, RichText};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const DESK: (f32, f32) = (1360., 900.);

const PARKING: (&str, &str) = ("Parking", "First words.\n");
const LETTER: (&str, &str) = ("Newsletter", "Second note.\n");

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

/// A window over these files with `first` open, and the library's folder.
fn front<'a>(
    cx: &'a mut TestAppContext,
    files: &[(&str, &str)],
    first: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext, PathBuf) {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    open_note(&ws, cx, first);
    let dir = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let file = w.store.file_path(&w.store.key(&id)).expect("its file");
        file.parent().expect("the library").to_path_buf()
    });
    (ws, cx, dir)
}

fn words(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("a note is open").read(cx);
        ed.core
            .doc
            .blocks
            .iter()
            .map(|b| b.text.text.clone())
            .collect()
    })
}

/// The keys in the note and the first paragraph's words selected (`all`), or the caret after them.
fn choose(ws: &Entity<Workspace>, cx: &mut VisualTestContext, all: bool) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("a note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            let b = &e.core.doc.blocks[0];
            let end = Pos::new(b.id, b.text.text.len());
            e.core.sel = if all {
                Selection {
                    anchor: Pos::new(b.id, 0),
                    head: end,
                }
            } else {
                Selection::caret(end)
            };
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// Cuts the open note's words.
fn cut(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    choose(ws, cx, true);
    cx.simulate_keystrokes("cmd-x");
    pause(cx);
    assert_eq!(words(ws, cx), [""], "cut");
}

fn undo(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    choose(ws, cx, false);
    cx.simulate_keystrokes("cmd-z");
    pause(cx);
}

#[gpui::test]
fn cut_in_one_note_paste_in_another_and_undo_is_still_there(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    choose(&ws, cx, false);
    cx.simulate_keystrokes("cmd-v");
    pause(cx);
    assert_eq!(words(&ws, cx), ["Second note.First words."]);
    open_note(&ws, cx, "Parking.md");
    undo(&ws, cx);
    assert_eq!(words(&ws, cx), ["First words."]);
    let file = std::fs::read_to_string(dir.join("Parking.md")).expect("the note");
    assert_eq!(file, "First words.\n");
}

#[gpui::test]
fn a_note_changed_outside_meanwhile_has_no_undo(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    std::fs::write(dir.join("Parking.md"), "Words from elsewhere.\n").expect("written outside");
    open_note(&ws, cx, "Parking.md");
    undo(&ws, cx);
    assert_eq!(words(&ws, cx), ["Words from elsewhere."]);
}

#[gpui::test]
fn a_renamed_note_keeps_its_undo_and_its_new_name(cx: &mut TestAppContext) {
    let (ws, cx, dir) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    let id = id_of(&ws, cx, "Parking.md");
    ws.update(cx, |w, cx| w.rename_ahead(&id, &id, "Quotas", cx));
    pause(cx);
    open_note(&ws, cx, "Quotas.md");
    undo(&ws, cx);
    assert_eq!(words(&ws, cx), ["First words."]);
    let file = std::fs::read_to_string(dir.join("Quotas.md")).expect("the new name");
    assert_eq!(file, "First words.\n");
    assert!(!dir.join("Parking.md").exists());
}

/// Its file says the title, so a rename writes it: the history is kept all the same.
#[gpui::test]
fn a_renamed_delupad_document_keeps_its_undo(cx: &mut TestAppContext) {
    let xml = delu_doc::docxml::serialize(&Document {
        title: RichText::plain("Parking"),
        blocks: vec![Block::text("First words.")],
        ..Default::default()
    });
    let (ws, cx, _) = front(cx, &[("Parking.xml", &xml), LETTER], "Parking.xml");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    let id = id_of(&ws, cx, "Parking.xml");
    ws.update(cx, |w, cx| w.rename_ahead(&id, &id, "Quotas", cx));
    pause(cx);
    open_note(&ws, cx, "Quotas.xml");
    undo(&ws, cx);
    assert_eq!(words(&ws, cx), ["First words."]);
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("a note is open").read(cx);
        assert_eq!(
            ed.core.doc.title.text, "Quotas",
            "no step brings the old name back"
        );
    });
}

#[gpui::test]
fn undo_is_still_there_after_a_folder_page(cx: &mut TestAppContext) {
    let (ws, cx, _) = front(
        cx,
        &[PARKING, ("Essays/Inside", "In a folder.\n")],
        "Parking.md",
    );
    cut(&ws, cx);
    let folder = id_of(&ws, cx, "Essays");
    ws.update_in(cx, |w, window, cx| {
        w.open_folder(&w.store.key(&folder), window, cx);
    });
    pause(cx);
    draw(cx, &ws, DESK);
    open_note(&ws, cx, "Parking.md");
    undo(&ws, cx);
    assert_eq!(words(&ws, cx), ["First words."]);
}

#[gpui::test]
fn nothing_is_kept_for_a_deleted_note(cx: &mut TestAppContext) {
    let (ws, cx, _) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    assert!(ws.read_with(cx, |w, _| w.closed_undo.bytes()) > 0, "kept");
    let id = id_of(&ws, cx, "Parking.md");
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&id)], window, cx)
    });
    pause(cx);
    assert_eq!(ws.read_with(cx, |w, _| w.closed_undo.bytes()), 0);
}

#[gpui::test]
fn nothing_is_kept_after_the_library_is_closed(cx: &mut TestAppContext) {
    let (ws, cx, _) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    open_note(&ws, cx, "Newsletter.md");
    assert!(ws.read_with(cx, |w, _| w.closed_undo.bytes()) > 0, "kept");
    ws.update_in(cx, |w, window, cx| {
        let id = w.current.clone().expect("a note is open");
        let key = w.store.top_of(&id).expect("its library");
        w.remove_folder(&key, window, cx);
    });
    pause(cx);
    assert_eq!(ws.read_with(cx, |w, _| w.closed_undo.bytes()), 0);
}

/// The unused-picture cleanup must not take what an Undo of a note left can bring back.
#[gpui::test]
fn a_picture_one_undo_away_in_a_note_left_is_still_in_use(cx: &mut TestAppContext) {
    let (ws, cx, _) = front(
        cx,
        &[
            ("Parking", "![](.assets/a.png)\n\nFirst words.\n"),
            LETTER,
            (".assets/a.png", "not read"),
        ],
        "Parking.md",
    );
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("a note is open");
        ed.update(cx, |e, cx| {
            e.core.checkpoint(delu_doc::editor::core::EditKind::Other);
            e.core.doc.blocks.remove(0);
            e.changed(window, cx);
        });
    });
    pause(cx);
    open_note(&ws, cx, "Newsletter.md");
    let live = ws.update_in(cx, |w, window, cx| w.sweep_inputs(window, cx).0);
    assert!(live.iter().any(|s| s.ends_with("a.png")), "{live:?}");
}

/// Leaving moves the history: no view is told anything changed, so nothing is drawn for it.
#[gpui::test]
fn keeping_a_note_s_undo_costs_no_frame(cx: &mut TestAppContext) {
    let (ws, cx, _) = front(cx, &[PARKING, LETTER], "Parking.md");
    cut(&ws, cx);
    draw(cx, &ws, DESK);
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let told = Rc::new(Cell::new(0));
    cx.update(|_, cx| {
        let count = told.clone();
        cx.observe(&ws, move |_, _| count.set(count.get() + 1))
            .detach();
        let count = told.clone();
        cx.observe(&ed, move |_, _| count.set(count.get() + 1))
            .detach();
    });
    ws.update(cx, |w, cx| {
        let id = w.current.clone().expect("a note is open");
        w.keep_undo(&id, &ed, cx);
    });
    cx.run_until_parked();
    assert_eq!(told.get(), 0);
    assert!(ws.read_with(cx, |w, _| w.closed_undo.bytes()) > 0, "kept");
}
