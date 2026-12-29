//! Single-line text field used for search, link URLs and the code language
//! picker. Rendering reuses the editor's rich text element.

use crate::editor::core::{next_word, prev_word, word_holding};
use crate::editor::text::{RichTextElement, SharedLayoutCache, TextSpec};
use crate::model::{Align, BlockId, RichText};
use crate::theme::Theme;
use delu_doc::editor::arrive::{Side, map_in_text};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{cell::Cell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    field,
    [
        Backspace,
        DeleteToHome,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Home,
        End,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Submit,
        ShiftSubmit,
        Cancel,
        Up,
        Down,
        Undo,
        Redo,
        Tab,
        ShiftTab
    ]
);

/// `r` inside `s` on character boundaries: an input method's offsets can be stale (#505), and a
/// slice past the end panics in the window procedure, which can't unwind.
pub(crate) fn clamp_range(s: &str, r: Range<usize>) -> Range<usize> {
    let e = s.floor_char_boundary(r.end);
    s.floor_char_boundary(r.start).min(e)..e
}

pub fn bind_keys(cx: &mut App) {
    let c = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("cmd-backspace", DeleteToHome, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        // ⌥← / ⌥→ move by word, ⌥⇧← / ⌥⇧→ select by word, as in any native field.
        KeyBinding::new("alt-left", WordLeft, c),
        KeyBinding::new("alt-right", WordRight, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("cmd-left", Home, c),
        KeyBinding::new("cmd-right", End, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("cmd-c", Copy, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("shift-enter", ShiftSubmit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("ctrl-p", Up, c),
        KeyBinding::new("ctrl-n", Down, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", ShiftTab, c),
        // the field's own typing, as any native field (飞书's cell editor too); `undo`
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed,
    Submit,
    /// Shift+Enter (查找: previous match).
    ShiftSubmit,
    Cancel,
    Up,
    Down,
    /// Backspace with nothing to delete (an image caption selects its block).
    BackspaceEmpty,
    /// Left with a caret at the start / Right with a caret at the end.
    LeftEdge,
    RightEdge,
    /// Tab / Shift+Tab when `tab_events` is set (moving between fields).
    Tab,
    ShiftTab,
    /// A press outside a field that `ends_outside`.
    PressedOut,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(u64::MAX - 1_000_000);

pub struct TextField {
    focus: FocusHandle,
    pub text: String,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    /// What a screen reader calls the field, where its placeholder is not its name.
    pub name: Option<SharedString>,
    cache: SharedLayoutCache,
    id: BlockId,
    pub size: f32,
    pub line_height: f32,
    /// The words' colour, asked for at each draw, so a field built before a theme change
    /// follows it.
    pub color: fn() -> Hsla,
    pub align: Align,
    /// Wrap long text onto more lines instead of scrolling it.
    pub wrap: bool,
    /// While it has no keys, a single line too long for the box ends in "…" instead of being
    /// cut off.
    pub ellipsis: bool,
    /// Enter and pasted newlines insert line breaks; Up/Down move by line.
    pub multiline: bool,
    /// Keyboard assistance (autocorrect, suggestions, sentence capitals) for this field:
    /// on for prose and replies, off for search, tags, paths and keys (design-notes 11.8).
    pub suggestions: bool,
    pub mono: bool,
    /// Fonts by run (`TextSpec::font_runs`).
    pub font_runs: Option<crate::editor::text::FontRuns>,
    /// A family of its own instead of the UI's (a table's cell: the text where the cell draws it).
    pub font: Option<&'static str>,
    /// Lines' ascent and descent (`TextSpec::metrics`).
    pub metrics: Option<(f32, f32)>,
    /// Where rows break (`TextSpec::breaks`).
    pub breaks: Option<crate::editor::text::Breaks>,
    /// `TextSpec::shift`.
    pub shift: Point<Pixels>,
    /// Longest text in chars (longer input is cut off).
    pub max_len: Option<usize>,
    /// Only ASCII digits get in (number inputs).
    pub digits: bool,
    /// Tab / Shift+Tab emit events instead of reaching the parent.
    pub tab_events: bool,
    /// Shift+Enter breaks the line in a field whose Enter submits (a table's text cell).
    pub shift_newline: bool,
    /// A screen reader is told of the field only while it has the keys: one drawn in a page it
    /// reads otherwise (a caption in the note).
    pub told_when_focused: bool,
    /// Draw no caret even when focused (a field that takes keys before it
    /// looks focused, like the emoji search).
    pub hide_caret: bool,
    /// A one-line rename: a press outside it is told (`PressedOut`), and ends it.
    pub ends_outside: bool,
    selecting: bool,
    /// Typing hides the mouse pointer until it moves (see the editor's).
    pointer_hidden: bool,
    /// Horizontal scroll of a single-line field, shared with its text element.
    scroll: Rc<Cell<Pixels>>,
    /// What ⌘Z / ⌘⇧Z go back and forth through.
    history: History,
    /// A secret field (a key, a password): the text only ever draws as
    /// dots, copy/cut never run, the platform reads dots not the text,
    /// and screen readers hear "Key entered" under the password role.
    pub masked: bool,
    /// A secret field asked to show what it holds, to be compared with a page:
    /// it draws and reads aloud as text, and is a secret in every other way.
    pub shown: bool,
    /// A masked field's paste hook (the key field): handed the clipboard
    /// text before anything is inserted; `true` means handled (saved, or
    /// refused with a message), `false` falls through to a plain masked
    /// replace. Only an empty field is hooked by the key field's own rule.
    pub on_masked_paste:
        Option<Rc<dyn Fn(&mut TextField, String, &mut Context<TextField>) -> bool>>,
}

/// One clipboard token as a key: surrounding breaks, spaces and quotes cut
/// away; anything with whitespace or controls inside is not a key at all.
#[must_use]
pub(crate) fn sanitize_paste_token(raw: &str) -> Option<String> {
    let mut t = raw.trim();
    loop {
        let unquoted = t
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')));
        match unquoted {
            Some(u) => t = u.trim(),
            None => break,
        }
    }
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        None
    } else {
        Some(t.to_owned())
    }
}

/// The text and selection a field had before (or after) one step.
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    text: String,
    sel: Range<usize>,
    reversed: bool,
}

/// What kind of change [`TextField::replace_as`] is making, for its undo steps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    /// Text the keyboard committed.
    Typed,
    /// Anything else: a step of its own, which nothing joins.
    Own,
    /// A composition's end: its start was remembered.
    Composed,
}

/// Steps a field remembers.
const UNDO_DEPTH: usize = 100;

/// A field's steps: the state before each, and those undone.
#[derive(Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Where the caret was left by typing: the next character typed there joins that step.
    typing_at: Option<usize>,
}

impl History {
    /// `now` is about to change at `at` (an insertion when `insert`): a new step, unless it carries on
    /// the typing just before it.
    fn remember(&mut self, now: Snapshot, at: usize, insert: bool) {
        if insert && self.typing_at == Some(at) {
            return;
        }
        self.undo.push(now);
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// ⌘Z (`back`) or ⌘⇧Z from `now`: the state to show, none with nothing to go to.
    fn step(&mut self, back: bool, now: Snapshot) -> Option<Snapshot> {
        let to = if back {
            self.undo.pop()
        } else {
            self.redo.pop()
        }?;
        if back {
            self.redo.push(now)
        } else {
            self.undo.push(now)
        }
        self.typing_at = None;
        Some(to)
    }

    /// The text was `was` and is `now`, changed elsewhere: the same change is made in every step,
    /// so going back through them takes out only what was typed here. A step whose own change
    /// meets that one goes, with those behind it.
    fn rebase(&mut self, was: &str, now: &str) {
        let theirs = replaced(was, now);
        for steps in [&mut self.undo, &mut self.redo] {
            // The next one to be taken is last.
            let mut from = steps.len();
            for step in steps.iter_mut().rev() {
                let Some(text) = both(was, replaced(was, &step.text), theirs.clone()) else {
                    break;
                };
                let at = |i| map_in_text(&step.text, &text, i, Side::Left);
                step.sel = at(step.sel.start)..at(step.sel.end);
                step.text = text;
                from -= 1;
            }
            steps.drain(..from);
        }
        self.typing_at = None;
    }
}

/// The one stretch of `a` that was replaced to make `b`, and with what.
fn replaced<'a>(a: &str, b: &'a str) -> (Range<usize>, &'a str) {
    let same = |x: char, y: char| (x == y).then(|| x.len_utf8());
    let start: usize = a
        .chars()
        .zip(b.chars())
        .map_while(|(x, y)| same(x, y))
        .sum();
    let end: usize = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .map_while(|(x, y)| same(x, y))
        .sum();
    (start..a.len() - end, &b[start..b.len() - end])
}

/// `was` with both replacements made in it, `None` where they meet.
fn both(was: &str, one: (Range<usize>, &str), other: (Range<usize>, &str)) -> Option<String> {
    let (first, second) = if one.0.end <= other.0.start {
        (one, other)
    } else if other.0.end <= one.0.start {
        (other, one)
    } else {
        return None;
    };
    Some(
        [
            &was[..first.0.start],
            first.1,
            &was[first.0.end..second.0.start],
            second.1,
            &was[second.0.end..],
        ]
        .concat(),
    )
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        TextField {
            focus: cx.focus_handle().tab_stop(true),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            marked: None,
            placeholder: placeholder.into(),
            name: None,
            cache: Default::default(),
            id: BlockId(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            // macOS's control text: 13pt.
            size: 13.,
            line_height: 20.,
            color: Theme::text,
            align: Align::Left,
            wrap: false,
            ellipsis: false,
            multiline: false,
            suggestions: true,
            mono: false,
            font_runs: None,
            font: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            max_len: None,
            digits: false,
            tab_events: false,
            shift_newline: false,
            hide_caret: false,
            told_when_focused: false,
            ends_outside: false,
            selecting: false,
            pointer_hidden: false,
            scroll: Rc::new(Cell::new(px(0.))),
            history: History::default(),
            masked: false,
            shown: false,
            on_masked_paste: None,
        }
    }

    /// The colour the words are drawn in, under the theme in front now.
    pub(crate) fn ink(&self) -> Hsla {
        (self.color)()
    }

    pub fn set_placeholder(&mut self, s: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = s.into();
        cx.notify();
    }

    /// New text from outside (a cell opened, a field reset): what was typed before is no longer undone.
    /// Whether a word is being composed in the field.
    pub(crate) fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn set_text(&mut self, s: &str, cx: &mut Context<Self>) {
        self.text = s.to_string();
        self.sel = self.text.len()..self.text.len();
        self.marked = None;
        self.forget_history();
        cx.notify();
    }

    fn forget_history(&mut self) {
        self.history = History::default();
    }

    /// The same field's words as another window saved them: the caret and selection stay where
    /// the words before them are unchanged, and a caret at the end stays at the end.
    pub(crate) fn take_text(&mut self, s: &str, cx: &mut Context<Self>) {
        let (sel, reversed) = (self.sel.clone(), self.reversed);
        let keep = sel.start < self.text.len() && s.starts_with(&self.text[..sel.end]);
        self.set_text(s, cx);
        if keep {
            (self.sel, self.reversed) = (sel, reversed);
        }
    }

    /// The field's words as they were changed elsewhere while being typed in: the caret, the
    /// selection and a composition go with their words, and what was typed here can still be
    /// undone.
    pub(crate) fn follow_text(&mut self, s: &str, cx: &mut Context<Self>) {
        if s == self.text {
            return;
        }
        let was = std::mem::replace(&mut self.text, s.to_string());
        let to = |at, side| map_in_text(&was, s, at, side);
        let range = |r: &Range<usize>| {
            let start = to(r.start, Side::Right);
            start..to(r.end, Side::Left).max(start)
        };
        self.sel = if self.sel.is_empty() {
            let at = to(self.sel.start, Side::Left);
            at..at
        } else {
            range(&self.sel)
        };
        self.marked = self.marked.take().map(|r| range(&r));
        self.history.rebase(&was, s);
        cx.notify();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            sel: self.sel.clone(),
            reversed: self.reversed,
        }
    }

    fn remember(&mut self, at: usize, insert: bool) {
        let now = self.snapshot();
        self.history.remember(now, at, insert);
    }

    /// ⌘Z (`back`) or ⌘⇧Z: false with nothing to go to.
    /// Whether there is a step to take back, and one to put again: what a bar's keys dim by.
    pub(crate) fn history_ends(&self) -> (bool, bool) {
        (!self.history.undo.is_empty(), !self.history.redo.is_empty())
    }

    /// Takes one of the field's own steps, back or again. False with none that way. Never goes on
    /// to whatever is behind the field, as the chord does.
    pub(crate) fn step(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let now = self.snapshot();
        let Some(to) = self.history.step(back, now) else {
            return false;
        };
        (self.text, self.sel, self.reversed) = (to.text, to.sel, to.reversed);
        self.marked = None;
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
        true
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.sel = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    /// Put the caret after the last character (a rendered caption opening its
    /// source has no click position to map).
    pub(crate) fn caret_to_end(&mut self, cx: &mut Context<Self>) {
        self.sel = self.text.len()..self.text.len();
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    /// Selects `r` (byte offsets, clamped; a caret when empty).
    pub fn select_range(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        let (a, b) = (r.start.min(self.text.len()), r.end.min(self.text.len()));
        self.sel = a.min(b)..a.max(b);
        self.reversed = false;
        cx.notify();
    }

    /// The selected bytes (empty at a caret).
    #[cfg(test)]
    pub(crate) fn selection(&self) -> Range<usize> {
        self.sel.clone()
    }

    /// The caret (the selection's moving end).
    pub fn caret(&self) -> usize {
        self.cursor()
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The grey words shown while the field is empty (what the palette asserts: B3-48).
    #[cfg(test)]
    pub(crate) fn placeholder(&self) -> &SharedString {
        &self.placeholder
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    fn move_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.history.typing_at = None;
        self.sel = o..o;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.history.typing_at = None;
        if self.reversed {
            self.sel.start = o;
        } else {
            self.sel.end = o;
        }
        if self.sel.end < self.sel.start {
            self.reversed = !self.reversed;
            self.sel = self.sel.end..self.sel.start;
        }
        cx.notify();
    }

    fn prev(&self, o: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < o).then_some(i))
            .unwrap_or(0)
    }

    fn next(&self, o: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > o).then_some(i))
            .unwrap_or(self.text.len())
    }

    /// An edit that is not typing (paste, cut, delete, a new line): a step of its own.
    fn replace(&mut self, range: Range<usize>, s: &str, cx: &mut Context<Self>) {
        self.replace_as(range, s, Edit::Own, cx)
    }

    fn replace_as(&mut self, range: Range<usize>, s: &str, edit: Edit, cx: &mut Context<Self>) {
        let range = clamp_range(&self.text, range);
        // typing at the caret or over the selection; typing on joins its step
        let typed = edit == Edit::Typed
            && (range.is_empty() || range == self.sel)
            && !s.is_empty()
            && !s.contains(['\n', '\r']);
        let record = edit != Edit::Composed;
        if record {
            // over a selection it starts a step, never joins the one before
            self.remember(range.start, typed && range.is_empty());
        }
        let s = self.admit(&range, s);
        // a key's edit (Backspace, ⌘X, ⌘V…) ends a composition: its old range would outlive the text (#505)
        if record {
            self.marked = None;
        }
        self.text.replace_range(range.clone(), &s);
        let o = range.start + s.len();
        self.sel = o..o;
        self.reversed = false;
        self.history.typing_at = (typed || !record).then_some(o);
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    /// What of `s` this field lets in at `range` (see [`admit`]).
    fn admit(&self, range: &Range<usize>, s: &str) -> String {
        admit(
            &self.text,
            range,
            s,
            self.multiline,
            self.digits,
            self.max_len,
        )
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_empty() {
            // Held, it empties the field and stops there: only a new press goes on.
            if !crate::app::press_repeating(cx, window) {
                cx.emit(TextFieldEvent::BackspaceEmpty);
            }
            return;
        }
        if self.sel.is_empty() {
            let p = self.prev(self.cursor());
            self.select_to(p, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    /// ⌘Backspace: delete from the caret back to the start of the line, matching
    /// macOS. Single-line fields (名字、搜索) have one line, so it clears the prefix.
    fn delete_to_home(&mut self, _: &DeleteToHome, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let start = self.text[..self.cursor()].rfind('\n').map_or(0, |i| i + 1);
            self.select_to(start, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let n = self.next(self.cursor());
            self.select_to(n, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() && self.cursor() == 0 {
            cx.emit(TextFieldEvent::LeftEdge);
        }
        let o = if self.sel.is_empty() {
            self.prev(self.cursor())
        } else {
            self.sel.start
        };
        self.move_to(o, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() && self.cursor() == self.text.len() {
            cx.emit(TextFieldEvent::RightEdge);
        }
        let o = if self.sel.is_empty() {
            self.next(self.cursor())
        } else {
            self.sel.end
        };
        self.move_to(o, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let p = self.prev(self.cursor());
        self.select_to(p, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.next(self.cursor());
        self.select_to(n, cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let o = if self.sel.is_empty() {
            prev_word(&self.text, self.cursor())
        } else {
            self.sel.start
        };
        self.move_to(o, cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        let o = if self.sel.is_empty() {
            next_word(&self.text, self.cursor())
        } else {
            self.sel.end
        };
        self.move_to(o, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let p = prev_word(&self.text, self.cursor());
        self.select_to(p, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let n = next_word(&self.text, self.cursor());
        self.select_to(n, cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.text.len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all_text(cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        // A secret never reaches the clipboard.
        if self.masked {
            return;
        }
        if !self.sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.sel.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        if !self.sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.sel.clone()].to_string(),
            ));
            self.replace(self.sel.clone(), "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_family = "wasm") {
            return crate::clipboard::web_paste(self, window, cx, |f, item, window, cx| {
                EntityInputHandler::paste(f, item, window, cx);
            });
        }
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
            self.paste_text(&t, window, cx);
        }
    }

    fn paste_text(&mut self, t: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked
            && let Some(hook) = self.on_masked_paste.clone()
            && hook(self, t.to_owned(), cx)
        {
            // the paste saved the key (or refused it): a send, once per press
            crate::app::press_took(cx, window, crate::app::PressTook::Once);
            return;
        }
        self.replace(self.sel.clone(), t, cx);
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.replace(self.sel.clone(), "\n", cx);
        }
        // sending, opening, naming: once per press; a subscriber that steps (find) claims it back
        crate::app::press_took(cx, window, crate::app::PressTook::Once);
        cx.emit(TextFieldEvent::Submit);
    }

    fn shift_submit(&mut self, _: &ShiftSubmit, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.replace(self.sel.clone(), "\n", cx);
        }
        if self.shift_newline {
            self.multiline = true;
            self.replace(self.sel.clone(), "\n", cx);
            self.multiline = false;
            return;
        }
        crate::app::press_took(cx, window, crate::app::PressTook::Once);
        cx.emit(TextFieldEvent::ShiftSubmit);
    }

    /// ⌘Z / ⌘⇧Z: the field's own steps. With none left a single-line field lets the keys go on (a table's
    /// cell: nowhere, its table waits until the cell is left), a multi-line one keeps them.
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        // held, it goes on through the field's steps
        crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
        if !self.step(true, cx) && !self.multiline {
            cx.propagate();
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        // held, it goes on through the field's steps
        crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
        if !self.step(false, cx) && !self.multiline {
            cx.propagate();
        }
    }

    fn tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        match (self.tab_events, self.multiline) {
            (true, _) => {
                // the next or previous field: held, it stops there
                crate::app::press_took(cx, window, crate::app::PressTook::Walk);
                cx.emit(TextFieldEvent::Tab)
            }
            (false, false) => cx.propagate(),
            _ => {}
        }
    }

    fn shift_tab(&mut self, _: &ShiftTab, window: &mut Window, cx: &mut Context<Self>) {
        match (self.tab_events, self.multiline) {
            (true, _) => {
                // the next or previous field: held, it stops there
                crate::app::press_took(cx, window, crate::app::PressTook::Walk);
                cx.emit(TextFieldEvent::ShiftTab)
            }
            (false, false) => cx.propagate(),
            _ => {}
        }
    }

    /// Move the caret a line up (`-1`) or down; past the first/last line it
    /// goes to the start/end.
    fn move_line(&mut self, dir: f32, cx: &mut Context<Self>) {
        let target = {
            let cache = self.cache.borrow();
            let Some(l) = cache.get(&self.id) else { return };
            let at = l.position_for(self.cursor());
            let y = at.y + l.line_height * (0.5 + dir);
            let first = l.position_for(0).y;
            let last = l.position_for(self.text.len()).y;
            if y < first {
                0
            } else if y > last + l.line_height {
                self.text.len()
            } else {
                l.index_for(point(at.x, y)).min(self.text.len())
            }
        };
        self.move_to(target, cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Cancel);
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.move_line(-1., cx);
        }
        cx.emit(TextFieldEvent::Up);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.move_line(1., cx);
        }
        cx.emit(TextFieldEvent::Down);
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        self.cache
            .borrow()
            .get(&self.id)
            .map(|l| l.index_for(p))
            .unwrap_or(0)
            .min(self.text.len())
    }

    fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A shortened line was drawn without the text's layout: the press goes to its end.
        let shortened = self.ellipsis && !self.focus.is_focused(window) && !self.text.is_empty();
        window.focus(&self.focus, cx);
        // A tap in a field is an editing gesture: a keyboard the system Back or the toolbar put
        // down has left the field focused with no IME, and repainting alone must not bring it
        // back (`gpui::EntityInputHandler`). The editor's own tap asks the same; desktop backends
        // make it a no-op.
        window.request_virtual_keyboard();
        if shortened {
            self.move_to(self.text.len(), cx);
            return;
        }
        let i = self.index_for(ev.position);
        // double click: the word under the pointer (as in any text field); triple: everything
        if ev.click_count >= 3 {
            self.select_all_text(cx);
            return;
        }
        if ev.click_count == 2 {
            // Which side of the nearest caret position the pointer is on picks between two
            // words that touch.
            let after = self
                .cache
                .borrow()
                .get(&self.id)
                .is_some_and(|l| ev.position.x > l.position_for(i).x);
            match word_holding(&self.text, i, after) {
                Some(r) => self.select_range(r, cx),
                None => self.select_all_text(cx),
            }
            return;
        }
        self.selecting = true;
        if ev.modifiers.shift {
            self.select_to(i, cx)
        } else {
            self.move_to(i, cx)
        }
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            let i = self.index_for(ev.position);
            self.select_to(i, cx);
        }
    }

    fn on_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    // utf16 helpers
    fn to16(&self, o: usize) -> usize {
        to16(&self.text, o)
    }
    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        self.to16(r.start)..self.to16(r.end)
    }
    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        range8(&self.text, r)
    }
    fn marked8(&self) -> Option<Range<usize>> {
        live_marked(&self.text, self.marked.clone())
    }
}

// What an input method's calls do to a field's text, apart from the field so tests drive them without a
// window. Every offset from outside is clamped first: a slice past the end panics inside the window
// procedure, which can't unwind, and the app is gone (#505).

pub(crate) fn to16(s: &str, o: usize) -> usize {
    s[..s.floor_char_boundary(o)].encode_utf16().count()
}

pub(crate) fn from16(s: &str, o16: usize) -> usize {
    let mut n = 0;
    for (i, ch) in s.char_indices() {
        if n >= o16 {
            return i;
        }
        n += ch.len_utf16();
    }
    s.len()
}

fn range8(s: &str, r: &Range<usize>) -> Range<usize> {
    let e = from16(s, r.end);
    from16(s, r.start).min(e)..e
}

/// The composition still in the text: a stale one (the text changed under it) reads as none.
pub(crate) fn live_marked(s: &str, marked: Option<Range<usize>>) -> Option<Range<usize>> {
    marked.filter(|r| clamp_range(s, r.clone()) == *r)
}

/// What of `s` a field lets in over `range` of `text`: line breaks as the field takes them,
/// only ASCII digits in a number field, and no more than `max_len` characters in all. Typing,
/// pasting and an input method's composition all pass through it (A12-06).
pub(crate) fn admit(
    text: &str,
    range: &Range<usize>,
    s: &str,
    multiline: bool,
    digits: bool,
    max_len: Option<usize>,
) -> String {
    let range = clamp_range(text, range.clone());
    // A lone line break in a single-line field adds nothing: it is the text
    // tail of a Return the field already handled as its own press (a failed
    // save keeps the field and its words; a stray space would join them).
    if !multiline && (s == "\n" || s == "\r" || s == "\r\n") {
        return String::new();
    }
    let mut s = if multiline {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s.replace(['\n', '\r'], " ")
    };
    if digits {
        s.retain(|c| c.is_ascii_digit());
    }
    if let Some(max) = max_len {
        let kept = text.chars().count() - text[range].chars().count();
        let room = max.saturating_sub(kept);
        if let Some((cut, _)) = s.char_indices().nth(room) {
            s.truncate(cut);
        }
    }
    s
}

/// What a composition replaces: `range16` (UTF-16, the platform's), or the composition so far, or the selection.
fn compose_range(
    s: &str,
    sel: &Range<usize>,
    marked: Option<Range<usize>>,
    range16: Option<Range<usize>>,
) -> Range<usize> {
    clamp_range(
        s,
        range16
            .map(|r| range8(s, &r))
            .or(live_marked(s, marked))
            .unwrap_or(sel.clone()),
    )
}

/// `replace_and_mark_text_in_range`: `s` in place of `compose_range`, the composition from now on;
/// the new selection (`new_sel16` within `s`, else after it) and composition.
fn compose(
    text: &mut String,
    sel: &Range<usize>,
    marked: Option<Range<usize>>,
    range16: Option<Range<usize>>,
    s: &str,
    new_sel16: Option<Range<usize>>,
) -> (Range<usize>, Option<Range<usize>>) {
    let r = compose_range(text, sel, marked, range16);
    text.replace_range(r.clone(), s);
    let marked = (!s.is_empty()).then(|| r.start..r.start + s.len());
    let end = r.start + s.len();
    let sel = new_sel16
        .map(|ns| {
            let base = to16(text, r.start);
            range8(text, &(base + ns.start..base + ns.end))
        })
        .unwrap_or(end..end);
    (sel, marked)
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(&range);
        actual.replace(self.range16(&r));
        // The platform (and its suggestions cache) only ever reads dots.
        if self.masked {
            return Some("\u{2022}".repeat(self.text[r].chars().count()));
        }
        Some(self.text[r].to_string())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        if self.masked {
            return Some(self.text.chars().count());
        }
        Some(self.text.encode_utf16().count())
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        // A one-line field asks for an action key: a phone keyboard's plain Enter only sends a
        // newline, which the field drops, so Enter did nothing.
        let input_action = if self.multiline {
            TextInputAction::Unspecified
        } else {
            TextInputAction::Done
        };
        let configuration = TextInputConfiguration {
            input_action,
            digits: self.digits,
            ..Default::default()
        };
        if self.masked {
            // No autocorrect, no learned suggestions, no capitals: a secret
            // is none of prose's business (and never reaches a suggestion log).
            TextInputConfiguration {
                autocorrect: false,
                suggestions: false,
                // the handler reads this field as dots, so the Android IME bridge must not
                // take that reading for an edit of its own and push the dots back
                secret: true,
                ..configuration
            }
        } else if self.suggestions {
            TextInputConfiguration {
                autocorrect: true,
                suggestions: true,
                autocapitalize: Autocapitalize::Sentences,
                ..configuration
            }
        } else {
            configuration
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range16(&self.sel),
            reversed: self.reversed,
        })
    }

    /// The keyboard moved the caret or chose text: `start` is the anchor, `end` the caret.
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = from16(&self.text, range.start);
        let caret = from16(&self.text, range.end);
        let sel = anchor.min(caret)..anchor.max(caret);
        let reversed = caret < anchor;
        // A platform that echoes a selection names its ends low to high (web, iOS): the same
        // ends again keep the caret where it was. Only a caret named before its anchor turns a
        // selection round.
        if sel == self.sel && (!reversed || self.reversed) {
            return;
        }
        self.history.typing_at = None;
        self.sel = sel;
        self.reversed = reversed;
        cx.notify();
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked8().map(|r| self.range16(&r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A whole-string commit into an empty masked field is how the
        // phone keyboards paste: same hook as the Paste action.
        if self.masked
            && self.text.is_empty()
            && s.chars().count() >= 8
            && let Some(hook) = self.on_masked_paste.clone()
            && hook(self, s.to_owned(), cx)
        {
            return;
        }
        self.pointer_hidden = true;
        let r = compose_range(&self.text, &self.sel, self.marked.clone(), range);
        // a composition ends: its step began with it
        let edit = if self.marked.take().is_some() {
            Edit::Composed
        } else {
            Edit::Typed
        };
        self.replace_as(r, s, edit, cx);
    }

    /// A paste the platform delivers itself (the web's `paste` event): the Paste action's text,
    /// the key field's hook included.
    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = item.text() else {
            return;
        };
        self.pointer_hidden = true;
        self.sel = compose_range(&self.text, &self.sel, self.marked.take(), None);
        self.paste_text(&text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        new_sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_hidden = true;
        // a composition begins: one step for all of it
        if self.marked8().is_none() {
            let r = compose_range(&self.text, &self.sel, self.marked.clone(), range.clone());
            self.remember(r.start, r.is_empty());
        }
        // the field's rules hold for a composition too: a digits field takes no letters from an
        // input method, and a capped one no more than its cap (A12-06)
        let r = compose_range(&self.text, &self.sel, self.marked.clone(), range.clone());
        let s = self.admit(&r, s);
        let (sel, marked) = compose(
            &mut self.text,
            &self.sel,
            self.marked.clone(),
            range,
            &s,
            new_sel,
        );
        (self.sel, self.marked) = (sel, marked);
        self.reversed = false;
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.range8(&range);
        let cache = self.cache.borrow();
        let l = cache.get(&self.id)?;
        let a = l.position_for(r.start);
        let b = l.position_for(r.end);
        Some(Bounds::from_corners(a, point(b.x, b.y + l.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to16(self.index_for(p)))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let mut spec = TextSpec::body();
        spec.doc_font = false;
        spec.size = self.size;
        spec.line_height = self.line_height;
        spec.color = self.ink();
        spec.wrap = self.wrap;
        spec.mono = self.mono;
        spec.font_runs = self.font_runs.clone();
        spec.font = self.font;
        spec.metrics = self.metrics;
        spec.breaks = self.breaks.clone();
        spec.shift = self.shift;
        // A masked field draws one dot per character and nothing else.
        // Ranges are real-text bytes; the dots are 3 bytes each, so a byte
        // offset maps through its char index (anything past the end clamps).
        let (display, sel_disp, caret_disp, marked_disp) = if self.masked && !self.shown {
            let display = "\u{2022}".repeat(self.text.chars().count());
            let to_disp =
                |b: usize| self.text[..b.min(self.text.len())].chars().count() * "\u{2022}".len();
            let clamp = |r: Range<usize>| to_disp(r.start)..to_disp(r.end);
            (
                display,
                clamp(self.sel.clone()),
                to_disp(self.cursor()),
                self.marked8().map(clamp),
            )
        } else {
            (
                self.text.clone(),
                self.sel.clone(),
                self.cursor(),
                self.marked8(),
            )
        };
        let el = RichTextElement {
            id: self.id,
            text: RichText::plain(display),
            spec,
            align: self.align,
            placeholder: Some(crate::settings::label(self.placeholder.clone()).into()),
            placeholder_color: Some(Theme::text_placeholder()),
            placeholder_dx: 0.,
            selection: (focused && !self.sel.is_empty()).then_some(sel_disp),
            extra_selections: vec![],
            caret: Some(caret_disp),
            extra_carets: vec![],
            caret_row_end: false,
            fit_content: false,
            marked: marked_disp,
            cache: self.cache.clone(),
            reflow: None,
            reflow_anim: None,
            travel: None,
            hidden: None,
            cache_id: None,
            paint_glyphs: true,
            place_equations: true,
            tint: Vec::new(),
            preview_glide: None,
            landing_glide: None,
            show_caret: focused && !self.hide_caret && self.sel.is_empty(),
            caret_sink: None,
            block_caret: false,
            line_select: false,
            highlight: None,
            found: vec![],
            marks: vec![],
            mark_active: None,
            mark_sink: None,
            first_line_sink: None,
            card_block_top: None,
            eq_counter: 0,
            button_edit: None,
            scroll: Some(self.scroll.clone()),
            window_rows: false,
            overdraw: gpui::px(0.),
            morph: None,
        };
        let entity = cx.entity();
        let focus = self.focus.clone();
        let pointer_hidden = self.pointer_hidden;
        div()
            .id(("text-field", self.id.0))
            .track_focus(&self.focus)
            .when(self.ends_outside, |d| {
                d.on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(TextFieldEvent::PressedOut)))
            })
            // what a screen reader is told; a masked field never says what is in it, nor how long
            // it is
            .map(|d| {
                if self.told_when_focused && !self.focus.is_focused(window) {
                    d.a11y_bare()
                } else if self.masked && !self.shown {
                    d.role(Role::PasswordInput).aria_label(
                        match (&self.name, self.text.is_empty()) {
                            (Some(name), true) => name.clone(),
                            (Some(name), false) => format!("{name}, entered").into(),
                            (None, true) => self.placeholder.clone(),
                            (None, false) => SharedString::from("Key entered"),
                        },
                    )
                } else {
                    let name = self.name.as_ref().unwrap_or(&self.placeholder);
                    d.role(Role::TextInput)
                        .when(!name.is_empty(), |d| d.aria_label(name.clone()))
                        .aria_value(self.text.clone())
                }
            })
            .key_context("TextField")
            .cursor(CursorStyle::IBeam)
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::shift_submit))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::shift_tab))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
            .text_color(self.ink())
            .map(|d| {
                if !self.ellipsis || focused || self.text.is_empty() {
                    return d.child(el);
                }
                d.child(
                    div()
                        .debug_selector(|| "field-shortened".into())
                        .truncate()
                        .text_size(px(self.size))
                        .line_height(px(self.line_height))
                        .child(self.text.clone()),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        if focus.is_focused(window) {
                            crate::design::focus::report_field(&focus, bounds);
                        }
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        if pointer_hidden {
                            crate::devtools::hide_cursor(cx);
                            let e = entity.clone();
                            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    e.update(cx, |f, cx| {
                                        f.pointer_hidden = false;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    // (`test` here is GPUI's, through the glob)
    use super::*;

    /// A12-06: an input method's composition keeps a field's rules, as typing does: no letters
    /// in a digits field, nothing past the cap, no line break in a single-line field.
    #[core::prelude::v1::test]
    fn a_composition_keeps_the_fields_rules() {
        assert_eq!(admit("12", &(2..2), "a3b4", false, true, None), "34");
        assert_eq!(admit("12", &(2..2), "345", false, true, Some(3)), "3");
        // replacing a selection frees its room
        assert_eq!(admit("123", &(1..3), "456", false, true, Some(3)), "45");
        assert_eq!(admit("", &(0..0), "a\nb", false, false, None), "a b");
        assert_eq!(admit("", &(0..0), "a\r\nb", true, false, None), "a\nb");
        // a stale range from the platform is clamped, never sliced past the end
        assert_eq!(admit("ab", &(5..9), "c", false, false, Some(3)), "c");
        // the composition stores what was let in, and marks exactly that
        let mut text = String::from("12");
        let s = admit(&text, &(2..2), "x9", false, true, Some(3));
        let (sel, marked) = compose(&mut text, &(2..2), None, None, &s, None);
        assert_eq!(text, "129");
        assert_eq!(marked, Some(2..3));
        assert_eq!(sel, 3..3);
    }

    fn at(text: &str) -> Snapshot {
        Snapshot {
            text: text.into(),
            sel: text.len()..text.len(),
            reversed: false,
        }
    }

    /// Typing is one step until the caret moves or something else changes the text; undo and redo
    /// go back and forth through the steps; a new step drops what was undone.
    #[core::prelude::v1::test]
    fn typing_joins_one_step() {
        let mut h = History::default();
        // 「三体」 typed over with 「改过」, then 「了」 typed on: one step, back to 「三体」
        h.remember(at("三体"), 0, false);
        h.typing_at = Some(6);
        h.remember(at("改过"), 6, true);
        h.typing_at = Some(9);
        assert_eq!(h.undo.len(), 1);
        // the caret moved, then typed: a step of its own
        h.typing_at = None;
        h.remember(at("改过了"), 3, true);
        assert_eq!(h.undo.len(), 2);
        assert_eq!(h.step(true, at("改x过了")), Some(at("改过了")));
        assert_eq!(h.step(true, at("改过了")), Some(at("三体")));
        assert_eq!(h.step(true, at("三体")), None);
        assert_eq!(h.step(false, at("三体")), Some(at("改过了")));
        // a new step: the redo is gone
        h.remember(at("改过了"), 0, false);
        assert_eq!(h.step(false, at("")), None);
    }

    /// #505: 「xia」 composing, the field emptied under it (⌘X, Backspace…), then the input method
    /// composes again with the old range still marked: no slice past the end.
    #[core::prelude::v1::test]
    fn composing_after_the_text_is_emptied() {
        let (mut text, mut sel, mut marked) = (String::new(), 0..0, None);
        for n in 1..=3 {
            (sel, marked) = compose(&mut text, &sel, marked, None, &"xia"[..n], Some(n..n));
        }
        assert_eq!(
            (text.as_str(), &sel, &marked),
            ("xia", &(3..3), &Some(0..3))
        );
        // emptied, the composition left behind (what a key's edit did before the fix)
        text.clear();
        sel = 0..0;
        assert_eq!(live_marked(&text, marked.clone()), None);
        (sel, marked) = compose(&mut text, &sel, marked, None, "x", Some(1..1));
        assert_eq!((text.as_str(), &sel, &marked), ("x", &(1..1), &Some(0..1)));
        // offsets past the end, backwards, or inside a character, from the platform
        let back = |a, b| Range { start: a, end: b };
        let mut t = "中文".to_string();
        (sel, marked) = compose(
            &mut t,
            &(0..0),
            Some(2..9),
            Some(back(5, 1)),
            "x",
            Some(back(7, 3)),
        );
        assert_eq!(
            (t.as_str(), sel.start <= sel.end, sel.end <= t.len()),
            ("中x文", true, true)
        );
        assert!(marked.is_some_and(|m| t.is_char_boundary(m.start) && t.is_char_boundary(m.end)));
        assert_eq!(compose_range("中文", &(9..9), Some(1..4), None), 6..6);
        assert_eq!(
            (
                to16("中文", 4),
                from16("中文", 9),
                range8("中文", &back(9, 1))
            ),
            (1, 6, 3..3)
        );
        assert_eq!(clamp_range("", 1..2), 0..0);
    }
}

// Apart from `tests`: its glob brings in GPUI's `test`, which `#[gpui::test]` would loop on.
#[cfg(test)]
mod undo_tests {
    use super::{TextField, bind_keys};
    use gpui::{ClipboardItem, EntityInputHandler, TextInputAction, point, px};

    /// The words change elsewhere while they are typed in: the caret goes with them, undo takes
    /// out only what was typed here, and a step the change met is gone with those behind it.
    #[gpui::test]
    fn words_changed_elsewhere_keep_the_caret_and_the_own_steps(cx: &mut gpui::TestAppContext) {
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
        field.update_in(cx, |f, window, cx| {
            f.set_text("a dog ran", cx);
            f.replace_text_in_range(None, "!", window, cx);
            f.follow_text("a small dog ran!", cx);
            assert_eq!(f.sel, 16..16);
            assert_eq!(
                f.history.undo.last().map(|s| s.text.as_str()),
                Some("a small dog ran")
            );
            f.follow_text("another", cx);
            assert!(f.history.undo.is_empty());
        });
    }

    #[gpui::test]
    fn a_double_click_in_a_field_takes_the_chinese_word_under_it(cx: &mut gpui::TestAppContext) {
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
        // 喜欢|写作
        field.update(cx, |f, cx| f.set_text("喜欢写作", cx));
        cx.run_until_parked();
        for (offset, word) in [(0, "喜欢"), (3, "喜欢"), (6, "写作"), (9, "写作")] {
            for across in [0.25, 0.75] {
                let at = field.read_with(cx, |f, _| {
                    let cache = f.cache.borrow();
                    let line = cache.get(&f.id).expect("the field is drawn");
                    let (a, b) = (line.position_for(offset), line.position_for(offset + 3));
                    point(a.x + (b.x - a.x) * across, a.y + px(6.))
                });
                cx.simulate_event(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: at,
                    modifiers: gpui::Modifiers::none(),
                    click_count: 2,
                    first_mouse: false,
                });
                cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
                let chosen = field.read_with(cx, |f, _| f.text[f.sel.clone()].to_string());
                assert_eq!(chosen, word, "byte {offset} at {across} of it");
            }
        }
    }

    /// A one-line field asks the keyboard for an action key, so Enter submits it on a phone; a
    /// field of lines keeps the newline key. A masked one also says it reads as dots.
    #[gpui::test]
    fn a_field_declares_its_enter_key_and_whether_it_is_secret(cx: &mut gpui::TestAppContext) {
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
        for (multiline, masked, action) in [
            (false, false, TextInputAction::Done),
            (false, true, TextInputAction::Done),
            (true, false, TextInputAction::Unspecified),
        ] {
            let configuration = field.update_in(cx, |f, window, cx| {
                (f.multiline, f.masked) = (multiline, masked);
                f.text_input_configuration(window, cx)
            });
            assert_eq!(configuration.input_action, action, "multiline {multiline}");
            assert_eq!(configuration.secret, masked);
        }
    }

    /// The key field takes the platform's own paste (the web's) as it takes ⌘V: the hook that
    /// saves the key hears it, whatever the field held.
    #[gpui::test]
    fn the_platforms_paste_reaches_the_key_hook(cx: &mut gpui::TestAppContext) {
        let _leaks = crate::leak_check::watch(&["sk-pasted-1"]);
        let got = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
        let seen = got.clone();
        field.update_in(cx, |f, window, cx| {
            f.masked = true;
            f.set_text("typed", cx);
            f.on_masked_paste = Some(std::rc::Rc::new(move |_, key, _| {
                seen.borrow_mut().push(key);
                true
            }));
            let item = ClipboardItem::new_string("sk-pasted-1".into());
            EntityInputHandler::paste(f, item, window, cx);
        });
        assert_eq!(*got.borrow(), ["sk-pasted-1"]);
    }

    /// A secret field that shows its text is a secret still: the keyboard learns
    /// nothing of it, and it is not copied or cut.
    #[gpui::test]
    fn a_shown_secret_is_still_a_secret(cx: &mut gpui::TestAppContext) {
        let _leaks = crate::leak_check::watch(&["made-up-secret-7"]);
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        field.update_in(cx, |f, window, cx| {
            f.masked = true;
            f.shown = true;
            f.set_text("made-up-secret-7", cx);
            f.sel = 0..f.text.len();
            f.copy(&super::Copy, window, cx);
            f.cut(&super::Cut, window, cx);
            assert!(f.text_input_configuration(window, cx).secret);
            assert_eq!(f.text, "made-up-secret-7");
        });
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("before"));
    }

    /// Undo after typing over a selection and pasting, by real key presses: the paste is one
    /// step, the typed words are one, and Redo goes back the same way. A cut is its own too, and
    /// so is a paste the platform hands to the field itself (the web's).
    #[gpui::test]
    fn a_paste_and_a_cut_are_undo_steps_of_their_own(cx: &mut gpui::TestAppContext) {
        cx.update(bind_keys);
        for multiline in [false, true] {
            let (field, cx) = cx.add_window_view(|_, cx| TextField::new("", cx));
            let text =
                |cx: &mut gpui::VisualTestContext| field.read_with(cx, |f, _| f.text.clone());
            field.update_in(cx, |f, window, cx| {
                f.multiline = multiline;
                f.set_text("old words", cx);
                window.focus(&f.focus, cx);
            });
            cx.run_until_parked();
            cx.write_to_clipboard(ClipboardItem::new_string(" gamma".into()));
            cx.simulate_keystrokes("cmd-a");
            cx.simulate_input("alpha beta");
            cx.simulate_keystrokes("cmd-v");
            assert_eq!(text(cx), "alpha beta gamma");
            // typing after a paste is a new step
            cx.simulate_input("!?");
            for expected in ["alpha beta gamma", "alpha beta", "old words"] {
                cx.simulate_keystrokes("cmd-z");
                assert_eq!(text(cx), expected, "undo, multiline {multiline}");
            }
            for expected in ["alpha beta", "alpha beta gamma", "alpha beta gamma!?"] {
                cx.simulate_keystrokes("cmd-shift-z");
                assert_eq!(text(cx), expected, "redo, multiline {multiline}");
            }
            // a cut after typing: the cut comes back alone
            cx.simulate_keystrokes("cmd-a");
            cx.simulate_input("xy");
            cx.simulate_keystrokes("cmd-a cmd-x");
            assert_eq!(text(cx), "");
            cx.simulate_keystrokes("cmd-z");
            assert_eq!(text(cx), "xy", "the cut alone, multiline {multiline}");
            // the platform's own paste
            field.update_in(cx, |f, window, cx| {
                f.set_text("", cx);
                window.focus(&f.focus, cx);
            });
            cx.simulate_input("ab");
            field.update_in(cx, |f, window, cx| {
                let item = ClipboardItem::new_string("cd".into());
                EntityInputHandler::paste(f, item, window, cx);
            });
            cx.simulate_input("ef");
            for expected in ["abcd", "ab", ""] {
                cx.simulate_keystrokes("cmd-z");
                assert_eq!(
                    text(cx),
                    expected,
                    "the platform's paste, multiline {multiline}"
                );
            }
        }
    }
}
