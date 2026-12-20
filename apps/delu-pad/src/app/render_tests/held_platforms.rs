//! A held key across windows and across the ways platforms deliver its repeats.

use super::held_outside::{
    ENDINGS, Place, card, down, file, fixture, focused, frame, go_to_from, into_note, note, stroke,
    up,
};
use super::*;
use crate::editor::core::{Pos, Selection};
use crate::model::{BlockId, BlockKind};
use gpui::EntityInputHandler as _;

const SIZE: (f32, f32) = (1440., 900.);
const REPEATS: usize = 3;

/// How a platform delivers the repeats of a held key.
#[derive(Clone, Copy, PartialEq)]
enum Repeats {
    /// Flagged as held: every platform now.
    Flagged,
    /// Each as a new press: what macOS did for the keys it routes through the input context
    /// (Backspace, Delete, the arrows, ⇧Tab, Esc) before vendor patch 0175.
    Unflagged,
}

/// One press of `name`, held for `repeats` repeats, then released.
fn hold(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    name: &'static str,
    repeats: usize,
    how: Repeats,
) {
    let keystroke = stroke(name);
    down(ws, cx, &keystroke, false);
    for _ in 0..repeats {
        down(ws, cx, &keystroke, how == Repeats::Flagged);
    }
    up(ws, cx, &keystroke);
}

/// Six paragraphs and a table of three by three: room for every key that repeats.
fn plain() -> String {
    let mut text = String::new();
    for n in 1..=6 {
        text += &format!("p{n} alpha beta gamma delta epsilon\n\n");
    }
    text + "| a1 | b1 | c1 |\n| --- | --- | --- |\n| a2 | b2 | c2 |\n| a3 | b3 | c3 |\n"
}

/// Every key that repeats in a note, with the block it starts in (by how it reads) and where.
const REPEATING: [(&str, &str, usize); 19] = [
    ("a", "p3", 6),
    ("space", "p3", 6),
    ("backspace", "p3", 12),
    ("delete", "p3", 3),
    ("left", "p3", 12),
    ("right", "p3", 3),
    ("up", "p6", 3),
    ("down", "p1", 3),
    ("shift-right", "p3", 3),
    ("alt-left", "p3", 30),
    ("alt-backspace", "p3", 30),
    ("ctrl-h", "p3", 12),
    ("ctrl-f", "p3", 3),
    ("enter", "p3", 6),
    ("shift-enter", "p3", 6),
    ("cmd-v", "p3", 6),
    ("tab", "a1", 0),
    ("shift-tab", "c3", 0),
    ("cmd-z", "p3", 6),
];

/// The chords above that are Mac spellings. Off macOS the keymap drops Ctrl+H and Ctrl+F (Cocoa's
/// control-key navigation), moves Option+Left and Option+Backspace to Ctrl, and keeps Alt+Left as
/// Back (`shortcuts::pc_binding`). The test keymap is the Mac-spelled base without that mapping, so
/// there Alt+Left would run Back and leave the window moved. The repeat guard these chords reach is
/// the same for any modifier: ⌘V, ⌘Z and Tab cover it on every platform.
const MAC_CHORDS: [&str; 4] = ["alt-left", "alt-backspace", "ctrl-h", "ctrl-f"];

/// The chords that exist on this platform.
fn repeating() -> impl Iterator<Item = &'static (&'static str, &'static str, usize)> {
    REPEATING
        .iter()
        .filter(|case| cfg!(target_os = "macos") || !MAC_CHORDS.contains(&case.0))
}

/// A window with a note open, and that note as it was.
struct Win {
    ws: Entity<Workspace>,
    cx: VisualTestContext,
    base: crate::editor::core::Core,
}

impl Win {
    fn new(ws: Entity<Workspace>, mut cx: VisualTestContext) -> Self {
        cx.run_until_parked();
        draw(&mut cx, &ws, SIZE);
        let base = ws.read_with(&cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("a note open")
                .read(cx)
                .core
                .clone()
        });
        Self { ws, cx, base }
    }

    /// A further window of the same app: on the note this one does not have open, or a new
    /// quick note.
    fn another(&self, quick: bool) -> (Entity<Workspace>, VisualTestContext) {
        let id = (!quick).then(|| {
            self.ws.read_with(&self.cx, |w, _| {
                let other = w
                    .entries
                    .iter()
                    .find(|e| Some(&e.id) != w.current.as_ref() && !e.id.starts_with("top:"));
                other.expect("a second note").id.clone()
            })
        });
        let mut app = self.cx.cx.clone();
        let (ws, cx) =
            app.add_window_view(|window, cx| Workspace::new_document_window(id, None, window, cx));
        (ws, cx.clone())
    }

    /// Activates the window and puts the caret at `offset` of the block that starts `start`.
    fn place(&mut self, start: &str, offset: usize) {
        self.cx.update(|window, _| window.activate_window());
        self.cx.run_until_parked();
        self.ws.update_in(&mut self.cx, |w, window, cx| {
            let ed = w.editor.clone().expect("a note open");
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
                            .is_some_and(|t| t.text.starts_with(start))
                    })
                    .expect("the block");
                e.core.clear_extras();
                e.core.block_sel = None;
                e.core.cell_sel = None;
                e.core.sel = Selection::caret(Pos::new(block, offset));
                cx.notify();
            });
        });
        frame(&self.ws, &mut self.cx);
    }

    /// The text of every block and where the selection is, free of block ids.
    fn state(&self) -> String {
        self.ws.read_with(&self.cx, |w, cx| {
            let e = w.editor.as_ref().expect("a note open").read(cx);
            let ids: Vec<BlockId> = e.core.units().iter().map(|u| u.id).collect();
            let at = |p: Pos| (ids.iter().position(|id| *id == p.block), p.offset);
            // not the title: each window's note has its own
            let texts: Vec<String> = ids
                .iter()
                .filter(|id| **id != delu_doc::editor::core::TITLE)
                .filter_map(|id| e.core.text_of(*id).map(|t| t.text.clone()))
                .collect();
            let cells = e.core.cell_sel.map(|c| (c.anchor, c.head));
            format!(
                "{texts:?} {:?} {:?} {cells:?}",
                at(e.core.sel.anchor),
                at(e.core.sel.head)
            )
        })
    }

    /// What one press of a case leaves, held for `repeats`.
    fn press(
        &mut self,
        (name, start, offset): (&'static str, &str, usize),
        repeats: usize,
    ) -> String {
        let base = self.base.clone();
        self.ws.update(&mut self.cx, |w, cx| {
            let ed = w.editor.clone().expect("a note open");
            ed.update(cx, |e, cx| e.receive_document(&base, cx));
        });
        self.place(start, offset);
        if name == "cmd-z" {
            for word in ["one ", "two ", "three ", "four ", "five "] {
                self.ws.update_in(&mut self.cx, |w, window, cx| {
                    let ed = w.editor.clone().expect("a note open");
                    ed.update(cx, |e, cx| {
                        e.core.checkpoint(delu_doc::editor::core::EditKind::Other);
                        e.core.insert_text(word);
                        e.changed(window, cx);
                    });
                });
            }
            self.cx.run_until_parked();
        }
        self.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string("PASTED ".into()));
        hold(&self.ws, &mut self.cx, name, repeats, Repeats::Flagged);
        self.state()
    }

    /// Every case against what one window did; the cases that differ.
    fn differing(&mut self, expected: &[String]) -> Vec<&'static str> {
        repeating()
            .zip(expected)
            .filter(|(case, want)| self.press(**case, REPEATS) != **want)
            .map(|(case, _)| case.0)
            .collect()
    }

    fn close(mut self) {
        self.cx.update(|window, _| window.remove_window());
        self.cx.run_until_parked();
    }
}

/// GPUI's keystroke interceptors are app-wide, so each window's must leave the others' keys
/// alone: with a second window open the older window's note stopped repeating.
#[gpui::test]
fn every_repeating_key_repeats_the_same_with_more_windows(cx: &mut TestAppContext) {
    let files = ["Parking", "Other"].map(|n| (n.to_owned(), plain()));
    let (ws, cx) = open_files(cx, &files);
    let mut first = Win::new(ws, cx.clone());

    let mut once = vec![];
    let expected: Vec<String> = repeating()
        .map(|case| {
            once.push(first.press(*case, 0));
            first.press(*case, REPEATS)
        })
        .collect();
    let still: Vec<&str> = repeating()
        .zip(once.iter().zip(&expected))
        .filter(|(_, (once, held))| once == held)
        .map(|(case, _)| case.0)
        .collect();
    assert!(still.is_empty(), "setup: these did not repeat: {still:?}");

    let (ws, cx) = first.another(false);
    let mut second = Win::new(ws, cx);
    assert_eq!(second.differing(&expected), [""; 0], "the second window");
    assert_eq!(
        first.differing(&expected),
        [""; 0],
        "the first, beside a second"
    );
    second.close();
    assert_eq!(
        first.differing(&expected),
        [""; 0],
        "after the second closed"
    );

    // the quick note: a window of the same app on a new note
    let (ws, mut cx) = first.another(true);
    cx.run_until_parked();
    let base = first.base.clone();
    ws.update(&mut cx, |w, cx| {
        let ed = w.editor.clone().expect("the quick note");
        ed.update(cx, |e, cx| e.receive_document(&base, cx));
    });
    let mut quick = Win::new(ws, cx);
    assert_eq!(quick.differing(&expected), [""; 0], "the quick note");
    assert_eq!(first.differing(&expected), [""; 0], "beside the quick note");
    quick.close();
    assert_eq!(
        first.differing(&expected),
        [""; 0],
        "after the quick note closed"
    );
}

/// Getting started is taken by the second interceptor: the card open in one window leaves
/// the other window's arrows and Esc alone.
#[gpui::test]
fn getting_started_in_another_window_takes_no_key(cx: &mut TestAppContext) {
    let files = ["Parking", "Other"].map(|n| (n.to_owned(), plain()));
    let (ws, cx) = open_files(cx, &files);
    let mut first = Win::new(ws, cx.clone());
    let (ws, cx) = first.another(false);
    let mut second = Win::new(ws, cx);
    first
        .ws
        .update(&mut first.cx, |w, cx| w.gs_open_at(1, false, cx));
    draw(&mut first.cx, &first.ws, SIZE);
    let card = |win: &mut Win| {
        win.ws.update(&mut win.cx, |w, cx| {
            (w.gs_shown(cx, cx.entity_id()), w.getting_started.step)
        })
    };
    let open = card(&mut first);
    assert!(open.0, "setup: the first window shows its card");

    // the keys on the second window's page, not in a text
    for key in ["right", "enter", "escape"] {
        second.cx.update(|window, _| window.activate_window());
        second.cx.update(|window, cx| {
            let focus = second.ws.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        frame(&second.ws, &mut second.cx);
        hold(&second.ws, &mut second.cx, key, 0, Repeats::Flagged);
        assert_eq!(card(&mut first), open, "{key} left the card alone");
    }
}

/// A note with a named code block, a picture and a captioned table.
fn captioned() -> &'static str {
    "intro paragraph\n\n```\nfn kept() {}\n```\n\n![words](missing.png)\n\n| left | right |\n| --- | --- |\n| north | south |\n"
}

/// The captioned blocks of the open note, by kind.
fn captions(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(BlockId, &'static str)> {
    fn walk(blocks: &[crate::model::Block], out: &mut Vec<(BlockId, &'static str)>) {
        for b in blocks {
            match &b.kind {
                BlockKind::Code { .. } => out.push((b.id, "code")),
                BlockKind::Image { .. } => out.push((b.id, "image")),
                BlockKind::Table(_) => out.push((b.id, "table")),
                _ => {}
            }
            walk(&b.children, out);
        }
    }
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut out = vec![];
        walk(&e.core.doc.blocks, &mut out);
        out
    })
}

/// The caption field of `block` takes the keys, with a name typed into it.
fn into_caption(ws: &Entity<Workspace>, cx: &mut VisualTestContext, block: BlockId) {
    draw(cx, ws, SIZE);
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| e.test_focus_caption(block, window, cx));
    });
    frame(ws, cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("name");
    frame(ws, cx);
}

/// What the focused caption field reads; None when no caption field has the keys.
fn caption_in_focus(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: BlockId,
) -> Option<String> {
    ws.update_in(cx, |w, window, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.test_focused_caption(block, window, cx)
    })
}

#[gpui::test]
fn held_backspace_empties_a_caption_and_stops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, captioned());
    draw(cx, &ws, SIZE);
    let blocks = captions(&ws, cx);
    assert_eq!(
        blocks.iter().map(|b| b.1).collect::<Vec<_>>(),
        ["code", "image", "table"],
        "setup"
    );
    for (block, kind) in &blocks {
        into_caption(&ws, cx, *block);
        assert_eq!(caption_in_focus(&ws, cx, *block).as_deref(), Some("name"));
        hold(&ws, cx, "backspace", 20, Repeats::Flagged);
        assert_eq!(
            caption_in_focus(&ws, cx, *block).as_deref(),
            Some(""),
            "{kind}: emptied, and the press stops in the field"
        );
        assert_eq!(captions(&ws, cx), blocks, "{kind}: the block stays");
        // a new press goes on to the block, without deleting it
        hold(&ws, cx, "backspace", 0, Repeats::Flagged);
        assert_eq!(
            caption_in_focus(&ws, cx, *block),
            None,
            "{kind}: a new press"
        );
        assert_eq!(captions(&ws, cx), blocks, "{kind}: selected, not deleted");
    }
    assert!(
        String::from_utf8_lossy(&file(&ws, cx)).contains("fn kept() {}"),
        "the code is still in the file"
    );
}

/// What patch 0175 prevents: delivered as new presses, the same hold deletes the block.
#[gpui::test]
fn unflagged_repeats_would_delete_the_block(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, captioned());
    draw(cx, &ws, SIZE);
    let code = captions(&ws, cx)[0].0;
    into_caption(&ws, cx, code);
    hold(&ws, cx, "backspace", 20, Repeats::Unflagged);
    assert!(!captions(&ws, cx).iter().any(|(id, _)| *id == code));
}

/// ⇧Tab from every place outside the note, delivered as macOS delivers it: the walk stops at
/// the note and the saved file keeps every byte.
#[gpui::test]
fn held_shift_tab_leaves_the_file_as_it_was(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    let card = card(&ws, cx);
    let fixture = fixture(&ws, cx);
    let places = [
        Place::TopBarButton,
        Place::SidebarButton,
        Place::SidebarRow,
        Place::DialogButton,
        Place::SettingsControl,
        Place::ReplyField,
        Place::FindField,
    ];
    for (i, place) in places.into_iter().enumerate() {
        go_to_from(place, &ws, cx, &card, &fixture.note, ENDINGS[1].1);
        hold(&ws, cx, "shift-tab", 40, Repeats::Flagged);
        assert!(file(&ws, cx) == fixture.bytes, "place {i}: the file");
    }
    // delivered as new presses it outdents: the flag is what keeps the file
    go_to_from(
        Place::SidebarButton,
        &ws,
        cx,
        &card,
        &fixture.note,
        ENDINGS[1].1,
    );
    hold(&ws, cx, "shift-tab", 40, Repeats::Unflagged);
    assert!(
        file(&ws, cx) != fixture.bytes,
        "setup: the walk reaches the text"
    );
}

/// The author's own comment cards answer to Backspace (it deletes): held, one card.
#[gpui::test]
fn held_backspace_on_a_comment_card_acts_once(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &note());
    draw(cx, &ws, SIZE);
    for (text, words) in [(ENDINGS[0].1, "one"), (ENDINGS[1].1, "two")] {
        into_note(&ws, cx, text);
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, cx| {
                let block = e.core.sel.head.block;
                e.core.sel = Selection {
                    anchor: Pos::new(block, 0),
                    head: Pos::new(block, 5),
                };
                cx.notify();
            });
        });
        draw(cx, &ws, SIZE);
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| w.reader_margin_note(window, cx));
        });
        draw(cx, &ws, SIZE);
        let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
        field.update(cx, |f, cx| f.set_text(words, cx));
        ws.update(cx, |w, cx| w.reader_note_submit(cx));
        draw(cx, &ws, SIZE);
    }
    let own = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            // standing comments: a deleted one is only its Undo line
            w.reader
                .comments()
                .filter(|c| c.is_own())
                .map(|c| c.id.clone())
                .collect::<Vec<_>>()
        })
    };
    let before = own(&ws, cx);
    assert_eq!(before.len(), 2, "setup: two comments");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.reader_select(Some(before[0].clone()), window, cx)
        });
        let focus = ws.read(cx).reader.focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    hold(&ws, cx, "backspace", 10, Repeats::Flagged);
    draw(cx, &ws, SIZE);
    assert_eq!(own(&ws, cx), before[1..], "one comment deleted, once");
}

/// A release reaches the press record though nothing drawn has the keys (a control that is
/// gone): the record left behind swallowed the soft keyboard's next Return, which arrives as
/// text with no key.
#[gpui::test]
fn a_release_with_nothing_focused_still_ends_the_press(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &plain());
    draw(cx, &ws, SIZE);
    cx.update(|window, cx| {
        let focus = ws.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    let enter = stroke("enter");
    down(&ws, cx, &enter, false);
    // the window's fallback (registered first, so run first) lands on a handle nothing draws
    let gone = cx.update(|_, cx| cx.focus_handle());
    let fallback = gone.clone();
    let _strand = ws.update_in(cx, |_, window, cx| {
        cx.on_focus_lost(window, move |_, window, cx| window.focus(&fallback, cx))
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let drawn_by_nobody = cx.focus_handle();
        window.focus(&drawn_by_nobody, cx);
    });
    frame(&ws, cx);
    assert_eq!(focused(cx), Some(gone), "setup: nothing drawn has the keys");
    up(&ws, cx, &enter);
    drop(_strand);

    let mut win = Win::new(ws, cx.clone());
    win.place("p3", 6);
    let before = win.state();
    win.ws.update_in(&mut win.cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| e.replace_text_in_range(None, "\n", window, cx));
    });
    win.cx.run_until_parked();
    assert_ne!(win.state(), before, "the soft Return splits the paragraph");
}
