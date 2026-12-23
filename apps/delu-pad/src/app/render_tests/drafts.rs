//! Words a person typed into a reply are never lost: they stay until the reply is stored, whatever
//! the permission sheet is answered, and a half-typed one is saved beside the note's comments
//! (`.delu/drafts/`), never in the note, and never sent by itself.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_ai::MockLlm;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{a_card, draw, open_files, ready_remote, select_text, text_block};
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
        // a new process has no Undo on offer
        cx.set_global(crate::delu_reader::state::UndoList::default());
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let log = crate::leak_check::watch_log(&["Parking.md", WORDS, "nobody disagrees"]);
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
    assert!(log.wrote("Delu saving a card action failed"));
    assert!(stored(&ws, cx, &card).is_empty());
    assert_eq!(field(&ws, cx), WORDS, "the field keeps the words to retry");
    assert!(on_disk(&dir).contains(WORDS));
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_note_closed_under_the_sheet_keeps_the_words(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    assert!(
        on_disk(&dir).contains("again"),
        "kept while Undo is offered"
    );
    ws.update(cx, |w, cx| w.reader_undo(&card, cx));
    assert_eq!(
        draft(&ws, cx, &card).as_deref(),
        Some("again"),
        "back with it"
    );
    ws.update(cx, |w, cx| w.reader_delete(&card, cx));
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert_eq!(on_disk(&dir), "", "the card is gone");
}

/// A second window that opens the note while the card's Undo is on offer leaves the half-typed
/// reply alone, dismissed or deleted; it goes only when no window can undo any more.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_window_opened_during_undo_keeps_the_half_typed_reply(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    front(cx);
    for delete in [false, true] {
        type_reply(&ws, cx, &card, if delete { "" } else { WORDS });
        pause(cx);
        assert_eq!(saved(&dir), WORDS, "setup");
        ws.update(cx, |w, cx| {
            if delete {
                w.reader_delete(&card, cx)
            } else {
                w.reader_act(&card, crate::delu_reader::bridge::Action::Dismiss, cx)
            }
        });
        let (b, mut bx) = second(cx);
        b.update(&mut bx, |w, cx| w.reader_keep_drafts(cx));
        assert_eq!(saved(&dir), WORDS, "delete={delete}: the draft stays");
        bx.update(|window, _| window.remove_window());
        drop(b);
        front(cx);
        ws.update(cx, |w, cx| w.reader_undo(&card, cx));
        assert_eq!(
            draft(&ws, cx, &card).as_deref(),
            Some(WORDS),
            "delete={delete}"
        );
    }
    // once no window can undo, it goes with the card
    ws.update(cx, |w, cx| w.reader_delete(&card, cx));
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert_eq!(saved(&dir), "");
}

/// Dismiss can be taken back, so the words wait through it; a card still dismissed when the app
/// opens again is gone for good.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_dismissed_cards_draft_waits_for_the_undo(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

/// A second window on the same library and the same note.
fn second(cx: &mut VisualTestContext) -> (Entity<Workspace>, VisualTestContext) {
    let mut app = cx.cx.clone();
    let (ws, cx) = app.add_window_view(Workspace::new);
    let mut cx = cx.clone();
    front(&mut cx);
    ws.update(&mut cx, |w, _| w.reader.window_active = true);
    open(&ws, &mut cx, "Parking.md");
    draw(&mut cx, &ws, DESKTOP);
    (ws, cx)
}

/// The person turns to this window.
fn front(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// A click elsewhere: the reply field closes.
fn close_field(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_select(None, window, cx)));
    cx.run_until_parked();
}

fn draft(ws: &Entity<Workspace>, cx: &mut VisualTestContext, card: &str) -> Option<String> {
    ws.read_with(cx, |w, _| w.reader.drafts.get(card).cloned())
}

/// The one draft file's words, `""` with none.
fn saved(dir: &Path) -> String {
    let text = on_disk(dir);
    serde_json::from_str::<std::collections::BTreeMap<String, String>>(&text)
        .ok()
        .and_then(|m| m.into_values().next())
        .unwrap_or(text)
}

/// Window A types "abc" and leaves the field open; window B opens the same card and types " def".
macro_rules! two_windows {
    ($cx:ident => $a:ident, $ax:ident, $b:ident, $bx:ident, $card:ident, $dir:ident) => {
        let Setup {
            ws: $a,
            cx: $ax,
            card: $card,
            dir: $dir,
            ..
        } = setup($cx);
        front($ax);
        type_reply(&$a, $ax, &$card, "abc");
        pause($ax);
        assert_eq!(saved(&$dir), "abc", "setup");
        #[allow(unused_mut, reason = "not every test closes it")]
        let ($b, mut $bx) = second($ax);
        type_reply(&$b, &mut $bx, &$card, " def");
        pause(&mut $bx);
        assert_eq!(saved(&$dir), "abc def", "setup");
    };
}

/// The review's steps: A, untouched since, never writes its old field over B's newer words.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_window_that_typed_nothing_takes_the_other_windows_words(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    close_field(&b, &mut bx);
    front(ax);
    assert_eq!(field(&a, ax), "abc def", "into the open field too");
    front(&mut bx);
    pause(&mut bx);
    assert_eq!(saved(&dir), "abc def");
    assert_eq!(draft(&b, &mut bx, &card).as_deref(), Some("abc def"));
}

/// The look keeps the caret where the words before it are the same.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn words_taken_from_another_window_leave_the_caret_in_place(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup {
        ws: a,
        cx: ax,
        card,
        dir,
        ..
    } = setup(cx);
    front(ax);
    type_reply(&a, ax, &card, "abc");
    ax.simulate_keystrokes("left");
    pause(ax);
    let (b, mut bx) = second(ax);
    type_reply(&b, &mut bx, &card, " def");
    pause(&mut bx);
    front(ax);
    ax.simulate_input("X");
    pause(ax);
    assert_eq!(field(&a, ax), "abXc def");
    assert_eq!(saved(&dir), "abXc def");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_reply_sent_in_another_window_does_not_come_back(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    super::ai::fake_bridge(&b, &mut bx);
    b.update(&mut bx, |w, cx| {
        w.reader.window_active = true;
        w.reader_submit_reply(cx)
    });
    bx.run_until_parked();
    confirm(&b, &mut bx);
    assert_eq!(stored(&b, &mut bx, &card), ["abc def"], "setup: sent");
    assert_eq!(saved(&dir), "", "setup");
    front(ax);
    assert_eq!(field(&a, ax), "", "the old field clears");
    a.update(ax, |w, cx| assert!(w.flush(cx)));
    open(&a, ax, "Other.md");
    assert_eq!(saved(&dir), "");
    assert_eq!(draft(&a, ax, &card), None);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_reply_thrown_away_in_another_window_does_not_come_back(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    bx.simulate_keystrokes("escape");
    bx.run_until_parked();
    assert_eq!(saved(&dir), "", "setup: thrown away");
    front(ax);
    assert_eq!(field(&a, ax), "", "the old field clears");
    a.update(ax, |w, cx| assert!(w.flush(cx)));
    open(&a, ax, "Other.md");
    assert_eq!(saved(&dir), "");
    assert_eq!(draft(&a, ax, &card), None);
}

/// Both hold new words (A's typed without a look at the file): the saved ones, then this window's.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn new_words_in_both_windows_are_both_kept(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    ax.simulate_input(" xyz");
    pause(ax);
    assert_eq!(saved(&dir), "abc def abc xyz");
    assert_eq!(field(&a, ax), "abc def abc xyz", "shown, not only filed");
    pause(ax);
    a.update(ax, |w, cx| assert!(w.flush(cx)));
    assert_eq!(saved(&dir), "abc def abc xyz", "joined once");
    front(ax);
    front(&mut bx);
    assert_eq!(field(&b, &mut bx), "abc def abc xyz");
}

/// A closes without having been looked at since B typed; then B does, with A left behind.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_closed_window_writes_no_old_words(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    assert!(ax.simulate_close(), "saved, so it may close");
    ax.update(|window, _| window.remove_window());
    drop(a);
    ax.run_until_parked();
    assert_eq!(saved(&dir), "abc def");
    open(&b, &mut bx, "Other.md");
    open(&b, &mut bx, "Parking.md");
    assert_eq!(draft(&b, &mut bx, &card).as_deref(), Some("abc def"));
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_newer_words_come_back_after_a_restart(cx: &mut TestAppContext) {
    two_windows!(cx => a, ax, b, bx, card, dir);
    // quit: every window saves, the one not looked at last
    b.update(&mut bx, |w, cx| w.reader_keep_drafts(cx));
    a.update(ax, |w, cx| w.reader_keep_drafts(cx));
    bx.update(|window, _| window.remove_window());
    drop(b);
    let (ws, cx) = restart(a, ax, &dir);
    assert_eq!(saved(&dir), "abc def");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_begin_reply(&card, window, cx)));
    assert_eq!(field(&ws, cx), "abc def");
}

/// The sheet holds A's reply while B types on: what is sent goes, the newer words stay a draft.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn words_typed_elsewhere_under_the_sheet_stay(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup {
        ws: a,
        cx: ax,
        card,
        dir,
        ..
    } = setup(cx);
    front(ax);
    type_reply(&a, ax, &card, WORDS);
    send_into_sheet(&a, ax);
    let (b, mut bx) = second(ax);
    type_reply(&b, &mut bx, &card, " and bikes");
    pause(&mut bx);
    front(ax);
    close_field(&a, ax);
    confirm(&a, ax);
    assert_eq!(stored(&a, ax, &card), [WORDS], "setup: sent");
    assert_eq!(saved(&dir), format!("{WORDS} and bikes"));
}

/// A drafts file that cannot be read is not a thrown-away reply.
#[cfg(unix)]
#[gpui::test]
fn an_unreadable_drafts_file_empties_no_field(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use std::os::unix::fs::PermissionsExt as _;
    let Setup {
        ws, cx, card, dir, ..
    } = setup(cx);
    type_reply(&ws, cx, &card, WORDS);
    pause(cx);
    let file = std::fs::read_dir(dir.join(".delu/drafts"))
        .expect("the drafts")
        .flatten()
        .map(|e| e.path())
        .next()
        .expect("one file");
    let mode =
        |m: u32| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).expect("mode");
    mode(0o000);
    ws.update(cx, |w, cx| w.reader_keep_drafts(cx));
    let (text, kept) = (field(&ws, cx), draft(&ws, cx, &card));
    mode(0o600);
    assert_eq!(text, WORDS);
    assert_eq!(kept.as_deref(), Some(WORDS));
    assert_eq!(saved(&dir), WORDS);
}

// A comment of one's own, not yet sent: its words are a draft until Done, as a reply's are.

/// The words are selected and the comment's field opened on them (the margin note key).
fn start_comment(ws: &Entity<Workspace>, cx: &mut VisualTestContext, a: usize, b: usize) {
    let (block, _) = text_block(ws, cx);
    select_text(ws, cx, block, a, b);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    draw(cx, ws, DESKTOP);
}

/// The comments of the open note in its store, with their words: what exists, not what is drafted.
fn comments_in_store(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    ws.read_with(cx, |w, _| {
        let (Some(path), Some(b)) = (w.reader.path.as_deref(), w.reader.bridge.as_ref()) else {
            return Vec::new();
        };
        b.annotations(path)
            .iter()
            .filter(|a| a.kind == delu_annot::Kind::Comment)
            .map(|a| (a.id.to_string(), a.body.clone()))
            .collect()
    })
}

/// What the margin, the bar and the pill count.
fn counted(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.read_with(cx, |w, _| w.reader.comment_count())
}

/// The id of the comment not yet sent whose field is open.
fn unsent(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, _| {
        w.reader
            .editing
            .clone()
            .filter(|id| crate::delu_reader::own::is_draft_id(id))
    })
}

fn note_field(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.to_string())
}

/// The draft cards in the margin.
fn draft_cards(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.read_with(cx, |w, _| {
        w.reader.cards.iter().filter(|c| c.is_draft()).count()
    })
}

/// Typing a new comment and closing it without Done makes no comment: nothing is stored, nothing
/// is counted, the note is untouched, and the words come back on the same words.
#[gpui::test]
fn a_new_comment_stays_a_draft_until_done(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup { ws, cx, dir, .. } = setup(cx);
    let (note, stored, count) = (
        note_bytes(&dir),
        comments_in_store(&ws, cx),
        counted(&ws, cx),
    );
    start_comment(&ws, cx, 0, 8);
    let id = unsent(&ws, cx).expect("the field is open on a comment not yet sent");
    cx.simulate_input("my own words");
    cx.run_until_parked();
    assert_eq!(
        draft(&ws, cx, &id).as_deref(),
        Some("my own words"),
        "typed words are the draft"
    );
    assert_eq!(
        comments_in_store(&ws, cx),
        stored,
        "nothing is stored while typing"
    );
    assert_eq!(
        counted(&ws, cx),
        count,
        "no comment is counted while typing"
    );
    assert_eq!(
        draft_cards(&ws, cx),
        1,
        "the draft stands in the margin while it is written"
    );
    pause(cx);
    assert!(
        on_disk(&dir).contains("my own words"),
        "the draft file keeps the words"
    );
    assert_eq!(note_bytes(&dir), note, "the note file is untouched");
    // closed without Done
    close_field(&ws, cx);
    draw(cx, &ws, DESKTOP);
    assert_eq!(
        comments_in_store(&ws, cx),
        stored,
        "closing makes no comment"
    );
    assert_eq!(counted(&ws, cx), count, "closing changes no count");
    assert_eq!(note_bytes(&dir), note, "the note file is still untouched");
    assert!(unsent(&ws, cx).is_none(), "the field is closed");
    assert!(
        cx.debug_bounds("comment-draft").is_some(),
        "its words wait in the margin, in the field's own box"
    );
    assert_eq!(
        draft(&ws, cx, &id).as_deref(),
        Some("my own words"),
        "the words are kept"
    );
    assert_eq!(draft_cards(&ws, cx), 1, "the draft is still in the margin");
    // back on the same words: the draft returns
    start_comment(&ws, cx, 0, 8);
    assert_eq!(
        unsent(&ws, cx).as_deref(),
        Some(id.as_str()),
        "the same draft"
    );
    assert_eq!(note_field(&ws, cx), "my own words", "the words come back");
    // Done is the one thing that makes the comment
    cx.update(|_, cx| ws.update(cx, |w, cx| w.reader_note_submit(cx)));
    draw(cx, &ws, DESKTOP);
    let made = comments_in_store(&ws, cx);
    assert_eq!(made.len(), stored.len() + 1, "Done makes one comment");
    assert!(made.iter().any(|(_, body)| body == "my own words"));
    assert_eq!(counted(&ws, cx), count + 1, "and it is counted");
    assert_eq!(draft_cards(&ws, cx), 0, "no draft is left");
    assert_eq!(draft(&ws, cx, &id), None);
    pause(cx);
    assert!(
        !on_disk(&dir).contains("my own words"),
        "the draft file lets go of it"
    );
}

/// A new comment opened and closed with nothing typed keeps nothing, and so does one whose words
/// were typed and taken out again.
#[gpui::test]
fn an_empty_new_comment_is_kept_nowhere(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup { ws, cx, dir, .. } = setup(cx);
    let (stored, count) = (comments_in_store(&ws, cx), counted(&ws, cx));
    start_comment(&ws, cx, 0, 8);
    close_field(&ws, cx);
    draw(cx, &ws, DESKTOP);
    assert_eq!(draft_cards(&ws, cx), 0, "no card is kept for nothing");
    assert!(ws.read_with(cx, |w, _| w.reader.drafts.is_empty()));
    start_comment(&ws, cx, 0, 8);
    cx.simulate_input("oops");
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.reader.note_field.update(cx, |f, cx| f.set_text("", cx));
        w.reader_stash_drafts(cx);
    });
    close_field(&ws, cx);
    pause(cx);
    assert!(
        ws.read_with(cx, |w, _| w.reader.drafts.is_empty()),
        "emptied words keep nothing"
    );
    assert_eq!(on_disk(&dir), "", "and nothing is on disk");
    assert_eq!(comments_in_store(&ws, cx), stored);
    assert_eq!(counted(&ws, cx), count);
    // Done on an emptied field sends nothing either
    start_comment(&ws, cx, 0, 8);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.reader_note_submit(cx)));
    assert_eq!(
        comments_in_store(&ws, cx),
        stored,
        "Done with no words makes no comment"
    );
    assert_eq!(draft_cards(&ws, cx), 0);
}

/// Esc is the person's own discard, as it is in a reply: the draft goes with it.
#[gpui::test]
fn escape_lets_a_new_comment_go(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup { ws, cx, dir, .. } = setup(cx);
    let stored = comments_in_store(&ws, cx);
    start_comment(&ws, cx, 0, 8);
    cx.simulate_input("never mind");
    cx.run_until_parked();
    pause(cx);
    assert!(on_disk(&dir).contains("never mind"));
    ws.update(cx, |w, cx| w.reader_note_cancel(cx));
    pause(cx);
    assert!(ws.read_with(cx, |w, _| w.reader.drafts.is_empty()));
    assert_eq!(on_disk(&dir), "");
    assert_eq!(comments_in_store(&ws, cx), stored);
}

/// The draft is still there after the app is closed and opened again, in the margin and in its
/// field; opening it and pressing Done sends it.
#[gpui::test]
fn a_new_comment_draft_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let Setup { ws, cx, dir, .. } = setup(cx);
    start_comment(&ws, cx, 0, 8);
    cx.simulate_input("half a thought");
    cx.run_until_parked();
    close_field(&ws, cx);
    pause(cx);
    let (ws, cx) = restart(ws, cx, &dir);
    let stored = comments_in_store(&ws, cx);
    ws.update(cx, |w, cx| w.reader_keep_drafts(cx));
    ws.update(cx, |w, cx| w.reader_refresh(cx));
    draw(cx, &ws, DESKTOP);
    assert_eq!(draft_cards(&ws, cx), 1, "the draft is in the margin again");
    assert!(
        stored.iter().all(|(_, body)| body != "half a thought"),
        "and is no comment"
    );
    let id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.is_draft())
            .map(|c| c.id.clone())
    });
    let id = id.expect("the draft card");
    // a press on it opens its field, with the words
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_show(id.clone(), window, cx)));
    draw(cx, &ws, DESKTOP);
    assert_eq!(unsent(&ws, cx).as_deref(), Some(id.as_str()));
    assert_eq!(note_field(&ws, cx), "half a thought");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.reader_note_submit(cx)));
    assert!(
        comments_in_store(&ws, cx)
            .iter()
            .any(|(_, body)| body == "half a thought")
    );
}
