//! Words a person typed into a reply are never lost: they stay until the reply is stored, whatever
//! the permission sheet is answered, and a half-typed one is saved beside the note's comments
//! (`.delu/drafts/`), never in the note, and never sent by itself.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_ai::MockLlm;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{a_card, draw, open_files, ready_remote};
use crate::app::Workspace;
use crate::shared_store::SharedStore;

const DESKTOP: (f32, f32) = (1360., 900.);
const WORDS: &str = "seats matter more than parking";
const NOTE: &str =
    "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n";

struct Setup<'a> {
    ws: Entity<Workspace>,
    cx: &'a mut VisualTestContext,
    card: String,
    mock: Arc<MockLlm>,
    dir: PathBuf,
}

/// Two notes, the first open with one card on it, and a provider whose sheet is unanswered.
fn setup(cx: &mut TestAppContext) -> Setup<'_> {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".to_owned(), NOTE.to_owned()),
            ("Other".to_owned(), "# Other\n\nAnother note.\n".to_owned()),
        ],
    );
    ws.update(cx, |w, _| w.reader.window_active = true);
    open(&ws, cx, "Parking.md");
    draw(cx, &ws, DESKTOP);
    let card = a_card(&ws, cx);
    ready_remote(&ws, cx);
    draw(cx, &ws, DESKTOP);
    let mock = super::ai::fake_bridge(&ws, cx);
    ws.update(cx, |w, _| w.reader.window_active = true);
    let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
    Setup {
        ws,
        cx,
        card,
        mock,
        dir,
    }
}

fn open(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
}

/// Opens the card's reply field and types into it, as the keyboard does.
fn type_reply(ws: &Entity<Workspace>, cx: &mut VisualTestContext, card: &str, words: &str) {
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_begin_reply(card, window, cx)));
    draw(cx, ws, DESKTOP);
    cx.simulate_input(words);
    cx.run_until_parked();
}

/// The typing pauses.
fn pause(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn field(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string())
}

/// Every draft file's text.
fn on_disk(dir: &Path) -> String {
    std::fs::read_dir(dir.join(".delu/drafts"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn note_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("Parking.md")).expect("the note")
}

/// The words the person has in the card's thread.
fn stored(ws: &Entity<Workspace>, cx: &mut VisualTestContext, card: &str) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .filter(|c| c.id == card)
            .flat_map(|c| c.thread.iter().filter(|l| l.mine).map(|l| l.body.clone()))
            .collect()
    })
}

/// The app goes, and a new one opens the same library on the same note.
fn restart<'a>(
    ws: Entity<Workspace>,
    cx: &'a mut VisualTestContext,
    dir: &Path,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|window, _| window.remove_window());
    drop(ws);
    cx.run_until_parked();
    cx.cx.update(|cx| {
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(dir)
            .expect("the library opens again");
    });
    let (ws, cx) = cx.cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    ws.update(cx, |w, _| w.reader.window_active = true);
    open(&ws, cx, "Parking.md");
    draw(cx, &ws, DESKTOP);
    (ws, cx)
}

/// The draft is back in its own card, shown there, and nothing was sent.
fn assert_back(ws: &Entity<Workspace>, cx: &mut VisualTestContext, card: &str) {
    draw(cx, ws, DESKTOP);
    assert!(
        cx.debug_bounds("reply-draft").is_some(),
        "the card shows the waiting words"
    );
    assert!(stored(ws, cx, card).is_empty(), "nothing sent by itself");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_begin_reply(card, window, cx)));
    assert_eq!(field(ws, cx), WORDS, "the field opens on the words");
}

/// Sends the typed reply: the sheet takes it.
fn send_into_sheet(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| w.reader_submit_reply(cx));
    cx.run_until_parked();
    assert!(
        super::consent_open(ws, cx),
        "setup: the sheet holds the reply"
    );
    assert_eq!(field(ws, cx), WORDS, "the words stay under the sheet");
}

fn confirm(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    for _ in 0..12 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(250));
    }
    cx.run_until_parked();
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_refused_permission_keeps_the_words_across_a_restart(cx: &mut TestAppContext) {
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    send_into_sheet(&ws, cx);
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    assert_eq!(field(&ws, cx), WORDS);
    assert!(on_disk(&dir).contains(WORDS), "saved with the sheet");
    let (ws, cx) = restart(ws, cx, &dir);
    assert_back(&ws, cx, &card);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_provider_removed_under_the_sheet_keeps_the_words(cx: &mut TestAppContext) {
    let Setup {
        ws,
        cx,
        card,
        dir,
        mock,
        ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    send_into_sheet(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OpenAi,
            cx,
        )
    });
    let before = mock.calls();
    confirm(&ws, cx);
    assert_eq!(mock.calls(), before, "setup: nothing could be sent");
    assert!(stored(&ws, cx, &card).is_empty());
    assert_eq!(field(&ws, cx), WORDS, "the field keeps the words");
    assert!(on_disk(&dir).contains(WORDS));
}

#[cfg(unix)]
#[gpui::test]
fn a_reply_that_cannot_be_saved_keeps_the_words(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    send_into_sheet(&ws, cx);
    let logs: Vec<PathBuf> = std::fs::read_dir(dir.join(".delu/annotations"))
        .expect("the logs")
        .flatten()
        .map(|e| e.path())
        .collect();
    let mode = |m: u32| {
        for log in &logs {
            std::fs::set_permissions(log, std::fs::Permissions::from_mode(m)).expect("mode");
        }
    };
    mode(0o400);
    confirm(&ws, cx);
    let failed = ws.read_with(cx, |w, _| w.reader.card_failed.is_some());
    mode(0o600);
    assert!(failed, "setup: the card says the save failed");
    assert!(stored(&ws, cx, &card).is_empty());
    assert_eq!(field(&ws, cx), WORDS, "the field keeps the words to retry");
    assert!(on_disk(&dir).contains(WORDS));
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_note_closed_under_the_sheet_keeps_the_words(cx: &mut TestAppContext) {
    let Setup {
        ws,
        cx,
        card,
        dir,
        mock,
        ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    send_into_sheet(&ws, cx);
    open(&ws, cx, "Other.md");
    let before = mock.calls();
    confirm(&ws, cx);
    assert_eq!(mock.calls(), before, "not sent from another note");
    assert!(
        ws.read_with(cx, |w, _| w.reader.card_failed.is_none()),
        "no failure is made up on the other note"
    );
    assert!(on_disk(&dir).contains(WORDS));
    open(&ws, cx, "Parking.md");
    assert_back(&ws, cx, &card);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_note_renamed_under_the_sheet_gets_the_reply(cx: &mut TestAppContext) {
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    send_into_sheet(&ws, cx);
    ws.update(cx, |w, cx| {
        let id = w.current.clone().expect("open");
        w.rename_ahead(&id, &id, "Renamed", cx);
    });
    cx.run_until_parked();
    confirm(&ws, cx);
    draw(cx, &ws, DESKTOP);
    assert_eq!(stored(&ws, cx, &card), [WORDS]);
    assert_eq!(field(&ws, cx), "", "stored, so the field clears");
    assert_eq!(on_disk(&dir), "", "and no draft is left");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_half_typed_reply_is_saved_at_a_pause_and_comes_back(cx: &mut TestAppContext) {
    let Setup {
        ws,
        cx,
        card,
        dir,
        mock,
        ..
    } = setup(cx);
    let note = note_bytes(&dir);
    let calls = mock.calls();
    type_reply(&ws, cx, &card, WORDS);
    pause(cx);
    assert!(on_disk(&dir).contains(WORDS), "saved at the pause");
    assert_eq!(note_bytes(&dir), note, "never in the note");
    let (ws, cx) = restart(ws, cx, &dir);
    assert_back(&ws, cx, &card);
    // the phone's card carries it in its reply pill
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    ws.update_in(cx, |w, window, cx| {
        w.reader.replying = None;
        w.reader_select(None, window, cx);
    });
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card.clone()), window, cx)
    });
    for _ in 0..10 {
        draw(cx, &ws, (390., 844.));
        cx.executor().advance_clock(Duration::from_millis(50));
    }
    assert!(
        cx.debug_bounds("reply-draft").is_some(),
        "the phone card shows the waiting words"
    );
    assert_eq!(mock.calls(), calls);
    assert_eq!(note_bytes(&dir), note);
}

/// Leaving, closing and quitting all go through `flush`: no pause needed.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_half_typed_reply_is_saved_on_the_way_out(cx: &mut TestAppContext) {
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, "seats");
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    assert!(on_disk(&dir).contains("seats"), "saved by a save or a quit");
    cx.simulate_input(" first");
    open(&ws, cx, "Other.md");
    assert!(
        on_disk(&dir).contains("seats first"),
        "saved on leaving the note"
    );
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_draft_goes_when_it_is_sent_emptied_or_its_card_is_gone(cx: &mut TestAppContext) {
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    // emptied
    type_reply(&ws, cx, &card, "no");
    pause(cx);
    assert!(on_disk(&dir).contains("no"), "setup");
    cx.simulate_keystrokes("backspace backspace");
    pause(cx);
    assert_eq!(on_disk(&dir), "", "emptied");
    // Esc in the field
    type_reply(&ws, cx, &card, "no");
    pause(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(on_disk(&dir), "", "discarded with Esc");
    // Fair point folds the card away but keeps it, and the words
    type_reply(&ws, cx, &card, WORDS);
    ws.update(cx, |w, cx| {
        w.reader_act(&card, crate::delu_reader::bridge::Action::Accept, cx)
    });
    assert!(
        on_disk(&dir).contains(WORDS),
        "an accepted card keeps its draft"
    );
    // sent
    type_reply(&ws, cx, &card, "");
    ws.update(cx, |w, cx| w.reader_submit_reply(cx));
    cx.run_until_parked();
    confirm(&ws, cx);
    assert_eq!(stored(&ws, cx, &card), [WORDS], "setup: sent");
    assert_eq!(on_disk(&dir), "", "sent");
    // deleted
    type_reply(&ws, cx, &card, "again");
    pause(cx);
    assert!(on_disk(&dir).contains("again"), "setup");
    ws.update(cx, |w, cx| w.reader_delete(&card, cx));
    cx.run_until_parked();
    assert_eq!(on_disk(&dir), "", "the card is gone");
}

/// Dismiss can be taken back, so the words wait through it; a card still dismissed when the app
/// opens again is gone for good.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_dismissed_cards_draft_waits_for_the_undo(cx: &mut TestAppContext) {
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    let dismiss = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| {
            w.reader_act(&card, crate::delu_reader::bridge::Action::Dismiss, cx)
        })
    };
    dismiss(&ws, cx);
    ws.update(cx, |w, cx| w.reader_undo(&card, cx));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_begin_reply(&card, window, cx)));
    assert_eq!(field(&ws, cx), WORDS, "Undo brings the words back with it");
    dismiss(&ws, cx);
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    assert!(on_disk(&dir).contains(WORDS), "kept while Undo is offered");
    let (_ws, _cx) = restart(ws, cx, &dir);
    assert_eq!(on_disk(&dir), "", "gone with the card");
}
