//! A change from outside lands in the open note (docs/spec/sync-clash-and-caret.md §2.5 and
//! slice 3): the writer stays at their words and at their height on screen, the paragraph being
//! written waits for a pause, and nothing typed is lost or written over meanwhile.

use super::{draw, open_with_text};
use crate::app::Workspace;
use delu_doc::editor::core::{Pos, Selection};
use delu_doc::model::BlockId;
use gpui::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use std::path::PathBuf;
use std::time::Duration;

/// Forty paragraphs, "Line 1." to "Line 40.".
fn long() -> String {
    (1..=40).map(|n| format!("Line {n}.\n\n")).collect()
}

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

/// Puts the caret after `before` in the paragraph that holds `before` + `after`.
fn caret(ws: &Entity<Workspace>, cx: &mut VisualTestContext, before: &str, after: &str) -> BlockId {
    let words = format!("{before}{after}");
    let id = ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut found = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text == words {
                    found = Some(b.id);
                }
            });
            let id = found.expect("the paragraph");
            e.core.sel = Selection::caret(Pos::new(id, before.len()));
            e.changed(window, cx);
            id
        })
    });
    draw(cx, ws, (1360., 900.));
    id
}

/// The caret's paragraph with `|` where the caret is.
fn here(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let at = e.core.sel.head;
        let text = &e.core.text_of(at.block).expect("a line").text;
        format!("{}|{}", &text[..at.offset], &text[at.offset..])
    })
}

fn words(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        e.core.doc.plain_text()
    })
}

/// How far below the page's top the line of `block` at `offset` was painted.
fn height(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: BlockId,
    offset: usize,
) -> f32 {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let cache = e.cache.borrow();
        let line = cache.get(&block).expect("the paragraph is on screen");
        f32::from(line.position_for(offset).y - e.page.viewport_bounds().top())
    })
}

/// What another program does: rewrites the file.
fn outside(path: &PathBuf, from: &str, to: &str) -> String {
    let text = std::fs::read_to_string(path).expect("read");
    assert!(text.contains(from), "{from:?} in {text:?}");
    let text = text.replacen(from, to, 1);
    std::fs::write(path, &text).expect("written by another program");
    text
}

fn read(path: &PathBuf) -> String {
    std::fs::read_to_string(path).expect("read")
}

/// The folder watcher's look.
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

#[gpui::test]
fn the_caret_line_keeps_its_height(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &long());
    let id = caret(&ws, cx, "Line 12", ".");
    let before = height(&ws, cx, id, 7);
    // Two paragraphs above and a word in the same line, at once.
    outside(&path, "Line 3.\n", "Line 3.\n\nNew one.\n\nNew two.\n");
    outside(&path, "Line 12.", "Still line 12.");
    look(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert_eq!(here(&ws, cx), "Still line 12|.");
    let after = height(&ws, cx, id, "Still line 12".len());
    assert!((after - before).abs() < 1., "{before} then {after}");
}

#[gpui::test]
fn with_the_caret_off_screen_the_first_line_in_view_keeps_its_height(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &long());
    caret(&ws, cx, "Line 1", ".");
    ws.update(cx, |w, cx| {
        w.editor.as_ref().expect("editor").update(cx, |e, cx| {
            e.page.scroll_by(gpui::px(500.));
            cx.notify();
        })
    });
    draw(cx, &ws, (1360., 900.));
    let seen = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if b.text.text == "Line 20." {
                found = Some(b.id);
            }
        });
        found.expect("line 20")
    });
    let before = height(&ws, cx, seen, 0);
    outside(&path, "Line 3.\n", "Line 3.\n\nNew one.\n\nNew two.\n");
    look(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let after = height(&ws, cx, seen, 0);
    assert!((after - before).abs() < 1., "{before} then {after}");
    assert_eq!(here(&ws, cx), "Line 1|.");
}

#[gpui::test]
fn a_change_waits_for_a_pause(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "We took", "Then we took");
    look(&ws, cx);
    assert_eq!(
        here(&ws, cx),
        "We took the ferry home|.",
        "just after a key"
    );
    pass(cx, 500);
    assert_eq!(here(&ws, cx), "We took the ferry home|.");
    pass(cx, 600);
    assert_eq!(
        here(&ws, cx),
        "Then we took the ferry home|.",
        "after the pause"
    );
}

#[gpui::test]
fn a_change_to_another_paragraph_does_not_wait(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "Intro.", "A new intro.");
    look(&ws, cx);
    assert!(words(&ws, cx).contains("A new intro."));
    assert_eq!(here(&ws, cx), "We took the ferry home|.");
}

/// Past ten seconds a pause between keys is no longer waited for.
#[gpui::test]
fn a_change_never_waits_longer_than_ten_seconds_of_typing(cx: &mut TestAppContext) {
    let (ws, cx, _, _) = open(cx, "We took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    let new = delu_doc::markdown::parse_file("Then we took the ferry.\n", "Parking", None);
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        let wait = e.wait_for(&new, Duration::from_millis(9_600), cx);
        assert_eq!(wait, Some(Duration::from_millis(400)));
        assert_eq!(e.wait_for(&new, Duration::from_secs(10), cx), None);
    });
}

#[gpui::test]
fn a_composition_is_not_cut(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "We took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        e.replace_and_mark_text_in_range(None, " ni", None, window, cx);
    });
    cx.run_until_parked();
    // Saved with the word still being composed, then changed outside in the same paragraph.
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "We took", "Then we took");
    look(&ws, cx);
    for _ in 0..30 {
        pass(cx, 1000);
    }
    assert_eq!(here(&ws, cx), "We took the ferry ni|.", "still composing");
    editor.update_in(cx, |e, window, cx| e.unmark_text(window, cx));
    cx.run_until_parked();
    pass(cx, 1100);
    assert_eq!(here(&ws, cx), "Then we took the ferry ni|.");
}

/// A save that meets the changed file is refused and merged, and the merge waits too: nothing
/// is written until it lands, so neither side is written over.
#[gpui::test]
fn a_refused_save_waits_and_writes_nothing(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    let theirs = outside(&path, "We took", "Then we took");
    ws.update_in(cx, |w, _window, cx| w.autosave(cx));
    cx.run_until_parked();
    assert_eq!(read(&path), theirs, "nothing is written while it waits");
    assert_eq!(here(&ws, cx), "We took the ferry home|.");
    ws.read_with(cx, |w, _| {
        assert!(w.unsaved, "the typed word is still to be saved");
        assert!(
            !matches!(w.status, super::super::SaveStatus::Failed(_)),
            "a wait is no failure: {:?}",
            w.status
        );
    });
    pass(cx, 1500);
    let landed = read(&path);
    assert!(landed.contains("Then we took"), "theirs: {landed}");
    assert!(landed.contains("ferry home"), "ours: {landed}");
    let shown = words(&ws, cx);
    assert!(
        shown.contains("Then we took") && shown.contains("ferry home"),
        "{shown}"
    );
}

/// Leaving cannot wait: the merge lands at once.
#[gpui::test]
fn a_save_that_cannot_wait_merges_at_once(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    outside(&path, "We took", "Then we took");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    let landed = read(&path);
    assert!(
        landed.contains("Then we took") && landed.contains("ferry home"),
        "{landed}"
    );
}

#[gpui::test]
async fn two_windows_get_the_same_block_ids(cx: &mut TestAppContext) {
    let (a, cx, id, path) = open(cx, "First line.\n\nSecond line.\n");
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    let kept = caret(&a, cx, "Second ", "line.");
    outside(&path, "First line.\n", "A new top.\n\nFirst line.\n");
    look(&a, cx);
    let ids = |w: &Workspace, cx: &gpui::App| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        e.core.doc.blocks.iter().map(|b| b.id).collect::<Vec<_>>()
    };
    let one = a.read_with(cx, ids);
    let two = b.read_with(cx, ids).expect("the second window");
    assert_eq!(one, two, "a new paragraph has one id in both");
    assert!(one.contains(&kept), "the caret's paragraph keeps its id");
    assert_eq!(here(&a, cx), "Second |line.");
}

/// A second change while the first waits: both are there once the writer pauses.
#[gpui::test]
fn two_changes_in_a_row_land_together(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "We took", "Then we took");
    look(&ws, cx);
    outside(&path, "Intro.", "A new intro.");
    look(&ws, cx);
    pass(cx, 1500);
    assert_eq!(here(&ws, cx), "Then we took the ferry home|.");
    assert!(words(&ws, cx).contains("A new intro."));
    // And one more, with nothing typed since.
    outside(&path, "Then we took", "At last we took");
    look(&ws, cx);
    assert_eq!(here(&ws, cx), "At last we took the ferry home|.");
}

/// The file changes while a save of this note is still being written off the window's thread:
/// neither side's words are lost.
#[gpui::test]
fn a_change_during_a_save_still_being_written_loses_nothing(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "Intro.\n\nWe took the ferry.\n");
    caret(&ws, cx, "We took the ferry", ".");
    type_in(&ws, cx, " home");
    ws.update(cx, |w, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    outside(&path, "Intro.", "A new intro.");
    ws.update_in(cx, |w, window, cx| {
        let on = window.window_handle().window_id();
        w.refresh_external(Some(on), cx);
    });
    cx.run_until_parked();
    type_in(&ws, cx, " late");
    for _ in 0..5 {
        pass(cx, 1000);
    }
    look(&ws, cx);
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    let landed = read(&path);
    let shown = words(&ws, cx);
    for part in ["A new intro.", "We took the ferry home late."] {
        assert!(landed.contains(part), "{part:?} in the file: {landed}");
        assert!(shown.contains(part), "{part:?} on screen: {shown}");
    }
}

/// Words another program puts after an empty line made with Enter leave that line in the middle
/// of the note: it is saved, so the next change finds it.
#[gpui::test]
fn an_empty_line_with_new_words_after_it_is_still_there_after_the_next_change(
    cx: &mut TestAppContext,
) {
    let (ws, cx, _, path) = open(cx, "Hello.\n");
    caret(&ws, cx, "Hello.", "");
    type_in(&ws, cx, "\n");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "Hello.", "Hello.\n\nFrom the phone.");
    look(&ws, cx);
    pass(cx, 1500);
    for _ in 0..5 {
        pass(cx, 1000);
    }
    outside(&path, "From the phone.", "Still from the phone.");
    look(&ws, cx);
    pass(cx, 1500);
    type_in(&ws, cx, "Next");
    assert_eq!(here(&ws, cx), "Next|");
    assert!(words(&ws, cx).contains("Still from the phone."));
}

/// Undo in a caption takes out what was typed in it, never the words that arrived.
#[gpui::test]
fn undo_in_a_caption_keeps_the_words_that_arrived(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, "![a dog on the beach](a.png)\n");
    let image: BlockId = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        e.core.doc.blocks[0].id
    });
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        e.test_focus_caption(image, window, cx);
    });
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("!");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    outside(&path, "a dog", "a small dog");
    look(&ws, cx);
    pass(cx, 1500);
    draw(cx, &ws, (1360., 900.));
    cx.dispatch_action(crate::input::Undo);
    let caption = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        e.core.block(image).and_then(|b| match &b.kind {
            delu_doc::model::BlockKind::Image { caption, .. } => caption.clone(),
            _ => None,
        })
    });
    assert_eq!(caption.as_deref(), Some("a small dog on the beach"));
}

/// A pair of two versions, as a sync writes it.
const PAIR: &str = "<!-- delu-clash -->\nOurs here.\n<!-- delu-clash-also -->\nTheirs there.\n<!-- /delu-clash -->\n";
/// Another, for a change to bring above the first.
const NEWER: &str = "<!-- delu-clash -->\nNewer mine.\n<!-- delu-clash-also -->\nNewer theirs.\n<!-- /delu-clash -->\n";

fn pair_note() -> String {
    format!("Intro.\n\n{PAIR}\nTail.\n")
}

/// A sync brings `NEWER` in above the pair already there, and the watcher sees it.
fn newer_arrives(ws: &Entity<Workspace>, cx: &mut VisualTestContext, path: &PathBuf) {
    outside(path, "Intro.\n", &format!("Intro.\n\n{NEWER}"));
    look(ws, cx);
}

fn press(ws: &Entity<Workspace>, cx: &mut VisualTestContext, on: &'static str, size: (f32, f32)) {
    let at = cx.debug_bounds(on).expect("it is drawn").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, ws, size);
}

/// The pair whose choices are open, by its number on screen.
fn choosing(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    ws.read_with(cx, |w, cx| {
        match w.editor.as_ref().expect("editor").read(cx).menu {
            Some(crate::editor::view::Menu::Clash { ordinal, .. }) => Some(ordinal),
            _ => None,
        }
    })
}

/// The first version of the pair already there is kept, and the one that arrived is untouched.
fn assert_first_pair_settled_alone(text: &str) {
    assert!(text.contains(NEWER), "the new pair is whole: {text:?}");
    assert!(text.contains("Ours here."), "{text:?}");
    assert!(!text.contains("Theirs there."), "{text:?}");
}

#[gpui::test]
fn a_change_above_leaves_the_ring_and_the_choices_on_their_pair(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &pair_note());
    let pair = ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            let id = e.core.units().into_iter().find(|u| e.core.is_clash(u.id));
            let id = id.expect("the pair").id;
            e.core.sel = Selection::caret(Pos::new(id, 0));
            cx.notify();
            id
        })
    });
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), Some(0));

    newer_arrives(&ws, cx, &path);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), Some(1), "the same pair, now the second");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("editor").read(cx);
        assert_eq!(e.core.sel.head.block, pair);
        assert_eq!(e.clash_info.pairs.len(), 2, "the labels are read again");
    });
    let ring = cx.debug_bounds("clash-ring").expect("the ring");
    let row = cx.debug_bounds("clash-keep-first").expect("the choices");
    assert!(row.top() >= ring.bottom(), "{row:?} not under {ring:?}");

    press(&ws, cx, "clash-keep-first", (1360., 900.));
    assert_first_pair_settled_alone(&read(&path));
}

/// The change is on disk, and nothing has seen it yet: the choice finds its own pair.
#[gpui::test]
fn a_choice_made_as_a_change_lands_settles_its_own_pair(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &pair_note());
    press(&ws, cx, "clash-label-0", (1360., 900.));
    outside(&path, "Intro.\n", &format!("Intro.\n\n{NEWER}"));
    press(&ws, cx, "clash-keep-first", (1360., 900.));
    assert_first_pair_settled_alone(&read(&path));
}

#[gpui::test]
fn a_change_above_leaves_the_phone_sheet_on_its_pair(cx: &mut TestAppContext) {
    let intro = "A paragraph that stands before the versions and takes its room.\n\n".repeat(3);
    let (ws, cx, _, path) = open(cx, &format!("{intro}{}", pair_note()));
    let phone = (390., 844.);
    draw(cx, &ws, phone);
    press(&ws, cx, "clash-label-0", phone);
    draw(cx, &ws, phone);
    newer_arrives(&ws, cx, &path);
    for _ in 0..3 {
        draw(cx, &ws, phone);
    }
    assert_eq!(choosing(&ws, cx), Some(1));
    let sheet = cx.debug_bounds("clash-sheet").expect("the sheet");
    // The last pair drawn: the one the sheet is for.
    let pair = cx.debug_bounds("clash").expect("the pair");
    assert!(pair.bottom() <= sheet.top(), "{pair:?} under {sheet:?}");
}

/// The keys are on a label (a screen reader puts them there, as Tab does): they stay on it, so
/// Enter opens the choices of the same pair.
#[gpui::test]
fn a_change_above_leaves_the_keys_on_their_label(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &pair_note());
    focus_label(&ws, cx, 0);
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), Some(0), "Enter on the label opens them");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), None);
    focus_label(&ws, cx, 0);
    newer_arrives(&ws, cx, &path);
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), Some(1), "the same pair, now the second");
}

fn focus_label(ws: &Entity<Workspace>, cx: &mut VisualTestContext, ordinal: usize) {
    let editor = ws.read_with(cx, |w, _| w.editor.clone().expect("open"));
    editor.update_in(cx, |e, window, cx| {
        e.test_focus_clash_label(ordinal, window, cx)
    });
    draw(cx, ws, (1360., 900.));
}

/// The other device changed the pair being chosen: what the choices were read from is gone.
#[gpui::test]
fn a_change_to_the_pair_closes_its_choices(cx: &mut TestAppContext) {
    let (ws, cx, _, path) = open(cx, &pair_note());
    press(&ws, cx, "clash-label-0", (1360., 900.));
    outside(&path, "Theirs there.", "Theirs, later.");
    look(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert_eq!(choosing(&ws, cx), None);
    assert!(read(&path).contains("Theirs, later."));
}
