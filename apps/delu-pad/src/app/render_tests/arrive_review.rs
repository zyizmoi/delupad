//! Review of the arrival of a change in an open note: ways a word or the caret could be lost.

use super::{draw, open_with_text};
use crate::app::Workspace;
use delu_doc::editor::core::{Pos, Selection};
use delu_doc::model::{BlockId, BlockKind};
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use std::path::PathBuf;
use std::time::Duration;

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    String,
    PathBuf,
) {
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    (ws, cx, id, path)
}

/// Puts the caret at the end of the line `words`.
fn caret_at_end(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut found = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text == words {
                    found = Some(b.id);
                }
            });
            e.core.sel = Selection::caret(Pos::new(found.expect("the line"), words.len()));
            e.changed(window, cx);
        });
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    draw(cx, ws, (1360., 900.));
}

fn lines(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let mut out = vec![];
        e.core.doc.for_each_block(|b| out.push(b.text.text.clone()));
        out
    })
}

fn outside(path: &PathBuf, from: &str, to: &str) {
    let text = std::fs::read_to_string(path).expect("read");
    assert!(text.contains(from), "{from:?} in {text:?}");
    std::fs::write(path, text.replacen(from, to, 1)).expect("written by another program");
}

fn look(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let on = window.window_handle().window_id();
        ws.update(cx, |w, cx| w.refresh_external(Some(on), cx));
    });
    cx.run_until_parked();
}

fn pass(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn type_in(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        e.replace_text_in_range(None, text, window, cx);
    });
    cx.run_until_parked();
}

/// Enter at the end of the note, a save, a change to another paragraph: what is typed next is
/// on the new line, not on the end of the one before.
#[gpui::test]
fn a_new_line_survives_a_change_above(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Hello.\n");
    caret_at_end(&ws, cx, "Hello.");
    type_in(&ws, cx, "\n");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "Hello.", "From the phone.\n\nHello.");
    look(&ws, cx);
    pass(cx, 1500);
    type_in(&ws, cx, "Next");
    let got = lines(&ws, cx);
    assert!(
        got.iter().any(|l| l == "Hello.") && got.iter().any(|l| l == "Next"),
        "{got:?}"
    );
}

/// A change waits, and Delupad adds the note's id line meanwhile (the margin's first note, or
/// sharing): the other device's words are still in the file after the next save.
#[gpui::test]
fn a_waiting_change_survives_the_id_line(cx: &mut TestAppContext) {
    let (ws, cx, id, path) = open(cx, "We took the ferry.\n");
    caret_at_end(&ws, cx, "We took the ferry.");
    type_in(&ws, cx, " Home");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "We took", "Then we took");
    look(&ws, cx);
    ws.update(cx, |w, _| {
        w.store
            .with(Some(&w.store.key(&id)), |s| {
                s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
            })
            .expect("id line");
    });
    type_in(&ws, cx, " late");
    pass(cx, 700);
    pass(cx, 1500);
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    let held = std::fs::read_to_string(&path).expect("read");
    assert!(held.contains("Then we took"), "{held:?}");
}

/// Words earlier in a picture's caption arrive while the caret is in it: the caret stays at its
/// words.
#[gpui::test]
fn a_caption_caret_stays_at_its_words(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "![a dog on the beach](a.png)\n");
    let image: BlockId = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if matches!(b.kind, BlockKind::Image { .. }) {
                found = Some(b.id);
            }
        });
        found.expect("the picture")
    });
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        e.test_focus_caption(image, window, cx);
    });
    draw(cx, &ws, (1360., 900.));
    for _ in 0.." on the beach".len() {
        cx.simulate_keystrokes("left");
    }
    outside(&path, "a dog", "a small dog");
    look(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input(",");
    let caption = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        e.core.block(image).and_then(|b| match &b.kind {
            BlockKind::Image { caption, .. } => caption.clone(),
            _ => None,
        })
    });
    assert_eq!(caption.as_deref(), Some("a small dog, on the beach"));
}

/// Keys closer together than the pause for longer than ten seconds: the change lands anyway.
/// The wait is counted from when it first met the writer, not from each new look.
#[gpui::test]
fn a_change_lands_within_ten_seconds_of_steady_typing(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "We took the ferry\n");
    caret_at_end(&ws, cx, "We took the ferry");
    type_in(&ws, cx, " x");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "We took", "Then we took");
    look(&ws, cx);
    assert!(!lines(&ws, cx)[0].starts_with("Then"), "it waits at first");
    for _ in 0..20 {
        pass(cx, 700);
        type_in(&ws, cx, "x");
    }
    let got = lines(&ws, cx);
    assert!(got[0].starts_with("Then we took"), "{got:?}");
    assert!(got[0].ends_with(&format!(" {}", "x".repeat(21))), "{got:?}");
}
