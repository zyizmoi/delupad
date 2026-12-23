//! A phone keyboard's calls, in order, on the real editor and the real key field
//! ([`gpui::ImeSession`]). The sequences were recorded from Gboard on a Pixel 7.

use super::{
    block_with_text, caret_point, draw, open_files, open_with_text, select_text, text_block,
};
use crate::app::Workspace;
use crate::delu_reader::marks::Mark;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::editor::view::Editor;
use crate::input::TextField;
use crate::model::BlockKind;
use gpui::{
    Bounds, ElementInputHandler, Entity, EntityInputHandler, ImeOp, ImeOutcome, ImeSession,
    Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use std::ops::Range;

/// A keyboard connected to one field, as the phone connects it: calls only, no frames between.
struct Keyboard<V> {
    handler: ElementInputHandler<V>,
    session: ImeSession,
}

impl<V: EntityInputHandler> Keyboard<V> {
    fn connect(view: &Entity<V>) -> Self {
        Self {
            handler: ElementInputHandler::new(Bounds::default(), view.clone()),
            session: ImeSession::default(),
        }
    }

    fn send(&mut self, cx: &mut VisualTestContext, op: ImeOp) -> ImeOutcome {
        cx.update(|window, cx| self.session.apply(&mut self.handler, op, window, cx))
    }

    /// Gboard with nothing composed: one commit per letter.
    fn letters(&mut self, cx: &mut VisualTestContext, word: &str) {
        for letter in word.chars() {
            self.send(cx, commit(&letter.to_string()));
        }
    }
}

fn commit(text: &str) -> ImeOp {
    ImeOp::CommitText {
        text: text.to_owned(),
        new_cursor: 1,
    }
}

fn compose(text: &str) -> ImeOp {
    ImeOp::SetComposingText {
        text: text.to_owned(),
        new_cursor: 1,
    }
}

fn region(start: usize, end: usize) -> ImeOp {
    ImeOp::SetComposingRegion { start, end }
}

/// A note with one empty paragraph, the caret in it, the editor holding the keys.
fn empty_paragraph(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, "seed\n");
    draw(cx, &ws, (390., 844.));
    let block = block_with_text(&ws, cx, "seed");
    select_text(&ws, cx, block, 0, 4);
    let ed = editor(&ws, cx);
    ed.update_in(cx, |e, window, cx| {
        window.focus(&e.focus, cx);
        e.replace_text_in_range(None, "", window, cx);
    });
    draw(cx, &ws, (390., 844.));
    (ws, cx)
}

fn editor(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<Editor> {
    ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"))
}

/// The body's paragraphs, the title left out.
fn body(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| u.text && u.id != TITLE)
            .filter_map(|u| e.core.text_of(u.id).map(|t| t.text.clone()))
            .collect()
    })
}

fn caret(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .core
            .sel
            .head
            .offset
    })
}

/// Typed "Recieve", then Gboard's correction: it marks the word and commits the right one.
fn corrected(keys: &mut Keyboard<Editor>, cx: &mut VisualTestContext) {
    keys.letters(cx, "Recieve");
    keys.send(cx, region(0, 7));
    keys.send(cx, commit("Receive"));
}

#[gpui::test]
fn return_after_a_correction_leaves_the_word_whole(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    corrected(&mut keys, cx);
    assert_eq!(
        caret(&ws, cx),
        7,
        "the app's caret is where the keyboard's is"
    );
    keys.send(cx, commit("\n"));
    assert_eq!(body(&ws, cx), ["Receive", ""]);
}

#[gpui::test]
fn a_correction_on_space_or_full_stop_then_more_typing_is_in_order(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    corrected(&mut keys, cx);
    keys.send(cx, commit(" "));
    keys.letters(cx, "it");
    keys.send(cx, commit("."));
    keys.send(cx, commit(" "));
    keys.letters(cx, "It");
    assert_eq!(body(&ws, cx), ["Receive it. It"]);
}

#[gpui::test]
fn a_tapped_suggestion_then_return(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.letters(cx, "Recie");
    keys.send(
        cx,
        ImeOp::ReplaceText {
            start: 0,
            end: 5,
            text: "Receive ".to_owned(),
            new_cursor: 1,
        },
    );
    keys.send(cx, commit("\n"));
    // The editor drops the spaces a Return leaves at a line's end.
    assert_eq!(body(&ws, cx), ["Receive", ""]);
}

#[gpui::test]
fn a_swiped_word_then_return(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.send(cx, commit("Zebra"));
    keys.send(cx, commit("\n"));
    assert_eq!(body(&ws, cx), ["Zebra", ""]);
}

/// `input text zebra`: Gboard capitalises the word afterwards, and Return is a key press.
#[gpui::test]
fn a_return_key_after_a_capital_leaves_the_word_whole(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.letters(cx, "zebra");
    keys.send(cx, region(0, 5));
    keys.send(cx, commit("Zebra"));
    cx.simulate_keystrokes("enter");
    assert_eq!(body(&ws, cx), ["Zebra", ""]);
}

/// Return while a word is still composing replaces that word, as on any Android field.
#[gpui::test]
fn a_return_over_a_marked_word_replaces_it(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.letters(cx, "One two");
    keys.send(cx, region(4, 7));
    keys.send(cx, commit("\n"));
    assert_eq!(body(&ws, cx), ["One", ""]);
}

/// "/todo", then `capital` (the keyboard rewriting the word it typed), then Return.
fn capital_after_a_slash(cx: &mut TestAppContext, capital: &[ImeOp]) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "/todo");
    for op in capital {
        keys.send(cx, op.clone());
    }
    assert_eq!(body(&ws, cx), ["/Todo"]);
    assert!(
        ed.read_with(cx, |e, _| e.slash.is_some()),
        "the menu is still open"
    );
    keys.send(cx, commit("\n"));
    // the first row was taken: the letters are gone and the line is a to-do
    assert_eq!(body(&ws, cx), [""]);
    ed.read_with(cx, |e, _| {
        let kind = e.core.kind_of(e.core.sel.head.block);
        assert!(matches!(kind, Some(BlockKind::Todo { .. })), "{kind:?}");
    });
}

#[gpui::test]
fn a_marked_and_replaced_word_keeps_the_slash_menu(cx: &mut TestAppContext) {
    capital_after_a_slash(cx, &[region(1, 5), commit("Todo")]);
}

#[gpui::test]
fn a_deleted_and_retyped_word_keeps_the_slash_menu(cx: &mut TestAppContext) {
    let delete = ImeOp::DeleteSurrounding {
        before: 4,
        after: 0,
    };
    capital_after_a_slash(cx, &[delete, commit("Todo")]);
}

#[gpui::test]
fn marking_a_region_never_rewrites_it(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.letters(cx, "wait -- now");
    let before = body(&ws, cx);
    keys.send(cx, region(0, 11));
    keys.send(cx, ImeOp::FinishComposing);
    keys.send(cx, region(3, 8));
    keys.send(cx, region(0, 0));
    assert_eq!(body(&ws, cx), before);
}

#[gpui::test]
fn composing_chinese(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.send(cx, compose("n"));
    keys.send(cx, compose("ni"));
    keys.send(cx, compose("nih"));
    keys.send(cx, compose("nihao"));
    keys.send(cx, commit("\u{4f60}\u{597d}"));
    keys.send(cx, compose("m"));
    keys.send(cx, commit("\u{5417}"));
    assert_eq!(body(&ws, cx), ["\u{4f60}\u{597d}\u{5417}"]);
    assert_eq!(keys.session.composing(), None);
}

/// The space-bar drag: the caret moves, and typing lands there.
#[gpui::test]
fn the_keyboard_moves_the_caret(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let mut keys = Keyboard::connect(&editor(&ws, cx));
    keys.letters(cx, "Two words");
    keys.send(cx, ImeOp::SetSelection { start: 4, end: 4 });
    assert_eq!(caret(&ws, cx), 4);
    keys.letters(cx, "more ");
    assert_eq!(body(&ws, cx), ["Two more words"]);
}

#[gpui::test]
fn a_delete_at_the_start_of_a_paragraph_asks_for_backspace(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "one");
    keys.send(cx, commit("\n"));
    keys.session.reset();
    let delete = ImeOp::DeleteSurrounding {
        before: 1,
        after: 0,
    };
    assert_eq!(keys.send(cx, delete.clone()), ImeOutcome::Backspace);
    cx.simulate_keystrokes("backspace");
    assert_eq!(body(&ws, cx), ["one"]);
    keys.session.reset();
    assert_eq!(keys.send(cx, delete), ImeOutcome::Applied);
    assert_eq!(body(&ws, cx), ["on"]);
}

/// The toolbar's "+" with a word chosen: the app's own edit, then the keyboard's echo of the
/// caret it was told about, then typing. The space after the word stays.
#[gpui::test]
fn the_plus_button_over_a_chosen_word_keeps_the_space(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "One two three");
    keys.send(cx, ImeOp::SetSelection { start: 4, end: 7 });
    ed.update_in(cx, |e, window, cx| e.touch_add_block(window, cx));
    cx.run_until_parked();
    assert_eq!(body(&ws, cx), ["One two three"]);
    keys.send(cx, ImeOp::SetSelection { start: 7, end: 7 });
    keys.letters(cx, "h");
    assert_eq!(body(&ws, cx), ["One twoh three"]);
}

/// The web and iOS send the selection they were told about straight back, low end first.
/// Sync or another window can change the note while a word is composing. The keyboard's marked
/// region then names other text, which its next call must not replace.
#[gpui::test]
fn a_note_changed_under_a_composition_loses_nothing(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "one two ");
    keys.send(cx, compose("thr"));
    ed.update(cx, |e, cx| {
        let mut next = e.core.clone();
        next.replace_in_block(next.sel.head.block, 0..0, "New ");
        e.receive_document(&next, cx);
    });
    keys.send(cx, compose("three"));
    // It goes in at the caret, and everything that was there stays.
    assert_eq!(
        body(&ws, cx).join("\n").replacen("three", "", 1),
        "New one two thr"
    );
}

/// A picture or a divider holds no text: the keyboard types into a new paragraph after it, as
/// an attached keyboard does, and its Backspace is the key.
#[gpui::test]
fn a_keyboard_types_and_deletes_with_the_caret_on_a_divider(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "above\n\n---\n\nbelow\n");
    draw(cx, &ws, (390., 844.));
    let ed = editor(&ws, cx);
    let divider = ed.read_with(cx, |e, _| {
        e.core
            .units()
            .into_iter()
            .find(|u| !u.text)
            .expect("a divider")
            .id
    });
    let on_divider = |cx: &mut VisualTestContext| {
        ed.update_in(cx, |e, window, cx| {
            window.focus(&e.focus, cx);
            e.core.sel = Selection::caret(Pos::new(divider, 0));
        });
    };
    on_divider(cx);
    let mut keys = Keyboard::connect(&ed);
    keys.send(cx, commit("a"));
    assert_eq!(body(&ws, cx), ["above", "a", "below"]);
    on_divider(cx);
    keys.session.reset();
    keys.send(cx, compose("n"));
    assert_eq!(body(&ws, cx), ["above", "n", "a", "below"]);
    on_divider(cx);
    keys.session.reset();
    let delete = ImeOp::DeleteSurrounding {
        before: 1,
        after: 0,
    };
    assert_eq!(keys.send(cx, delete), ImeOutcome::Backspace);
}

/// A soft keyboard's Backspace is a delete, not a key: at a list "+" just opened it closes the
/// list and leaves the text, and the keyboard goes on typing in the right place.
#[gpui::test]
fn a_keyboard_backspace_at_an_untouched_list_closes_only_the_list(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "one");
    ed.update_in(cx, |e, window, cx| e.touch_add_block(window, cx));
    cx.run_until_parked();
    let delete = ImeOp::DeleteSurrounding {
        before: 1,
        after: 0,
    };
    // the platform answers this with the key itself
    assert_eq!(keys.send(cx, delete), ImeOutcome::Backspace);
    cx.simulate_keystrokes("backspace");
    assert!(ed.read_with(cx, |e, _| e.slash.is_none()));
    assert_eq!(body(&ws, cx), ["one"]);
    keys.letters(cx, "x");
    assert_eq!(body(&ws, cx), ["onex"]);
}

/// One word composed letter by letter is one thing to undo, as typed letters are.
#[gpui::test]
fn a_composed_word_undoes_in_one_step(cx: &mut TestAppContext) {
    let composed = |keys: &mut Keyboard<Editor>, cx: &mut VisualTestContext| {
        for so_far in ["n", "ni", "nih", "nihao"] {
            keys.send(cx, compose(so_far));
        }
        keys.send(cx, commit("\u{4f60}\u{597d}"));
    };
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    ed.update(cx, |e, _| e.core.break_coalescing());
    let mut keys = Keyboard::connect(&ed);
    composed(&mut keys, cx);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(body(&ws, cx), [""]);

    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
    let mut keys = Keyboard::connect(&field);
    for so_far in ["n", "ni", "nih", "nihao"] {
        keys.send(cx, compose(so_far));
    }
    keys.send(cx, commit("\u{4f60}\u{597d}"));
    cx.update(|window, cx| {
        crate::input::bind_keys(cx);
        window.focus(&gpui::Focusable::focus_handle(&field, cx), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "");
}

/// Composing over a selection that spans two paragraphs replaces it where it starts.
#[gpui::test]
fn composing_over_two_chosen_paragraphs_lands_where_they_join(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "first");
    keys.send(cx, commit("\n"));
    keys.session.reset();
    keys.letters(cx, "second");
    let first = block_with_text(&ws, cx, "first");
    let second = block_with_text(&ws, cx, "second");
    ed.update(cx, |e, _| {
        e.core.sel = Selection {
            anchor: Pos::new(first, 2),
            head: Pos::new(second, 4),
        };
    });
    keys.session.reset();
    keys.send(cx, compose("x"));
    assert_eq!(body(&ws, cx), ["fixnd"]);
}

/// What is typed never reaches a log (CONSTITUTION Article 6): no log call of the Android
/// keyboard's Rust names anything that holds text, and its Java side logs nothing at all.
#[test]
fn the_keyboard_code_logs_no_typed_text() {
    let rust = [
        include_str!(
            "../../../../../vendor/gpui/crates/gpui_platform_android/src/android/window.rs"
        ),
        include_str!(
            "../../../../../vendor/gpui/crates/gpui_platform_android/src/android/ime_queue.rs"
        ),
    ];
    for source in rust {
        for call in source.split("log::").skip(1) {
            let Some(end) = call.find(");") else { continue };
            // The arguments, without the words of the message itself.
            let arguments: String = call[..end].split('"').step_by(2).collect();
            let inline = ["{text", "{typed", "{shown", "{queued", "{press"];
            let named = arguments
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| matches!(word, "text" | "typed" | "shown" | "queued" | "press"));
            assert!(!named, "a log call names typed text: {}", &call[..end]);
            assert!(
                !inline.iter().any(|name| call[..end].contains(name)),
                "{}",
                &call[..end]
            );
        }
    }
    let java = include_str!(
        "../../../../../platforms/android/app/src/main/java/dev/zed/gpui/ImeActivity.java"
    );
    for logging in ["Log.", "System.out", "System.err", "printStackTrace"] {
        assert!(
            !java.contains(logging),
            "the keyboard's Java side logs: {logging}"
        );
    }
}

#[gpui::test]
fn a_selection_echoed_back_changes_nothing(cx: &mut TestAppContext) {
    fn echo<V: EntityInputHandler>(view: &Entity<V>, cx: &mut VisualTestContext) {
        view.update_in(cx, |v, window, cx| {
            let reported = v
                .selected_text_range(true, window, cx)
                .expect("a selection is reported");
            v.set_selected_text_range(reported.range, window, cx);
        });
    }
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    let mut keys = Keyboard::connect(&ed);
    keys.letters(cx, "first");
    keys.send(cx, commit("\n"));
    keys.session.reset();
    keys.letters(cx, "second");
    let first = block_with_text(&ws, cx, "first");
    let second = block_with_text(&ws, cx, "second");
    for (anchor, head) in [
        ((second, 1), (second, 4)),
        ((second, 4), (second, 1)),
        ((second, 3), (second, 3)),
        ((first, 2), (second, 4)),
        ((second, 4), (first, 2)),
    ] {
        let chosen = Selection {
            anchor: Pos::new(anchor.0, anchor.1),
            head: Pos::new(head.0, head.1),
        };
        ed.update(cx, |e, _| e.core.sel = chosen);
        echo(&ed, cx);
        assert!(
            ed.read_with(cx, |e, _| e.core.sel == chosen),
            "{anchor:?} to {head:?}"
        );
    }

    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
    let mut keys = Keyboard::connect(&field);
    keys.letters(cx, "second");
    for (start, end) in [(1, 4), (4, 1), (3, 3)] {
        keys.send(cx, ImeOp::SetSelection { start, end });
        echo(&field, cx);
        let kept = field.update_in(cx, |f, window, cx| {
            f.selected_text_range(true, window, cx)
                .map(|s| (s.range, s.reversed))
        });
        assert_eq!(kept, Some((start.min(end)..start.max(end), end < start)));
    }
}

#[gpui::test]
fn the_key_field_takes_every_letter(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
    field.update(cx, |f, _| f.masked = true);
    let mut keys = Keyboard::connect(&field);
    keys.letters(cx, "made-up-key-for-test-123");
    assert_eq!(
        field.read_with(cx, |f, _| f.text.clone()),
        "made-up-key-for-test-123"
    );
}

/// Android's editable text, as `BaseInputConnection` keeps it.
#[derive(Default)]
struct Model {
    text: Vec<u16>,
    anchor: usize,
    caret: usize,
    composing: Option<Range<usize>>,
}

impl Model {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn put(&mut self, target: Range<usize>, text: &str, new_cursor: i32) -> Range<usize> {
        let new: Vec<u16> = text.encode_utf16().collect();
        let inserted = target.start..target.start + new.len();
        self.text.splice(target, new);
        let at = if new_cursor > 0 {
            inserted.end + new_cursor as usize - 1
        } else {
            inserted
                .start
                .saturating_sub(new_cursor.unsigned_abs() as usize)
        };
        self.anchor = at.min(self.text.len());
        self.caret = self.anchor;
        inserted
    }

    fn apply(&mut self, op: &ImeOp) {
        let units = self.text.len();
        let sorted = |a: usize, b: usize| a.min(b).min(units)..a.max(b).min(units);
        let target = self.composing.clone().unwrap_or_else(|| self.selection());
        match op {
            ImeOp::CommitText { text, new_cursor } => {
                self.composing = None;
                if !(text.is_empty() && target.is_empty()) {
                    self.put(target, text, *new_cursor);
                } else if *new_cursor != 1 {
                    self.put(target, "", *new_cursor);
                }
            }
            ImeOp::SetComposingText { text, new_cursor } => {
                let inserted = self.put(target, text, *new_cursor);
                self.composing = (!inserted.is_empty()).then_some(inserted);
            }
            ImeOp::SetComposingRegion { start, end } => {
                let r = sorted(*start, *end);
                self.composing = (!r.is_empty()).then_some(r);
            }
            ImeOp::FinishComposing => self.composing = None,
            ImeOp::SetSelection { start, end } => {
                (self.anchor, self.caret) = ((*start).min(units), (*end).min(units));
            }
            ImeOp::DeleteSurrounding { before, after } => {
                let mut keep = self.selection();
                if let Some(c) = &self.composing {
                    keep = keep.start.min(c.start)..keep.end.max(c.end);
                }
                self.text
                    .drain(keep.end..keep.end.saturating_add(*after).min(units));
                let head = keep.start.saturating_sub(*before)..keep.start;
                let cut = head.len();
                self.text.drain(head);
                self.anchor -= cut;
                self.caret -= cut;
                self.composing = self.composing.take().map(|c| c.start - cut..c.end - cut);
            }
            ImeOp::ReplaceText {
                start,
                end,
                text,
                new_cursor,
            } => {
                self.composing = None;
                self.put(sorted(*start, *end), text, *new_cursor);
            }
            ImeOp::DeleteSurroundingCodePoints { before, after } => {
                // Every letter here is one unit.
                self.apply(&ImeOp::DeleteSurrounding {
                    before: *before,
                    after: *after,
                });
            }
        }
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    /// Letters only, so no Markdown shortcut runs in the editor; some are not ASCII.
    fn word(&mut self) -> String {
        const LETTERS: [char; 6] = ['a', 'b', 'Z', '\u{e9}', '\u{4f60}', 'q'];
        (0..self.below(4)).map(|_| LETTERS[self.below(6)]).collect()
    }

    fn op(&mut self, units: usize) -> ImeOp {
        let new_cursor = [1, 1, 1, 0, -1, 2][self.below(6)];
        let at = |rng: &mut Self| rng.below(units + 1);
        match self.below(8) {
            0 => ImeOp::CommitText {
                text: self.word(),
                new_cursor,
            },
            1 => ImeOp::SetComposingText {
                text: self.word(),
                new_cursor,
            },
            2 => region(at(self), at(self)),
            3 => ImeOp::FinishComposing,
            4 => ImeOp::SetSelection {
                start: at(self),
                end: at(self),
            },
            5 => ImeOp::DeleteSurrounding {
                before: self.below(4),
                after: self.below(4),
            },
            6 => ImeOp::DeleteSurroundingCodePoints {
                before: self.below(4),
                after: self.below(4),
            },
            _ => ImeOp::ReplaceText {
                start: at(self),
                end: at(self),
                text: self.word(),
                new_cursor,
            },
        }
    }
}

/// Random call orders on `view`, compared with the model after every call. `read` gives the
/// field's text, anchor and caret in UTF-16 units.
fn random_calls<V: EntityInputHandler>(
    cx: &mut VisualTestContext,
    view: &Entity<V>,
    seeds: Range<u64>,
    read: impl Fn(&mut VisualTestContext) -> (String, usize, usize),
) {
    let mut keys = Keyboard::connect(view);
    let mut model = Model::default();
    for seed in seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut calls = Vec::new();
        for _ in 0..24 {
            let op = rng.op(model.text.len());
            calls.push(op.clone());
            model.apply(&op);
            keys.send(cx, op);
            let (text, anchor, caret) = read(cx);
            assert_eq!(
                (text, anchor, caret, keys.session.composing()),
                (
                    String::from_utf16_lossy(&model.text),
                    model.anchor,
                    model.caret,
                    model.composing.clone()
                ),
                "seed {seed}: {calls:?}"
            );
        }
    }
}

#[gpui::test]
fn random_keyboard_calls_on_a_field(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
    random_calls(cx, &field.clone(), 0..400, |cx| {
        field.update_in(cx, |f, window, cx| {
            let s = f
                .selected_text_range(true, window, cx)
                .expect("a field always has a selection");
            let (anchor, caret) = if s.reversed {
                (s.range.end, s.range.start)
            } else {
                (s.range.start, s.range.end)
            };
            (f.text.clone(), anchor, caret)
        })
    });
}

#[gpui::test]
fn random_keyboard_calls_on_the_editor(cx: &mut TestAppContext) {
    let (ws, cx) = empty_paragraph(cx);
    let ed = editor(&ws, cx);
    random_calls(cx, &ed.clone(), 0..150, |cx| {
        ed.read_with(cx, |e, _| {
            let block = e.core.sel.head.block;
            let text = e
                .core
                .text_of(block)
                .map_or_else(String::new, |t| t.text.clone());
            let units = |at: usize| text[..at].encode_utf16().count();
            let (anchor, caret) = (
                units(e.core.sel.anchor.offset),
                units(e.core.sel.head.offset),
            );
            (text, anchor, caret)
        })
    });
}

// ---- which taps ask for the keyboard ----
//
// A keyboard put away by the system Back comes back only when a tap asks for it, so every tap
// that leaves a caret to type at has to ask, and no other tap may: an ask outlives its tap and
// covers whatever the tap opened.

const PHONE: (f32, f32) = (390., 844.);

/// Taps `at` and returns the keyboard requests the tap made.
fn asks_at(cx: &mut VisualTestContext, ws: &Entity<Workspace>, at: Point<Pixels>) -> u32 {
    let _ = crate::editor::view::take_keyboard_requests();
    cx.simulate_click(at, Modifiers::none());
    draw(cx, ws, PHONE);
    crate::editor::view::take_keyboard_requests()
}

/// A point on the first paragraph's text, at byte `offset`.
fn on_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext, offset: usize) -> Point<Pixels> {
    let (block, _) = text_block(ws, cx);
    caret_point(ws, cx, block, offset) + point(px(3.), px(6.))
}

#[gpui::test]
fn a_tap_on_a_line_or_on_the_page_under_it_asks_for_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, PHONE);
    let line = on_text(&ws, cx, 2);
    let under = line + point(px(0.), px(120.));
    assert_eq!(asks_at(cx, &ws, line), 1, "a line");
    assert_eq!(
        asks_at(cx, &ws, under),
        1,
        "the empty page under the last line"
    );
}

#[gpui::test]
fn a_tap_on_a_diagram_asks_for_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n```mermaid\ngraph TD; A-->B\n```\n");
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    let diagram = cx.debug_bounds("code-diagram").expect("the diagram alone");
    assert_eq!(
        asks_at(cx, &ws, diagram.center()),
        1,
        "it puts the caret in the code"
    );
}

#[gpui::test]
fn a_tap_that_opens_something_asks_for_no_keyboard(cx: &mut TestAppContext) {
    let note = |name: &str, body: &str| (name.to_owned(), format!("# {name}\n\n{body}\n"));
    let (ws, cx) = open_files(
        cx,
        &[
            note(
                "Parking",
                "See [[Newsletter]] and [a site](https://example.com).",
            ),
            note("Newsletter", "Short bus rides."),
        ],
    );
    let parking = ws.read_with(cx, |w, _| {
        let entry = w.entries.iter().find(|e| e.title == "Parking");
        entry.map(|e| e.id.clone()).expect("Parking")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, PHONE);
    let (block, _) = text_block(&ws, cx);
    let site = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let text = e.core.text_of(block).expect("its text");
        text.text.find("a site").expect("the link's words")
    });
    let link = on_text(&ws, cx, site + 1);
    assert_eq!(asks_at(cx, &ws, link), 0, "a link");
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
    // The chip is the one character after "See ".
    let chip = on_text(&ws, cx, "See ".len());
    assert_eq!(asks_at(cx, &ws, chip), 0, "a note chip");
    ws.read_with(cx, |w, _| {
        assert_ne!(
            w.current.as_ref(),
            Some(&parking),
            "the chip opened its note"
        );
    });
}

#[gpui::test]
fn commented_words_open_their_card_first_and_take_the_keyboard_second(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, PHONE);
    let (block, _) = text_block(&ws, cx);
    let ed = editor(&ws, cx);
    let underline = |cx: &mut VisualTestContext| {
        ed.update(cx, |e, cx| {
            let mark = Mark {
                ann: "note".into(),
                range: 6..11,
                kind: delu_annot::Kind::Comment,
                quote: "bravo".into(),
                at: 0,
                uncertain: false,
            };
            e.margin.by_block.insert(block.0, vec![mark]);
            cx.notify();
        });
        draw(cx, &ws, PHONE);
    };
    let open = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.reader.selected.clone());
    underline(cx);
    let words = on_text(&ws, cx, 8);
    assert_eq!(asks_at(cx, &ws, words), 0, "the first tap only opens");
    assert_eq!(open(cx).as_deref(), Some("note"), "it opened the card");
    // No card stands behind this underline, so opening it redrew the marks without it.
    underline(cx);
    assert_eq!(asks_at(cx, &ws, words), 1, "the second tap writes");
    assert_eq!(open(cx), None, "the phone's sheet is out of the way");
}

#[gpui::test]
fn reading_mode_asks_for_no_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, PHONE);
    let ed = editor(&ws, cx);
    ed.update(cx, |e, cx| e.set_read_only(true, cx));
    draw(cx, &ws, PHONE);
    let line = on_text(&ws, cx, 2);
    assert_eq!(asks_at(cx, &ws, line), 0, "a line");
    assert_eq!(
        asks_at(cx, &ws, line + point(px(0.), px(120.))),
        0,
        "under it"
    );
}
