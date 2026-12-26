//! What a note without a title is called, what a card says at its foot, and what the app says once a
//! note or a folder has gone somewhere else.

use super::{draw, open_files};
use crate::app::{View, Workspace};
use crate::note_name::Named;
use crate::store::EntryKey;
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};

const DESK: (f32, f32) = (1360., 900.);

/// A window over one library of these notes, the sidebar shown and every folder unfolded.
fn library<'a>(
    cx: &'a mut TestAppContext,
    files: &[(&str, &str)],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        let folders: Vec<EntryKey> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(crate::store::Entry::key)
            .collect();
        w.expanded.extend(folders);
        cx.notify();
    });
    draw(cx, &ws, DESK);
    (ws, cx)
}

fn key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == rel);
        e.unwrap_or_else(|| panic!("{rel} is listed")).key()
    })
}

fn root(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> std::path::PathBuf {
    ws.read_with(cx, |w, _| w.store.shown_tops().remove(0).2)
}

fn toasts(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| crate::design::toast::titles(cx))
}

fn drawn(cx: &mut VisualTestContext, name: &str) -> Bounds<Pixels> {
    cx.update(|window, _| window.debug_bounds(name))
        .unwrap_or_else(|| panic!("{name} is drawn"))
}

/// Five new notes used to read "Untitled", "Untitled (2)" … and no more. Their files keep the names.
#[gpui::test]
fn notes_without_a_title_are_told_apart(cx: &mut TestAppContext) {
    let files = [
        ("Untitled", "\n"),
        ("Untitled (2)", "Milk and eggs\n\nand bread\n"),
        ("Alpha", "Words.\n"),
    ];
    let (ws, cx) = library(cx, &files);
    let shown = |rel: &str, cx: &mut VisualTestContext| {
        let id = key(&ws, cx, rel).id().to_owned();
        ws.read_with(cx, |w, _| {
            let mut rows = w.sidebar_model.rows.iter();
            let row = rows.find(|r| r.id == id).expect("a row").clone();
            (row.title.to_string(), row.named, row.tail().is_some())
        })
    };
    assert_eq!(
        shown("Untitled (2).md", cx),
        ("Milk and eggs".to_owned(), Named::Words, false)
    );
    assert_eq!(
        shown("Alpha.md", cx),
        ("Alpha".to_owned(), Named::Title, false)
    );
    let (name, by, _) = shown("Untitled.md", cx);
    assert_eq!((name.as_str(), by), ("Untitled", Named::Blank));

    // when it last changed stands where a folder has its number
    let row = ws.read_with(cx, |w, _| {
        let blank = |r: &&crate::sidebar_model::TreeRow| r.named == Named::Blank;
        let mut row = w.sidebar_model.rows.iter().find(blank).expect("it").clone();
        row.modified = delu_doc::time::now().saturating_sub(300);
        row
    });
    assert_eq!(row.tail().as_deref(), Some("5 min ago"));
    let root = root(&ws, cx);
    for (name, _) in files {
        assert!(root.join(format!("{name}.md")).exists(), "{name}");
    }
}

/// An empty note was a whole blank card with one word on it.
#[gpui::test]
fn a_note_card_has_its_last_edit_and_an_empty_one_says_so(cx: &mut TestAppContext) {
    let files = [("Box/Untitled", "\n"), ("Box/Alpha", "Words.\n")];
    let (ws, cx) = library(cx, &files);
    let page = key(&ws, cx, "Box").id().to_owned();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&page, window, cx)));
    ws.update(cx, |w, _| w.folder_page.grid = true);
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let (blank, alpha) = (
        key(&ws, cx, "Box/Untitled.md"),
        key(&ws, cx, "Box/Alpha.md"),
    );
    for note in [&blank, &alpha] {
        drawn(cx, &format!("note-edited-{}", note.id()));
    }
    drawn(cx, &format!("note-empty-{}", blank.id()));
    let words = format!("note-empty-{}", alpha.id());
    let said = cx.update(|window, _| window.debug_bounds(&words));
    assert!(said.is_none(), "a note with words is not empty");
}

/// The dialog said which library the note was from, and let you pick the folder it was in.
#[gpui::test]
fn the_move_dialog_marks_the_folder_the_note_is_in(cx: &mut TestAppContext) {
    let files = [("Main/Sub/Alpha", "Words.\n"), ("Dest/Keep", "Words.\n")];
    let (ws, cx) = library(cx, &files);
    let (alpha, sub, dest) = (
        key(&ws, cx, "Main/Sub/Alpha.md"),
        key(&ws, cx, "Main/Sub"),
        key(&ws, cx, "Dest"),
    );
    ws.update_in(cx, |w, window, cx| {
        w.open_move_rows(vec![alpha.clone()], window, cx)
    });
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let home = drawn(cx, &format!("move-{}", sub.id()));
    let mark = drawn(cx, "move-here");
    assert!(
        home.top() <= mark.top() && mark.bottom() <= home.bottom(),
        "the mark {mark:?} is on the folder's row {home:?}"
    );
    let target = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.move_dlg.as_ref().expect("open").target.clone().flatten()
        })
    };
    cx.simulate_click(home.center(), Modifiers::none());
    assert_eq!(target(&ws, cx), None, "it is there already");
    let other = drawn(cx, &format!("move-{}", dest.id()));
    cx.simulate_click(other.center(), Modifiers::none());
    assert_eq!(target(&ws, cx), Some(dest));
}

#[gpui::test]
fn a_move_says_what_went_where_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let files = [("Alpha", "Words.\n"), ("Dest/Keep", "Words.\n")];
    let (ws, cx) = library(cx, &files);
    let (alpha, dest, root) = (
        key(&ws, cx, "Alpha.md"),
        key(&ws, cx, "Dest"),
        root(&ws, cx),
    );
    ws.update(cx, |w, cx| w.move_keys(&[alpha], Some(dest), cx));
    assert!(
        toasts(cx).is_empty(),
        "nothing is said before it is written"
    );
    cx.run_until_parked();
    assert!(root.join("Dest/Alpha.md").exists());
    assert_eq!(toasts(cx), ["Moved \u{201c}Alpha\u{201d} to Dest"]);

    let undone = cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo"));
    assert!(undone, "the message has Undo");
    cx.run_until_parked();
    assert!(root.join("Alpha.md").exists());
    assert!(!root.join("Dest/Alpha.md").exists());
}

/// Its Undo would do nothing: a message goes when its move is taken back with the keys, and when
/// a later move takes its place.
#[gpui::test]
fn a_moves_message_goes_with_its_undo(cx: &mut TestAppContext) {
    let files = [
        ("Alpha", "Words.\n"),
        ("Beta", "Words.\n"),
        ("Dest/Keep", "Words.\n"),
    ];
    let (ws, cx) = library(cx, &files);
    let dest = key(&ws, cx, "Dest");
    let go = |cx: &mut VisualTestContext, rel: &str| {
        let note = key(&ws, cx, rel);
        ws.update(cx, |w, cx| w.move_keys(&[note], Some(dest.clone()), cx));
        cx.run_until_parked();
        crate::clock::advance(std::time::Duration::from_millis(400));
        draw(cx, &ws, DESK);
    };
    go(cx, "Alpha.md");
    go(cx, "Beta.md");
    assert_eq!(toasts(cx), ["Moved \u{201c}Beta\u{201d} to Dest"]);

    ws.update_in(cx, |w, window, cx| window.focus(&w.focus, cx));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, DESK);
    assert_eq!(toasts(cx), ["Undone: Move"]);
}

/// A folder of 59 notes used to go with the words of one empty note.
#[gpui::test]
fn deleting_a_folder_says_how_many_notes_went(cx: &mut TestAppContext) {
    let files = [
        ("Ideas/One", "Words.\n"),
        ("Ideas/Old/Two", "Words.\n"),
        ("Alpha", "Words.\n"),
    ];
    let (ws, cx) = library(cx, &files);
    let ideas = key(&ws, cx, "Ideas");
    ws.update_in(cx, |w, window, cx| w.delete_rows(&[ideas], window, cx));
    cx.run_until_parked();
    assert_eq!(
        toasts(cx),
        ["Moved \u{201c}Ideas\u{201d} and 2 notes to Trash"]
    );
}

#[gpui::test]
fn the_library_menu_ends_with_the_trash(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &[("Alpha", "Words.\n")]);
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let (settings, trash) = (
        drawn(cx, "library-settings-row"),
        drawn(cx, "library-trash"),
    );
    assert!(trash.top() >= settings.bottom(), "Trash is last");
    cx.simulate_click(trash.center(), Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.view == View::Trash && !w.shell.lib_open);
    });
}

/// Choosing says what to do while nothing is chosen, then how many are.
#[test]
fn the_choosing_bar_says_what_to_do_and_then_how_many() {
    assert_eq!(crate::sidebar::chosen_words(0), "Choose notes");
    assert_eq!(crate::sidebar::chosen_words(1), "1 selected");
    assert_eq!(crate::sidebar::chosen_words(3), "3 selected");
}

/// A plain message goes when Settings opens over what it was about. One with Undo stays its time.
#[gpui::test]
fn settings_puts_a_plain_message_away_and_keeps_undo(cx: &mut TestAppContext) {
    for undo in [false, true] {
        let (ws, cx) = library(cx, &[("Alpha", "# Alpha\n\nx\n")]);
        let mut toast = crate::design::Toast::new(crate::design::ToastTone::Success, "Moved");
        if undo {
            toast = toast.action("Undo", |_, _| {});
        }
        ws.update(cx, |w, cx| w.show_toast_with(toast, cx));
        draw(cx, &ws, DESK);
        draw(cx, &ws, DESK);
        assert!(cx.debug_bounds("toaster").is_some(), "the message is up");
        ws.update(cx, |w, cx| {
            w.open_settings(crate::settings::Page::General, cx)
        });
        for _ in 0..4 {
            draw(cx, &ws, DESK);
            crate::clock::advance(std::time::Duration::from_millis(300));
            cx.run_until_parked();
        }
        assert_eq!(cx.debug_bounds("toaster").is_some(), undo, "undo: {undo}");
    }
}

/// The palette's row of a note without a title says its first words, as every list does.
#[gpui::test]
fn the_palette_names_an_untitled_note_by_its_words(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &[("Untitled", "Parking quotas are copied.\n")]);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_search(window, cx)));
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let shown = ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == "Untitled.md");
        let id = e.expect("listed").id.clone();
        let labels = w.title_labels.borrow();
        labels.get(&id).map(|(_, text, _)| text.to_string())
    });
    assert_eq!(shown.as_deref(), Some("Parking quotas are copied."));
}
