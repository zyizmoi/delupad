//! Every way of making a note writes a Markdown file, which Delu reads. A note still in the
//! old format says why Delu is not there and offers Convert to Markdown.

use super::{draw, open_files, open_in_subfolder};
use crate::app::Workspace;
use gpui::{Context, Entity, Modifiers, TestAppContext, VisualTestContext, Window};
use std::collections::BTreeSet;

const PHONE: (f32, f32) = (390., 844.);
const DESK: (f32, f32) = (1280., 800.);

/// An old-format note file: its title and one paragraph.
pub(super) fn old_note(title: &str, block: delu_doc::model::Block) -> String {
    delu_doc::docxml::serialize(&delu_doc::model::Document {
        title: delu_doc::model::RichText::plain(title),
        blocks: vec![block],
        ..Default::default()
    })
}

fn files(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> BTreeSet<String> {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .map(|e| e.meta.rel.clone())
            .collect()
    })
}

fn id_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .map(|e| e.id.clone())
            .expect("listed")
    })
}

fn act(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    cx.update(|window, app| ws.update(app, |w, cx| f(w, window, cx)));
    cx.run_until_parked();
}

/// The files `f` makes are all Markdown.
fn makes_markdown(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    what: &str,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    let before = files(ws, cx);
    act(ws, cx, f);
    let made: Vec<String> = files(ws, cx).difference(&before).cloned().collect();
    assert!(
        !made.is_empty() && made.iter().all(|r| r.ends_with(".md")),
        "{what} made {made:?}"
    );
}

#[gpui::test]
fn new_note_in_a_folders_menu_writes_markdown(cx: &mut TestAppContext) {
    let (ws, cx, _) = open_in_subfolder(cx);
    draw(cx, &ws, PHONE);
    let essays = id_of(&ws, cx, "Essays");
    // chosen from the open drawer
    ws.update(cx, |w, _| w.mobile.drawer = true);
    let before = files(&ws, cx);
    act(&ws, cx, |w, window, cx| w.new_child(&essays, window, cx));
    draw(cx, &ws, PHONE);
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is not left over the new note"
    );
    assert_eq!(files(&ws, cx), before, "no file before the first letter");
    cx.simulate_input("a");
    cx.run_until_parked();
    let made: Vec<String> = files(&ws, cx).difference(&before).cloned().collect();
    assert_eq!(made, ["Essays/Untitled.md"]);
    assert!(
        ws.read_with(cx, |w, _| w.reader.path.is_some()),
        "Delu has the new note"
    );
}

#[gpui::test]
fn a_child_of_an_old_format_note_is_markdown(cx: &mut TestAppContext) {
    let old = old_note("Plan", delu_doc::model::Block::text("Words."));
    let (ws, cx) = open_files(cx, &[("Plan.xml".into(), old)]);
    let plan = id_of(&ws, cx, "Plan.xml");
    act(&ws, cx, |w, window, cx| w.new_child(&plan, window, cx));
    assert!(
        files(&ws, cx).contains("Plan.xml"),
        "the note keeps its place until its child says something"
    );
    cx.simulate_input("a");
    cx.run_until_parked();
    let child = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        assert_ne!(id, plan);
        w.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.meta.rel.clone())
    });
    assert!(
        child.as_deref().is_some_and(|r| r.ends_with(".md")),
        "{child:?}"
    );
}

#[gpui::test]
fn save_a_copy_and_an_old_version_opened_as_a_copy_are_markdown(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Parking".into(), "# Parking\n\nWords.\n".into())]);
    draw(cx, &ws, DESK);
    let id = id_of(&ws, cx, "Parking.md");
    act(&ws, cx, |w, window, cx| w.open(&id, window, cx));
    makes_markdown(&ws, cx, "Save a copy", |w, window, cx| {
        w.save_failed_copy(window, cx)
    });
    act(&ws, cx, |w, window, cx| w.open(&id, window, cx));
    act(&ws, cx, |w, window, cx| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("a version")
        );
        w.open_history(&id, window, cx);
        let first = w.store.versions(&w.store.key(&id))[0].name.clone();
        w.history.as_mut().expect("history").selected = Some(first);
    });
    makes_markdown(&ws, cx, "an old version as a copy", |w, window, cx| {
        w.version_as_copy(window, cx)
    });
}

/// A new note that takes the name of a deleted one is the note Delu reads, not the old one.
#[gpui::test]
fn a_new_note_that_takes_a_deleted_notes_name_is_read(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".into(), "# Parking\n\nWords.\n".into()),
            ("Ideas".into(), "# Ideas\n\nOld words.\n".into()),
        ],
    );
    draw(cx, &ws, DESK);
    let ideas = id_of(&ws, cx, "Ideas.md");
    let parking = id_of(&ws, cx, "Parking.md");
    act(&ws, cx, |w, window, cx| w.open(&parking, window, cx));
    act(&ws, cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&ideas)], window, cx)
    });
    super::ai::pump_clock(cx, 20);
    act(&ws, cx, |w, window, cx| w.new_doc(window, cx));
    draw(cx, &ws, DESK);
    cx.simulate_input("Ideas");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Brand new words.");
    super::ai::pump_clock(cx, 50);
    let (path, text) = ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone();
        let text = path
            .as_deref()
            .and_then(|p| w.reader.bridge.as_ref()?.note_text(p));
        (path, text)
    });
    assert_eq!(path.as_deref(), Some("Ideas.md"));
    assert!(
        text.as_deref().is_some_and(|t| t.contains("Brand new")),
        "{text:?}"
    );
}

/// Where the Delu controls would be, a note in the old format says why they are not and
/// converts on the person's press, keeping its title.
#[gpui::test]
fn an_old_format_note_says_why_and_converts_on_a_press(cx: &mut TestAppContext) {
    let old = old_note(
        "random rant",
        delu_doc::model::Block::text("Cities should ban cars."),
    );
    let (ws, cx) = open_files(cx, &[("random rant.xml".into(), old)]);
    let id = id_of(&ws, cx, "random rant.xml");
    act(&ws, cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, PHONE);
    assert!(
        cx.debug_bounds("old-note-line").is_some(),
        "the line is shown"
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    let toasts = cx.update(|_, app| crate::design::toast::titles(app));
    assert!(
        toasts
            .iter()
            .any(|t| t.contains("older note") && t.contains("Markdown")),
        "{toasts:?}"
    );
    assert!(
        files(&ws, cx).contains("random rant.xml"),
        "Check me converts nothing"
    );
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("status-words").is_some());
    assert!(
        cx.debug_bounds("status-format").is_none(),
        "an old-format note is not called Markdown"
    );
    draw(cx, &ws, PHONE);
    let button = cx.debug_bounds("old-note-convert").expect("the button");
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, PHONE);
    assert!(
        files(&ws, cx).contains("random rant.md"),
        "{:?}",
        files(&ws, cx)
    );
    assert!(cx.debug_bounds("old-note-line").is_none());
    assert!(ws.read_with(cx, |w, _| w.reader.path.is_some()));
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("status-format").is_some());
}

/// The folders' Undo names what a folder's New note made.
#[gpui::test]
fn undo_after_a_folders_new_note_says_new_note(cx: &mut TestAppContext) {
    let (ws, cx, _) = open_in_subfolder(cx);
    draw(cx, &ws, DESK);
    let essays = id_of(&ws, cx, "Essays");
    act(&ws, cx, |w, window, cx| w.new_child(&essays, window, cx));
    cx.simulate_input("a");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.file_history.next_undo()),
        Some("New note")
    );
}

/// Only a note in the old format takes notes under it, so "New child note" is offered there
/// and nowhere it would do nothing.
#[gpui::test]
fn new_child_note_is_offered_only_where_it_works(cx: &mut TestAppContext) {
    use crate::delu_palette::{Act, COMMANDS, Row};
    let old = old_note("Plan", delu_doc::model::Block::text("Words."));
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".into(), "# Parking\n\nWords.\n".into()),
            ("Plan.xml".into(), old),
        ],
    );
    draw(cx, &ws, DESK);
    for (rel, offered) in [
        ("Parking.md", false),
        ("Plan.xml", true),
        ("Parking.md", false),
    ] {
        let id = id_of(&ws, cx, rel);
        act(&ws, cx, |w, window, cx| {
            w.open(&id, window, cx);
            w.search_open = true;
            w.search.update(cx, |f, cx| f.set_text(">New child", cx));
        });
        let listed = ws.read_with(cx, |w, cx| {
            w.palette_rows(cx)
                .iter()
                .any(|r| matches!(r, Row::Command(c) if COMMANDS[*c].act == Act::Child))
        });
        assert_eq!(listed, offered, "{rel}");
    }
}

/// The Delu button on a note in the old format points at the line that is already there, for a
/// moment, and says nothing more.
#[gpui::test]
fn the_delu_button_on_an_old_note_lights_its_line(cx: &mut TestAppContext) {
    let old = old_note("Plan", delu_doc::model::Block::text("Words."));
    let (ws, cx) = open_files(cx, &[("Plan.xml".into(), old)]);
    let id = id_of(&ws, cx, "Plan.xml");
    act(&ws, cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, PHONE);
    assert!(cx.debug_bounds("old-note-flash").is_none(), "at rest");
    let delu = cx.debug_bounds("bb-notes").expect("the Delu button");
    cx.simulate_click(delu.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, PHONE);
    assert!(cx.debug_bounds("old-note-flash").is_some(), "lit");
    assert!(
        cx.update(|_, app| crate::design::toast::titles(app))
            .is_empty()
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    draw(cx, &ws, PHONE);
    assert!(cx.debug_bounds("old-note-flash").is_none(), "and out again");
    assert!(cx.debug_bounds("old-note-line").is_some());
}
