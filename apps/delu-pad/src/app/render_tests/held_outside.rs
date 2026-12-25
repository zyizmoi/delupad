//! A press that began outside the note never changes its text, nor the text of a note that
//! opened under it (CONSTITUTION Article 7). Every case compares the note's file byte for byte.

use super::*;
use crate::editor::core::{Pos, Selection};
use gpui::EntityInputHandler as _;

const SIZE: (f32, f32) = (1440., 900.);

/// The parking essay (the margin has cards to reply to) with one of each place a key could
/// write: a paragraph, a list item, a code block and a table cell.
pub(super) fn note() -> String {
    format!(
        "{}\nfirst plain paragraph here\n\n- one\n    - second item\n- three\n\n```\n    first code line\nsecond code line\n```\n\n| left | right |\n| --- | --- |\n| north cell | south |\n| east | west |\n",
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        )
    )
}

/// Where the keys land in the note, by the text of the block the caret is in.
pub(super) const ENDINGS: [(&str, &str); 4] = [
    ("paragraph", "first plain paragraph here"),
    ("list item", "second item"),
    ("code block", "    first code line\nsecond code line"),
    ("table cell", "north cell"),
];

/// The keys that write in a note.
const KEYS: [&str; 12] = [
    "tab",
    "shift-tab",
    "enter",
    "shift-enter",
    "space",
    "backspace",
    "delete",
    "cmd-v",
    "cmd-x",
    "cmd-z",
    "a",
    "alt-down",
];

/// One frame, enough for the focus and the dispatch tree to be current. [`draw`] settles every
/// animation, which these hundreds of presses would pay for thousands of times.
pub(super) fn frame(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// One key event as a platform delivers it: the text goes to the note only when nothing took
/// the key.
pub(super) fn down(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    keystroke: &gpui::Keystroke,
    is_held: bool,
) {
    let event = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held,
        prefer_character_input: false,
    });
    let taken = cx.update(|window, cx| !window.dispatch_event(event, cx).propagate);
    cx.run_until_parked();
    let plain = !(keystroke.modifiers.platform || keystroke.modifiers.control);
    if !taken
        && plain
        && let Some(text) = keystroke.key_char.clone()
    {
        ws.update_in(cx, |w, window, cx| {
            if let Some(ed) = w.editor.clone()
                && ed.read(cx).focus.is_focused(window)
            {
                ed.update(cx, |e, cx| e.replace_text_in_range(None, &text, window, cx));
            }
        });
        cx.run_until_parked();
    }
    frame(ws, cx);
}

pub(super) fn up(ws: &Entity<Workspace>, cx: &mut VisualTestContext, keystroke: &gpui::Keystroke) {
    let event = gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
        keystroke: keystroke.clone(),
    });
    cx.update(|window, cx| {
        window.dispatch_event(event, cx);
    });
    cx.run_until_parked();
    frame(ws, cx);
}

pub(super) fn stroke(source: &'static str) -> gpui::Keystroke {
    gpui::Keystroke::parse(source)
        .expect("a keystroke")
        .with_simulated_ime()
}

/// The note's caret on the second and third letters of the block reading `text`, and the keys
/// with it.
pub(super) fn into_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            let block = e
                .core
                .units()
                .iter()
                .map(|u| u.id)
                .find(|id| {
                    e.core
                        .text_of(*id)
                        .is_some_and(|t| t.text.trim_end() == text)
                })
                .unwrap_or_else(|| {
                    let all: Vec<String> = e
                        .core
                        .units()
                        .iter()
                        .filter_map(|u| e.core.text_of(u.id).map(|t| t.text.clone()))
                        .collect();
                    panic!("a block reads {text:?}: {all:?}")
                });
            e.core.clear_extras();
            e.core.block_sel = None;
            e.core.cell_sel = None;
            e.core.sel = Selection {
                anchor: Pos::new(block, 1),
                head: Pos::new(block, 3),
            };
            cx.notify();
        });
    });
    cx.run_until_parked();
    frame(ws, cx);
}

/// The note's selection, both ends.
pub(super) fn focused(cx: &mut VisualTestContext) -> Option<gpui::FocusHandle> {
    cx.update(|window, cx| window.focused(cx))
}

fn caret(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (Pos, Pos) {
    ws.read_with(cx, |w, cx| {
        let sel = w.editor.as_ref().expect("the note").read(cx).core.sel;
        (sel.anchor, sel.head)
    })
}

/// The note's file after a save.
pub(super) fn file(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u8> {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    frame(ws, cx);
    cx.dispatch_action(crate::editor::keymap::Save);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    note_snapshot(ws, cx).2
}

/// The note with a few edits to undo, and a text on the clipboard.
pub(super) struct Fixture {
    pub(super) note: String,
    core: crate::editor::core::Core,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn fixture(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Fixture {
    for (_, text) in ENDINGS {
        into_note(ws, cx, text);
    }
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            let title = delu_doc::editor::core::TITLE;
            e.core.sel = Selection::caret(Pos::new(title, 0));
            for word in ["An ", "old ", "draft: "] {
                e.core.checkpoint(delu_doc::editor::core::EditKind::Other);
                e.core.insert_text(word);
                e.changed(window, cx);
            }
        });
    });
    cx.run_until_parked();
    let bytes = file(ws, cx);
    let core = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).core.clone()
    });
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("PASTED".into()));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    Fixture { note, core, bytes }
}

/// Whether the file is still the fixture's; puts the note back when not.
fn unchanged(
    case: &str,
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    fixture: &Fixture,
) -> bool {
    let same = file(ws, cx) == fixture.bytes;
    if !same {
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.receive_document(&fixture.core, cx);
                // the swap is an edit to save
                e.core.dirty = true;
                e.changed(window, cx);
            });
        });
        cx.run_until_parked();
        assert!(
            file(ws, cx) == fixture.bytes,
            "the note is put back after {case}"
        );
    }
    same
}

/// A place outside the note where a press can begin.
#[derive(Clone, Copy)]
pub(super) enum Place {
    TopBarButton,
    SidebarButton,
    SidebarRow,
    DialogButton,
    SettingsControl,
    ReplyField,
    FindField,
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::TopBarButton => f.write_str("top bar button"),
            Place::SidebarButton => f.write_str("sidebar button"),
            Place::SidebarRow => f.write_str("sidebar row"),
            Place::DialogButton => f.write_str("dialog button"),
            Place::SettingsControl => f.write_str("settings control"),
            Place::ReplyField => f.write_str("reply field"),
            Place::FindField => f.write_str("find field"),
        }
    }
}

/// Closes whatever a press left open and shows the fixture's note again.
pub(super) fn back_to_the_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext, note: &str) {
    ws.update_in(cx, |w, window, cx| {
        w.sidebar_open = true;
        if w.current.as_deref() != Some(note) {
            w.open(note, window, cx);
        }
        w.confirm = None;
        w.export_md = None;
        w.import_apps = None;
        w.search_open = false;
        w.shortcuts = false;
        w.show_view(View::Doc, cx);
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| e.close_find(window, cx));
        }
        w.reader.replying = None;
        cx.notify();
    });
    frame(ws, cx);
}

pub(super) fn card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.cards.is_empty() && !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    draw(cx, ws, SIZE);
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| !c.is_own())
            .map(|c| c.id.clone())
            .expect("a Delu card to reply to")
    })
}

fn go_to(place: Place, ws: &Entity<Workspace>, cx: &mut VisualTestContext, card: &str, note: &str) {
    back_to_the_note(ws, cx, note);
    into_note(ws, cx, ENDINGS[0].1);
    match place {
        Place::TopBarButton => {
            // ⇧F6 from the note: the part before the page is the top bar, its first control
            cx.simulate_keystrokes("shift-f6");
            frame(ws, cx);
            cx.update(|window, cx| {
                let header = ws.read(cx).parts.header.clone();
                assert!(
                    header.contains_focused(window, cx) && crate::design::focus::on_button(window),
                    "setup: on a top bar button"
                );
            });
        }
        Place::SidebarButton => {
            // the second Tab stop: a button of the sidebar
            let stop = cx.update(|window, _| crate::design::focus::stops(None, window))[1].clone();
            cx.update(|window, cx| window.focus(&stop, cx));
            frame(ws, cx);
            cx.update(|window, cx| {
                let sidebar = ws.read(cx).parts.sidebar.clone();
                assert!(
                    sidebar.contains_focused(window, cx) && crate::design::focus::on_button(window),
                    "setup: on a sidebar button"
                );
            });
        }
        Place::SidebarRow => {
            cx.update(|window, cx| {
                let root = ws.read(cx).focus.clone();
                window.focus(&root, cx);
            });
        }
        Place::DialogButton => {
            ws.update(cx, |w, cx| {
                let note = w.current.clone().expect("a note");
                w.confirm = Some(crate::app::Confirm::Delete {
                    rows: vec![w.store.key(&note)],
                    batch: false,
                });
                cx.notify();
            });
            frame(ws, cx);
            frame(ws, cx);
            // the dialog's first Tab stop: its Cancel
            cx.simulate_keystrokes("tab");
            frame(ws, cx);
            assert!(
                cx.update(|window, _| crate::design::focus::on_button(window)),
                "setup: on a dialog button"
            );
        }
        Place::SettingsControl => {
            ws.update(cx, |w, cx| {
                w.open_settings(crate::settings::Page::General, cx)
            });
            frame(ws, cx);
            frame(ws, cx);
            let stops = cx.update(|window, _| crate::design::focus::stops(None, window));
            let stop = stops.last().expect("a control").clone();
            cx.update(|window, cx| window.focus(&stop, cx));
        }
        Place::ReplyField => {
            cx.update(|window, cx| {
                ws.update(cx, |w, cx| w.reader_begin_reply(card, window, cx));
            });
        }
        Place::FindField => {
            cx.simulate_keystrokes("cmd-f");
        }
    }
    frame(ws, cx);
}

const PLACES: [Place; 7] = [
    Place::TopBarButton,
    Place::SidebarButton,
    Place::SidebarRow,
    Place::DialogButton,
    Place::SettingsControl,
    Place::ReplyField,
    Place::FindField,
];

/// Every writing key, pressed outside the note and still held when the note has the keys,
/// wherever the press itself took them: here they are put there between the press and its
/// repeats.
#[gpui::test]
fn held_from_outside_never_writes_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    let card = card(&ws, cx);
    let fixture = fixture(&ws, cx);
    let mut wrong = vec![];
    for place in PLACES {
        for name in KEYS {
            for (ending, text) in ENDINGS {
                let keystroke = stroke(name);
                go_to(place, &ws, cx, &card, &fixture.note);
                down(&ws, cx, &keystroke, false);
                back_to_the_note(&ws, cx, &fixture.note);
                into_note(&ws, cx, text);
                let at = caret(&ws, cx);
                for _ in 0..3 {
                    down(&ws, cx, &keystroke, true);
                }
                up(&ws, cx, &keystroke);
                // nor does it move to another cell or along the note
                let moved = caret(&ws, cx) != at;
                back_to_the_note(&ws, cx, &fixture.note);
                let case = format!("{place} | {name} | {ending}");
                if !unchanged(&case, &ws, cx, &fixture) {
                    wrong.push(case);
                } else if moved {
                    wrong.push(format!("{case} (the caret moved)"));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrote:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The same keys pressed and held in the fields over the note, which keep the keys: nothing
/// reaches the note behind them.
#[gpui::test]
fn held_in_a_field_never_writes_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    let card = card(&ws, cx);
    let fixture = fixture(&ws, cx);
    let mut wrong = vec![];
    for place in PLACES {
        for name in KEYS {
            for (ending, text) in ENDINGS {
                let keystroke = stroke(name);
                go_to_from(place, &ws, cx, &card, &fixture.note, text);
                down(&ws, cx, &keystroke, false);
                // as far as a long hold goes, past a field's own undo steps
                for _ in 0..6 {
                    down(&ws, cx, &keystroke, true);
                }
                up(&ws, cx, &keystroke);
                back_to_the_note(&ws, cx, &fixture.note);
                let case = format!("{place} | {name} | {ending}");
                if !unchanged(&case, &ws, cx, &fixture) {
                    wrong.push(case);
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrote:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// [`go_to`], with the note's caret left in the ending's block.
pub(super) fn go_to_from(
    place: Place,
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    card: &str,
    note: &str,
    text: &str,
) {
    go_to(place, ws, cx, card, note);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, _| {
            let block = e
                .core
                .units()
                .iter()
                .map(|u| u.id)
                .find(|id| {
                    e.core
                        .text_of(*id)
                        .is_some_and(|t| t.text.trim_end() == text)
                })
                .expect("the block");
            e.core.sel = Selection {
                anchor: Pos::new(block, 1),
                head: Pos::new(block, 3),
            };
        });
    });
    frame(ws, cx);
}

/// The High finding: Tab pressed on a control and held walks on, and stops where the keys first
/// reach a text. It writes nothing, indents nothing, moves no cell and inserts no row; a new
/// press of Tab in the note works as always.
#[gpui::test]
fn held_tab_walks_as_far_as_the_note_and_stops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    let card = card(&ws, cx);
    let fixture = fixture(&ws, cx);
    let note_focus = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).focus.clone()
    });
    let mut arrived = 0;
    for place in PLACES {
        for name in ["tab", "shift-tab"] {
            // and the last cell, where a Tab would add a row
            for (ending, text) in ENDINGS.into_iter().chain([("last table cell", "west")]) {
                let keystroke = stroke(name);
                go_to_from(place, &ws, cx, &card, &fixture.note, text);
                let at = caret(&ws, cx);
                down(&ws, cx, &keystroke, false);
                for _ in 0..40 {
                    down(&ws, cx, &keystroke, true);
                }
                let focus = focused(cx);
                let in_text = cx.update(|window, _| crate::design::focus::in_field(window));
                up(&ws, cx, &keystroke);
                let case = format!("{place} | {name} | {ending}");
                let moved = caret(&ws, cx) != at;
                // a walk from a button can only end on a text, never past it
                if matches!(
                    place,
                    Place::TopBarButton | Place::SidebarButton | Place::SidebarRow
                ) {
                    let on_note = focus.as_ref() == Some(&note_focus);
                    assert!(on_note || in_text, "{case}: the walk stops at a text");
                    arrived += usize::from(on_note);
                }
                back_to_the_note(&ws, cx, &fixture.note);
                assert!(unchanged(&case, &ws, cx, &fixture), "{case}: the file");
                assert!(!moved, "{case}: the caret moved");
            }
        }
    }
    assert!(arrived > 0, "some walk reached the note");

    // a new press in the note is the note's
    back_to_the_note(&ws, cx, &fixture.note);
    into_note(&ws, cx, ENDINGS[1].1);
    let tab = stroke("shift-tab");
    down(&ws, cx, &tab, false);
    up(&ws, cx, &tab);
    assert!(file(&ws, cx) != fixture.bytes, "a new ⇧Tab outdents");
}

/// The walk stops at any text field too, not only at the note.
#[gpui::test]
fn held_tab_walks_as_far_as_a_text_field_and_stops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Shortcuts, cx)
    });
    draw(cx, &ws, SIZE);
    let stops = cx.update(|window, _| crate::design::focus::stops(None, window));
    // the second stop: a control of the settings list, ahead of the page's search field
    let start = stops.get(1).expect("a control").clone();
    cx.update(|window, cx| window.focus(&start, cx));
    frame(&ws, cx);
    let in_field =
        |cx: &mut VisualTestContext| cx.update(|window, _| crate::design::focus::in_field(window));
    assert!(!in_field(cx), "setup: not in a field");
    let tab = stroke("tab");
    down(&ws, cx, &tab, false);
    for _ in 0..stops.len() {
        down(&ws, cx, &tab, true);
    }
    assert!(in_field(cx), "the walk stops in the field");
    let field = focused(cx);
    down(&ws, cx, &tab, true);
    up(&ws, cx, &tab);
    assert_eq!(focused(cx), field, "and stays there");
}

/// Another note opening under a held key: the press stops at the change and does nothing to
/// the note that opened.
#[gpui::test]
fn held_keys_stop_at_the_note_that_opens_under_them(cx: &mut TestAppContext) {
    // the same places under another identity (no frontmatter, so no shared id)
    let second = note().rsplit("---\n").next().expect("the body").to_owned();
    let files = [("Parking".to_owned(), note()), ("Other".to_owned(), second)];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, SIZE);
    let id = |title: &str, cx: &mut VisualTestContext| {
        ws.update(cx, |w, _| {
            let entry = w.store.list().into_iter().find(|e| e.title == title);
            entry.expect("the note").id
        })
    };
    let (first, other) = (id("Parking", cx), id("Other", cx));
    assert_ne!(first, other);
    back_to_the_note(&ws, cx, &first);
    let mine = fixture(&ws, cx);
    // the note that opens: something in it to undo, and the clipboard filled
    back_to_the_note(&ws, cx, &other);
    let opened = fixture(&ws, cx);
    let mut wrong = vec![];
    for name in KEYS {
        for (ending, text) in ENDINGS {
            let keystroke = stroke(name);
            back_to_the_note(&ws, cx, &first);
            // the press's first stroke is this note's own: put it back as it was
            unchanged(name, &ws, cx, &mine);
            into_note(&ws, cx, text);
            down(&ws, cx, &keystroke, false);
            back_to_the_note(&ws, cx, &other);
            // with the history that ⌘Z would walk
            ws.update(cx, |w, cx| {
                let ed = w.editor.clone().expect("the note is open");
                ed.update(cx, |e, cx| e.receive_document(&opened.core, cx));
            });
            into_note(&ws, cx, text);
            let at = caret(&ws, cx);
            for _ in 0..3 {
                down(&ws, cx, &keystroke, true);
            }
            up(&ws, cx, &keystroke);
            let moved = caret(&ws, cx) != at;
            let case = format!("{name} | {ending}");
            if !unchanged(&case, &ws, cx, &opened) || moved {
                wrong.push(case);
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrote:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Back through the history writes nothing, so held it goes on from note to note.
#[gpui::test]
fn held_back_goes_on_through_the_notes(cx: &mut TestAppContext) {
    let files = ["a", "b", "c"].map(|n| (n.to_owned(), format!("# {n}\n\ntext\n")));
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, SIZE);
    let first = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    for title in ["b", "c"] {
        ws.update_in(cx, |w, window, cx| {
            let entry = w.store.list().into_iter().find(|e| e.title == title);
            w.open(&entry.expect("the note").id, window, cx);
        });
        draw(cx, &ws, SIZE);
    }
    into_note(&ws, cx, "text");
    let back = stroke("cmd-[");
    down(&ws, cx, &back, false);
    down(&ws, cx, &back, true);
    up(&ws, cx, &back);
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(first),
        "two notes back on one press"
    );
}

/// A control that stops its key's release must not leave the press behind: the record is
/// released on the way down, before any control sees it.
#[gpui::test]
fn a_release_a_control_stops_still_ends_the_press(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    card(&ws, cx);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    let count = cx.update(|window, _| crate::design::focus::stops(None, window).len());
    let mut left = vec![];
    for i in 0..count {
        back_to_the_note(&ws, cx, &note);
        let stops = cx.update(|window, _| crate::design::focus::stops(None, window));
        let Some(stop) = stops.get(i).cloned() else {
            continue;
        };
        for name in ["enter", "space"] {
            cx.update(|window, cx| window.focus(&stop, cx));
            frame(&ws, cx);
            let keystroke = stroke(name);
            down(&ws, cx, &keystroke, false);
            up(&ws, cx, &keystroke);
            if cx.update(|window, cx| crate::app::press_recorded(cx, window)) {
                left.push(format!("stop {i} {name}"));
            }
        }
    }
    assert!(left.is_empty(), "records left behind: {left:?}");
}
