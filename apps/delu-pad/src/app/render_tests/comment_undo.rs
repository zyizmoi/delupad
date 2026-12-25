//! A comment you delete leaves the line a dismissed one does, "Deleted · Undo", for the same time.
//! Undo brings back the very comment; leaving the note, quitting or the time makes it final; the
//! note itself is never written.

use std::path::{Path, PathBuf};
use std::time::Duration;

use delu_annot::{Annotation, State};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::ai::{own_comment_on, pump_sync};
use super::{
    a_card, draw, mock_bridge, open_files, open_with_text, select_text, select_words, text_block,
};
use crate::app::{View, Workspace};
use crate::shared_store::SharedStore;

const DESKTOP: (f32, f32) = (1440., 900.);
const PHONE: (f32, f32) = (390., 844.);
const NOTE: &str =
    "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n";

fn setup(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, PathBuf) {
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
    let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
    (ws, cx, dir)
}

fn open(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w.entries.iter().find(|e| e.meta.rel == rel);
            let id = id.map(|e| e.id.clone()).expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
}

fn note_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("Parking.md")).expect("the note")
}

/// The comment as it is stored, `None` once it is deleted for good.
fn stored(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> Option<Annotation> {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let b = w.reader.bridge.as_ref().expect("bridge");
        b.annotations(&path)
            .into_iter()
            .find(|a| a.id.as_str() == id)
    })
}

/// Everything about the comment that Undo must bring back (`updated_at` records the two presses).
fn same_comment(before: &Annotation, after: Option<Annotation>) {
    let mut after = after.expect("the comment is there");
    after.updated_at = before.updated_at;
    assert_eq!(&after, before);
}

fn selector(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn shows(cx: &mut VisualTestContext, name: String) -> bool {
    cx.debug_bounds(selector(name)).is_some()
}

fn click(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &str, size: (f32, f32)) {
    let at = cx
        .debug_bounds(selector(name.to_owned()))
        .unwrap_or_else(|| panic!("{name} is drawn"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, ws, size);
}

/// Time passes beyond the offer.
fn time_out(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    draw(cx, ws, size);
}

/// An open card of your own on "quota", clicked, with the keys in the margin (where a card picked
/// before it leaves them).
fn open_own_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let id = own_comment_on(ws, cx, "quota");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_select(None, window, cx)));
    draw(cx, ws, DESKTOP);
    click(cx, ws, &format!("mn-card-{id}"), DESKTOP);
    cx.update(|window, cx| {
        let keys = ws.read(cx).reader.focus.clone();
        window.focus(&keys, cx);
    });
    draw(cx, ws, DESKTOP);
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.selected.clone()),
        Some(id.clone()),
        "setup: the card is open"
    );
    id
}

#[gpui::test]
fn d_on_your_comment_leaves_undo_and_undo_brings_it_back_whole(cx: &mut TestAppContext) {
    let (ws, cx, dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    let (before, note) = (stored(&ws, cx, &id).expect("stored"), note_bytes(&dir));
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    draw(cx, &ws, DESKTOP);
    assert!(
        shows(cx, format!("deleted-line-{id}")),
        "Deleted · Undo stands there"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.reader.comment_count()), 0);
    assert_eq!(
        note_bytes(&dir),
        note,
        "deleting writes nothing into the note"
    );
    click(cx, &ws, "note-undo", DESKTOP);
    assert!(!shows(cx, format!("deleted-line-{id}")));
    same_comment(&before, stored(&ws, cx, &id));
    assert_eq!(ws.read_with(cx, |w, _| w.reader.comment_count()), 1);
    assert_eq!(note_bytes(&dir), note, "nor does Undo");
    // the offer is used up: its timer changes nothing
    time_out(cx, &ws, DESKTOP);
    same_comment(&before, stored(&ws, cx, &id));
}

#[gpui::test]
fn the_delete_button_is_final_when_the_time_runs_out(cx: &mut TestAppContext) {
    let (ws, cx, dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    let note = note_bytes(&dir);
    click(cx, &ws, "own-delete", DESKTOP);
    assert!(shows(cx, format!("deleted-line-{id}")));
    assert!(stored(&ws, cx, &id).is_some(), "kept while Undo is offered");
    time_out(cx, &ws, DESKTOP);
    assert!(!shows(cx, format!("deleted-line-{id}")), "the line is gone");
    assert_eq!(stored(&ws, cx, &id), None, "deleted for good");
    ws.update(cx, |w, cx| w.reader_undo(&id, cx));
    assert_eq!(stored(&ws, cx, &id), None);
    assert_eq!(note_bytes(&dir), note);
}

#[gpui::test]
fn leaving_the_note_makes_a_deletion_final(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    cx.simulate_keystrokes("d");
    open(&ws, cx, "Other.md");
    open(&ws, cx, "Parking.md");
    draw(cx, &ws, DESKTOP);
    assert!(!shows(cx, format!("deleted-line-{id}")));
    assert_eq!(stored(&ws, cx, &id), None);
}

#[gpui::test]
fn quitting_makes_a_deletion_final(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    // every way out saves through here (⌘Q, ⌘W, the close button)
    assert!(ws.update(cx, |w, cx| w.save_for_close(cx, |_, _, _| {})));
    assert_eq!(stored(&ws, cx, &id), None);
}

#[gpui::test]
fn delete_on_a_detached_comment_leaves_undo_in_its_place(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = setup(cx);
    let id = own_comment_on(&ws, cx, "quota");
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    ws.update(cx, |w, _| w.reader.detached_open = true);
    draw(cx, &ws, DESKTOP);
    let entry = ws.read_with(cx, |w, _| w.reader.detached.clone());
    assert_eq!(entry.len(), 1, "setup: the comment is detached");
    let before = stored(&ws, cx, &id).expect("stored");
    click(cx, &ws, "detached-delete", DESKTOP);
    assert!(
        shows(cx, format!("deleted-line-{id}")),
        "in the Detached list"
    );
    assert!(
        !shows(cx, "detached-delete".to_owned()),
        "the entry is that line"
    );
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()),
        "not counted"
    );
    click(cx, &ws, "note-undo", DESKTOP);
    assert_eq!(ws.read_with(cx, |w, _| w.reader.detached.clone()), entry);
    same_comment(&before, stored(&ws, cx, &id));
    click(cx, &ws, "detached-delete", DESKTOP);
    time_out(cx, &ws, DESKTOP);
    assert!(!shows(cx, format!("deleted-line-{id}")));
    assert!(
        !shows(cx, "detached-list".to_owned()),
        "nothing left to list"
    );
    for id in entry[0].all_ids() {
        assert_eq!(stored(&ws, cx, &id), None);
    }
}

#[gpui::test]
fn the_phone_sheet_keeps_the_line_where_the_card_was(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::freeze(Some(Duration::from_millis(500)));
    let (ws, cx, dir) = setup(cx);
    draw(cx, &ws, PHONE);
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 7, 11);
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, PHONE);
    let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field.update(cx, |f, cx| f.set_text("my margin words", cx));
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, PHONE);
    let id = ws.read_with(cx, |w, _| w.reader.cards[0].id.clone());
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(id.clone()), window, cx)
    });
    draw(cx, &ws, PHONE);
    let (before, note) = (stored(&ws, cx, &id).expect("stored"), note_bytes(&dir));
    click(cx, &ws, "own-delete", PHONE);
    assert!(shows(cx, "touch-sheet".to_owned()), "the sheet stays");
    assert!(shows(cx, format!("deleted-line-{id}")));
    assert!(
        !shows(cx, "own-delete".to_owned()),
        "the card is that line now"
    );
    click(cx, &ws, "note-undo", PHONE);
    assert!(
        shows(cx, "own-delete".to_owned()),
        "the card is back in the sheet"
    );
    same_comment(&before, stored(&ws, cx, &id));
    click(cx, &ws, "own-delete", PHONE);
    time_out(cx, &ws, PHONE);
    assert_eq!(ws.read_with(cx, |w, _| w.reader.selected.clone()), None);
    assert_eq!(stored(&ws, cx, &id), None);
    assert_eq!(note_bytes(&dir), note);
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn the_phone_sheets_dismiss_shows_the_same_line(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::freeze(Some(Duration::from_millis(500)));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n",
    );
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, PHONE);
    mock_bridge(&ws, cx);
    let id = a_card(&ws, cx);
    draw(cx, &ws, PHONE);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(id.clone()), window, cx)
    });
    draw(cx, &ws, PHONE);
    click(cx, &ws, "act-dismiss", PHONE);
    assert!(shows(cx, format!("dismissed-line-{id}")));
    click(cx, &ws, "note-undo", PHONE);
    assert_eq!(stored(&ws, cx, &id).map(|a| a.state), Some(State::Open));
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The sheet ends at its action row: no line of hints under it, and the plain sheet's 14 px of
/// room where the phone has no bottom inset.
#[gpui::test]
fn the_phone_sheet_ends_at_its_actions(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::freeze(Some(Duration::from_millis(500)));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n",
    );
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, PHONE);
    mock_bridge(&ws, cx);
    let id = a_card(&ws, cx);
    draw(cx, &ws, PHONE);
    ws.update_in(cx, |w, window, cx| w.reader_select(Some(id), window, cx));
    draw(cx, &ws, PHONE);
    let sheet = cx.debug_bounds("touch-sheet").expect("the sheet");
    let action = cx.debug_bounds("act-dismiss").expect("its actions");
    let below = f32::from(sheet.bottom() - action.bottom());
    assert!((below - 14.).abs() < 1., "{below} px under the actions");
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn two_windows_show_the_same_line_and_either_can_undo(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    let before = stored(&ws, cx, &id).expect("stored");
    let mut app = cx.cx.clone();
    let (b, bx) = app.add_window_view(Workspace::new);
    let mut bx = bx.clone();
    open(&b, &mut bx, "Parking.md");
    draw(&mut bx, &b, DESKTOP);
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    draw(&mut bx, &b, DESKTOP);
    assert!(
        shows(&mut bx, format!("deleted-line-{id}")),
        "the other window too"
    );
    click(&mut bx, &b, "note-undo", DESKTOP);
    draw(cx, &ws, DESKTOP);
    assert!(!shows(cx, format!("deleted-line-{id}")));
    assert_eq!(ws.read_with(cx, |w, _| w.reader.comment_count()), 1);
    same_comment(&before, stored(&ws, cx, &id));
    // the window that deleted leaves the note: final in both
    ws.update(cx, |w, cx| w.reader_delete(&id, cx));
    open(&ws, cx, "Other.md");
    draw(&mut bx, &b, DESKTOP);
    assert!(!shows(&mut bx, format!("deleted-line-{id}")));
    assert_eq!(stored(&b, &mut bx, &id), None);
}

/// Every page a note is left for writes the deletion, the folder page included.
#[gpui::test]
fn leaving_for_any_page_makes_a_deletion_final(cx: &mut TestAppContext) {
    let (ws, cx, dir) = setup(cx);
    let note = note_bytes(&dir);
    for page in [
        View::Folder,
        View::Settings,
        View::Graph,
        View::Trash,
        View::Quick(crate::delu_shell::Quick::Today),
    ] {
        open(&ws, cx, "Parking.md");
        cx.update(|window, cx| {
            let ed = ws.read(cx).editor.clone().expect("editor");
            let keys = ed.read(cx).focus.clone();
            window.focus(&keys, cx);
        });
        draw(cx, &ws, DESKTOP);
        let id = open_own_card(&ws, cx);
        cx.simulate_keystrokes("d");
        cx.run_until_parked();
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                if page == View::Folder {
                    let folder = w.default_folder().expect("the folder's page");
                    assert!(w.open_folder(&w.store.key(&folder), window, cx));
                } else {
                    w.show_view(page, cx);
                }
            })
        });
        cx.run_until_parked();
        draw(cx, &ws, DESKTOP);
        assert!(
            cx.update(|_, cx| cx
                .try_global::<crate::delu_reader::state::UndoList>()
                .is_none_or(|l| l.of(&id).is_none())),
            "the offer is over on {page:?}"
        );
        ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
        open(&ws, cx, "Parking.md");
        draw(cx, &ws, DESKTOP);
        assert!(!shows(cx, format!("deleted-line-{id}")), "{page:?}");
        assert_eq!(stored(&ws, cx, &id), None, "deleted for good on {page:?}");
    }
    // the note's words are untouched (leaving saves it, with its id line)
    assert!(note_bytes(&dir).ends_with(&note));
}

/// A crash or a closed tab inside the offer: nothing wrote the deletion, so your comment is back.
#[gpui::test]
fn a_crash_inside_the_offer_brings_your_comment_back(cx: &mut TestAppContext) {
    let (ws, cx, dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    let (before, note) = (stored(&ws, cx, &id).expect("stored"), note_bytes(&dir));
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    assert_eq!(
        stored(&ws, cx, &id).map(|a| a.state),
        Some(State::Dismissed)
    );
    // the run ends here: its offers are lost with it, and a new one starts on the same files
    cx.update(|window, cx| {
        cx.set_global(crate::delu_reader::state::UndoList::default());
        window.remove_window();
    });
    let mut app = cx.cx.clone();
    let (b, bx) = app.add_window_view(Workspace::new);
    let mut bx = bx.clone();
    open(&b, &mut bx, "Other.md");
    open(&b, &mut bx, "Parking.md");
    draw(&mut bx, &b, DESKTOP);
    same_comment(&before, stored(&b, &mut bx, &id));
    assert_eq!(b.read_with(&bx, |w, _| w.reader.comment_count()), 1);
    assert_eq!(note_bytes(&dir), note);
}

/// A second window opening the note inside the offer leaves it on offer.
#[gpui::test]
fn another_window_opening_the_note_leaves_the_offer(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = setup(cx);
    let id = open_own_card(&ws, cx);
    cx.simulate_keystrokes("d");
    cx.run_until_parked();
    let mut app = cx.cx.clone();
    let (b, bx) = app.add_window_view(Workspace::new);
    let mut bx = bx.clone();
    open(&b, &mut bx, "Parking.md");
    draw(&mut bx, &b, DESKTOP);
    assert!(shows(&mut bx, format!("deleted-line-{id}")));
    assert_eq!(
        stored(&b, &mut bx, &id).map(|a| a.state),
        Some(State::Dismissed)
    );
}

/// Rewrites the commented sentence through the editor, outside the commented word.
fn change_the_sentence(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    select_words(ws, cx, "ferry town");
    cx.simulate_input("harbour city");
    cx.run_until_parked();
}

/// Undo on changed words gives the "text changed" look of a comment that was never deleted.
#[gpui::test]
fn undo_after_an_edit_marks_the_comment_as_one_never_deleted(cx: &mut TestAppContext) {
    // Undo after the mirror has taken the new words in, and inside the pause before it has
    for (deleted, synced) in [(false, true), (true, true), (true, false)] {
        let (ws, cx, _dir) = setup(cx);
        let id = open_own_card(&ws, cx);
        if deleted {
            cx.simulate_keystrokes("d");
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            let ed = ws.read(cx).editor.clone().expect("editor");
            let keys = ed.read(cx).focus.clone();
            window.focus(&keys, cx);
        });
        change_the_sentence(&ws, cx);
        if synced {
            // within the offer's 8 s
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
        }
        if deleted {
            ws.update(cx, |w, cx| w.reader_undo(&id, cx));
        }
        pump_sync(cx);
        assert_eq!(
            stored(&ws, cx, &id).map(|a| a.state),
            Some(State::Stale),
            "deleted: {deleted}, synced: {synced}"
        );
        cx.update(|window, _| window.remove_window());
    }
}
