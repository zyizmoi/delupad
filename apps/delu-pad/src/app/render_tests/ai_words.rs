//! The AI never writes in a note (CONSTITUTION Article 5): one test for each way an answer
//! arrives. Each compares the note as the editor shows it and as its file holds it, before the
//! answer and after.

use std::sync::Arc;
use std::time::Duration;

use delu_ai::{LlmError, MockLlm};
use delu_doc::editor::core::{Pos, Selection};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    a_card, draw, fake_bridge_http, mock_bridge, mock_bridge_with, open_with_text, ready_remote,
    select_words, without_id_block,
};
use crate::app::Workspace;

const DESKTOP: (f32, f32) = (1360., 900.);
const NOTE: &str = "# Parking\n\nCities keep copying the same parking quota from each other and \
    nobody checks the numbers, so every new cafe opens with more spaces than seats and the rent \
    carries the bill for all of us.\n\nA second paragraph sits here.\n";

/// The writer's words in the open note: as the editor shows them and as the file holds them. The
/// one check for every way an AI answer arrives.
struct Words {
    shown: String,
    /// Without the `delu-id` block a note's first comment puts at its top.
    file: Vec<u8>,
}

impl Words {
    /// The note now, saved first, so a change still only in the editor reaches the file.
    fn of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Self {
        ws.update(cx, |w, cx| assert!(w.flush(cx), "the note saves"));
        cx.run_until_parked();
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note is open").read(cx);
            let path = w
                .store
                .file_path(&w.store.key(w.current.as_ref().expect("a note is open")))
                .expect("the note file");
            Words {
                shown: delu_doc::markdown::write_mirror(&ed.core.doc, ""),
                file: without_id_block(&std::fs::read(path).expect("the note file reads")),
            }
        })
    }

    #[track_caller]
    fn unchanged(&self, ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
        let now = Self::of(ws, cx);
        assert_eq!(
            now.shown, self.shown,
            "an AI answer changed the note on screen"
        );
        assert!(
            now.file == self.file,
            "an AI answer changed the note's file: {:?}",
            String::from_utf8_lossy(&now.file)
        );
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, NOTE);
    draw(cx, &ws, DESKTOP);
    (ws, cx)
}

fn pump(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
    }
    cx.run_until_parked();
    draw(cx, ws, DESKTOP);
}

fn check_me(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump(ws, cx);
    ws.read_with(cx, |w, _| assert!(!w.reader.reading(), "the read ended"));
}

fn cards(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.read_with(cx, |w, _| w.reader.cards.len())
}

/// The lines of the card's thread: the writer's own, and the answers.
fn thread(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> (usize, usize) {
    ws.read_with(cx, |w, _| {
        let card = w.reader.cards.iter().find(|c| c.id == id);
        let card = card.expect("the card replied to");
        let mine = card.thread.iter().filter(|l| l.mine).count();
        (mine, card.thread.len() - mine)
    })
}

fn reply(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) {
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(id, "my own words", cx), "the reply is taken")
    });
    pump(ws, cx);
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_it_answers_a_check(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    mock_bridge(&ws, cx);
    let words = Words::of(&ws, cx);
    check_me(&ws, cx);
    assert!(cards(&ws, cx) > 0, "the answer arrived");
    words.unchanged(&ws, cx);
}

#[gpui::test]
fn the_ai_never_types_into_the_note_while_an_answer_arrives_in_parts(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    // the test double spaces the pieces of its answer out on the clock
    mock_bridge(&ws, cx);
    let words = Words::of(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    let mut on_the_way = 0;
    for _ in 0..80 {
        cx.run_until_parked();
        draw(cx, &ws, DESKTOP);
        words.unchanged(&ws, cx);
        if !ws.read_with(cx, |w, _| w.reader.reading()) {
            break;
        }
        on_the_way += 1;
        cx.executor().advance_clock(Duration::from_millis(100));
    }
    assert!(on_the_way > 1, "the answer came over several frames");
    assert!(cards(&ws, cx) > 0, "the answer arrived");
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_comment_arrives_on_its_own(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open(cx);
    ready_remote(&ws, cx);
    draw(cx, &ws, DESKTOP);
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    // the writer's own typing, then on to the next paragraph: the one left is read with no press
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    let words = Words::of(&ws, cx);
    assert_eq!(mock.calls(), 0, "nothing has been sent yet");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut second = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text.contains("A second paragraph sits here") {
                    second = Some(b.id);
                }
            });
            e.core.sel = Selection::caret(Pos::new(second.expect("a second block"), 0));
            cx.notify();
        });
    });
    pump(&ws, cx);
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 1, "the paragraph left was read");
    assert!(cards(&ws, cx) > 0, "the comment arrived");
    words.unchanged(&ws, cx);
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_it_answers_a_reply(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    mock_bridge(&ws, cx);
    let id = a_card(&ws, cx);
    pump(&ws, cx);
    mock_bridge_with(
        &ws,
        cx,
        Arc::new(MockLlm::with_responses([
            r#"{"reply":"Which city wrote the quota first?"}"#,
        ])),
    );
    let words = Words::of(&ws, cx);
    reply(&ws, cx, &id);
    assert_eq!(thread(&ws, cx, &id), (1, 1), "the answer arrived");
    words.unchanged(&ws, cx);
}

/// A check whose only answer is `answer`, a failure of one kind or another.
fn check_that_gets(cx: &mut TestAppContext, answer: Result<String, LlmError>) {
    let (ws, cx) = open(cx);
    let mock = Arc::new(MockLlm::with_results([answer]));
    mock_bridge_with(&ws, cx, mock.clone());
    let words = Words::of(&ws, cx);
    check_me(&ws, cx);
    assert!(mock.calls() > 0, "the check was sent");
    words.unchanged(&ws, cx);
}

/// A reply on a card whose only answer is `answer`.
fn reply_that_gets(cx: &mut TestAppContext, answer: Result<String, LlmError>) {
    let (ws, cx) = open(cx);
    mock_bridge(&ws, cx);
    let id = a_card(&ws, cx);
    pump(&ws, cx);
    let mock = Arc::new(MockLlm::with_results([answer]));
    mock_bridge_with(&ws, cx, mock.clone());
    let words = Words::of(&ws, cx);
    reply(&ws, cx, &id);
    assert!(mock.calls() > 0, "the reply was sent");
    words.unchanged(&ws, cx);
}

/// An answer that stops in the middle of a comment.
const HALF: &str =
    r#"{"annotations":[{"block_id":"b1","quote":"nobody checks","body":"Nobody at all"#;

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_check_fails(cx: &mut TestAppContext) {
    check_that_gets(cx, Err(LlmError::Unavailable { status: 503 }));
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_reply_fails(cx: &mut TestAppContext) {
    reply_that_gets(cx, Err(LlmError::Unavailable { status: 503 }));
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_check_is_cut_off(cx: &mut TestAppContext) {
    check_that_gets(cx, Ok(HALF.to_owned()));
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_reply_is_cut_off(cx: &mut TestAppContext) {
    reply_that_gets(cx, Err(LlmError::Truncated));
}

#[gpui::test]
fn the_ai_never_types_into_the_note_when_a_comment_is_undone(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    mock_bridge(&ws, cx);
    let id = a_card(&ws, cx);
    pump(&ws, cx);
    let words = Words::of(&ws, cx);
    let before = cards(&ws, cx);
    ws.update(cx, |w, cx| w.reader_delete(&id, cx));
    pump(&ws, cx);
    words.unchanged(&ws, cx);
    ws.update(cx, |w, cx| w.reader_undo(&id, cx));
    pump(&ws, cx);
    assert_eq!(cards(&ws, cx), before, "the comment is back");
    words.unchanged(&ws, cx);
}
