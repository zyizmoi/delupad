//! An input method's calls as ordered operations, applied one at a time to the focused
//! [`InputHandler`]: what Android's `InputConnection` asks of an editor, in the order it asks.
//! The meaning of each call follows `BaseInputConnection`:
//! <https://developer.android.com/reference/android/view/inputmethod/InputConnection>
//!
//! Offsets are UTF-16 units in the focused field's own text.

use std::{fmt, ops::Range};

use crate::{App, FocusId, InputHandler, Window};

/// One call of an input method.
///
/// `new_cursor` is Android's `newCursorPosition`: above zero it counts from the end of the new
/// text (1 is right after it), else from its start.
#[derive(Clone, PartialEq, Eq)]
pub enum ImeOp {
    /// `commitText`: replaces the composing text, else the selection.
    CommitText {
        /// The text to put in.
        text: String,
        /// Where the caret goes.
        new_cursor: i32,
    },
    /// `setComposingText`: the same, and the new text stays marked as composing.
    SetComposingText {
        /// The text being composed.
        text: String,
        /// Where the caret goes.
        new_cursor: i32,
    },
    /// `setComposingRegion`: marks text already there. It never rewrites it.
    SetComposingRegion {
        /// One end of the region.
        start: usize,
        /// The other end.
        end: usize,
    },
    /// `finishComposingText`.
    FinishComposing,
    /// `setSelection`: `start` is the anchor, `end` the caret.
    SetSelection {
        /// The anchor.
        start: usize,
        /// The caret.
        end: usize,
    },
    /// `deleteSurroundingText`: around the selection and the composing region, never in them.
    DeleteSurrounding {
        /// UTF-16 units before.
        before: usize,
        /// UTF-16 units after.
        after: usize,
    },
    /// `deleteSurroundingTextInCodePoints`.
    DeleteSurroundingCodePoints {
        /// Code points before.
        before: usize,
        /// Code points after.
        after: usize,
    },
    /// `replaceText` (Android 14).
    ReplaceText {
        /// Start of what is replaced.
        start: usize,
        /// End of what is replaced.
        end: usize,
        /// The text to put in.
        text: String,
        /// Where the caret goes.
        new_cursor: i32,
    },
}

impl ImeOp {
    /// Whether the call names places in the text: only right on the text it was made for. The
    /// others act at the caret.
    fn names_places(&self) -> bool {
        matches!(
            self,
            Self::SetComposingRegion { .. } | Self::SetSelection { .. } | Self::ReplaceText { .. }
        )
    }
}

/// Lengths only: what is typed never reaches a log.
impl fmt::Debug for ImeOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CommitText { text, new_cursor } => {
                write!(f, "CommitText({} units, {new_cursor})", len16(text))
            }
            Self::SetComposingText { text, new_cursor } => {
                write!(f, "SetComposingText({} units, {new_cursor})", len16(text))
            }
            Self::SetComposingRegion { start, end } => {
                write!(f, "SetComposingRegion({start}, {end})")
            }
            Self::FinishComposing => f.write_str("FinishComposing"),
            Self::SetSelection { start, end } => write!(f, "SetSelection({start}, {end})"),
            Self::DeleteSurrounding { before, after } => {
                write!(f, "DeleteSurrounding({before}, {after})")
            }
            Self::DeleteSurroundingCodePoints { before, after } => {
                write!(f, "DeleteSurroundingCodePoints({before}, {after})")
            }
            Self::ReplaceText {
                start,
                end,
                text,
                new_cursor,
            } => write!(
                f,
                "ReplaceText({start}, {end}, {} units, {new_cursor})",
                len16(text)
            ),
        }
    }
}

/// What is left for the platform to do after an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImeOutcome {
    /// Nothing.
    Applied,
    /// A delete reached back past the start of the field: send a Backspace key, which joins
    /// blocks where the field has them.
    Backspace,
    /// Nothing: the call was made for a text the caret has left, and changed nothing.
    Dropped,
}

/// The text the caret is in: the focused element and, where that holds several (a note's
/// lines), which of them.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Place {
    focus: Option<FocusId>,
    text: Option<u64>,
}

/// What an input method holds between calls that the field does not: the composing region, and
/// which text its calls are for.
///
/// The keyboard is on the other side of a queue. It knows one text, by a number, and learns only
/// later that the caret has gone to another. A call names the number it was made for, so an edit
/// meant for one line never lands in another.
#[derive(Default)]
pub struct ImeSession {
    composing: Option<Range<usize>>,
    /// The field's text after the last call: a composing region says nothing about other text.
    seen: Option<String>,
    place: Place,
    /// The number of `place`; it goes up when the caret comes to another text.
    number: i32,
    /// The first number whose calls still count. The keyboard's own Return takes the caret to a
    /// new line, and what it types before it hears of that belongs there.
    oldest: i32,
}

/// Lengths only, as for [`ImeOp`].
impl fmt::Debug for ImeSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImeSession")
            .field("composing", &self.composing)
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}

impl ImeSession {
    /// The composing region, if there is one.
    pub fn composing(&self) -> Option<Range<usize>> {
        self.composing.clone()
    }

    /// Forgets the composing region: the keyboard was restarted or another field has the keys.
    pub fn reset(&mut self) {
        self.composing = None;
        self.seen = None;
    }

    /// The number the keyboard is to know the text at the caret by, as of the last look.
    pub fn number(&self) -> i32 {
        self.number
    }

    /// The focused element, as of the last look.
    pub fn focus(&self) -> Option<FocusId> {
        self.place.focus
    }

    /// Looks where the caret is. `by_keyboard`: what happened since the last look was the
    /// keyboard's own doing.
    ///
    /// A caret in no text (a chosen picture, whole lines chosen) leaves the number as it is.
    pub fn look(
        &mut self,
        handler: &mut dyn InputHandler,
        focus: Option<FocusId>,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text = handler.text_at_caret(window, cx);
        let refocused = focus.is_some() && self.place.focus != focus;
        if !refocused && (text.is_none() || text == self.place.text) {
            return;
        }
        self.place = Place {
            focus: focus.or(self.place.focus),
            text,
        };
        self.number += 1;
        if by_keyboard && !refocused {
            return;
        }
        self.oldest = self.number;
        let composing = self.composing.is_some();
        self.reset();
        if composing && handler.marked_text_range(window, cx).is_some() {
            handler.unmark_text(window, cx);
        }
    }

    /// Whether a call made for the text numbered `made_for` still counts; `names_places` for one
    /// that names places in it. 0 is a call from before the keyboard was told of any text, or a
    /// key of an attached keyboard, which is for whatever has the keys.
    pub fn takes(&self, made_for: i32, names_places: bool) -> bool {
        made_for == 0
            || made_for == self.number
            || (!names_places && (self.oldest..self.number).contains(&made_for))
    }

    /// Applies one call made for the text numbered `made_for`, or drops it if the caret has left
    /// that text. As Chromium does, where another element is another input session
    /// (<https://chromium.googlesource.com/chromium/src/+/refs/heads/main/content/public/android/java/src/org/chromium/content/browser/input/ImeAdapterImpl.java>).
    pub fn apply_for(
        &mut self,
        handler: &mut dyn InputHandler,
        focus: Option<FocusId>,
        made_for: i32,
        op: ImeOp,
        window: &mut Window,
        cx: &mut App,
    ) -> ImeOutcome {
        self.look(handler, focus, false, window, cx);
        if !self.takes(made_for, op.names_places()) {
            return ImeOutcome::Dropped;
        }
        let outcome = self.apply(handler, op, window, cx);
        self.look(handler, focus, true, window, cx);
        outcome
    }

    /// Applies one call to the focused field.
    pub fn apply(
        &mut self,
        handler: &mut dyn InputHandler,
        op: ImeOp,
        window: &mut Window,
        cx: &mut App,
    ) -> ImeOutcome {
        let mut field = Field {
            handler,
            window,
            cx,
        };
        let outcome = match field.selection() {
            Some(selection) => {
                // The app changed the text (sync, undo): the region now names something else.
                if self.seen.take().is_some_and(|seen| seen != field.text()) {
                    self.composing = None;
                    if field.marked().is_some() {
                        field.handler.unmark_text(field.window, field.cx);
                    }
                }
                self.apply_at(&mut field, selection, op)
            }
            None => self.apply_without_caret(&mut field, op),
        };
        self.seen = field.selection().map(|_| field.text());
        outcome
    }

    /// A caret that is in no text (on a picture or a divider): what is typed goes where the
    /// field puts typing, and a delete is the Backspace key.
    fn apply_without_caret(&mut self, field: &mut Field<'_>, op: ImeOp) -> ImeOutcome {
        self.composing = None;
        match op {
            ImeOp::CommitText { text, .. } => {
                field
                    .handler
                    .replace_text_in_range(None, &text, field.window, field.cx);
            }
            ImeOp::SetComposingText { text, .. } => {
                let len = len16(&text);
                field.handler.replace_and_mark_text_in_range(
                    None,
                    &text,
                    Some(len..len),
                    field.window,
                    field.cx,
                );
                self.composing = field.marked();
            }
            ImeOp::DeleteSurrounding { before, .. }
            | ImeOp::DeleteSurroundingCodePoints { before, .. }
                if before > 0 =>
            {
                return ImeOutcome::Backspace;
            }
            _ => {}
        }
        ImeOutcome::Applied
    }

    fn apply_at(
        &mut self,
        field: &mut Field<'_>,
        selection: Range<usize>,
        op: ImeOp,
    ) -> ImeOutcome {
        match op {
            ImeOp::CommitText { text, new_cursor } => {
                let target = self.target(field, &selection);
                self.composing = None;
                field.replace(target, &text, new_cursor);
            }
            ImeOp::SetComposingText { text, new_cursor } => {
                let target = self.target(field, &selection);
                field.select_unless_marked(&target);
                let len = len16(&text);
                field.handler.replace_and_mark_text_in_range(
                    Some(target.clone()),
                    &text,
                    Some(len..len),
                    field.window,
                    field.cx,
                );
                self.composing = field.marked();
                field.place_cursor(target.start, len, new_cursor);
            }
            ImeOp::SetComposingRegion { start, end } => {
                let units = field.len();
                let region = start.min(end).min(units)..start.max(end).min(units);
                if field.marked().is_some_and(|marked| marked != region) {
                    field.handler.unmark_text(field.window, field.cx);
                }
                self.composing = (!region.is_empty()).then_some(region);
            }
            ImeOp::FinishComposing => {
                self.composing = None;
                if field.marked().is_some() {
                    field.handler.unmark_text(field.window, field.cx);
                }
            }
            ImeOp::SetSelection { start, end } => {
                let units = field.len();
                let (start, end) = (start.min(units), end.min(units));
                // A field takes the same ends low to high as an echo, so turning a selection
                // round to read forward goes through the caret.
                if start < end && selection == (end..start) {
                    field.select(end..end);
                }
                field.select(start..end);
            }
            ImeOp::DeleteSurrounding { before, after } => {
                return self.delete_surrounding(field, selection, before, after);
            }
            ImeOp::DeleteSurroundingCodePoints { before, after } => {
                let text = field.text();
                let keep = self.kept(field, &selection);
                let mut units = 0;
                let mut head = 0;
                let mut tail = 0;
                let mut tail_points = 0;
                for c in text.chars() {
                    if units >= keep.end && tail_points < after {
                        tail += c.len_utf16();
                        tail_points += 1;
                    }
                    units += c.len_utf16();
                    if units <= keep.start {
                        head += 1;
                    }
                }
                let skip = head - head.min(before);
                let mut before_units: usize = text
                    .chars()
                    .take(head)
                    .skip(skip)
                    .map(char::len_utf16)
                    .sum();
                // More asked for than there is: let the units count say so.
                if before > head {
                    before_units += 1;
                }
                return self.delete_surrounding(field, selection, before_units, tail);
            }
            ImeOp::ReplaceText {
                start,
                end,
                text,
                new_cursor,
            } => {
                let units = field.len();
                self.composing = None;
                field.replace(
                    start.min(end).min(units)..start.max(end).min(units),
                    &text,
                    new_cursor,
                );
                if field.marked().is_some() {
                    field.handler.unmark_text(field.window, field.cx);
                }
            }
        }
        ImeOutcome::Applied
    }

    /// What a commit replaces: the composing text, else the selection.
    fn target(&self, field: &mut Field<'_>, selection: &Range<usize>) -> Range<usize> {
        let units = field.len();
        self.composing
            .clone()
            .filter(|r| r.end <= units)
            .or_else(|| field.marked())
            .unwrap_or_else(|| ordered(selection))
    }

    /// What a delete around the caret leaves alone: the selection and the composing region.
    fn kept(&self, field: &mut Field<'_>, selection: &Range<usize>) -> Range<usize> {
        let units = field.len();
        let selection = ordered(selection);
        match self.composing.clone().or_else(|| field.marked()) {
            Some(c) if c.end <= units => {
                selection.start.min(c.start)..selection.end.max(c.end)
            }
            _ => selection,
        }
    }

    fn delete_surrounding(
        &mut self,
        field: &mut Field<'_>,
        selection: Range<usize>,
        before: usize,
        after: usize,
    ) -> ImeOutcome {
        if before > 0
            && selection.is_empty()
            && field.handler.backspace_is_a_command(field.window, field.cx)
        {
            return ImeOutcome::Backspace;
        }
        let units = field.len();
        let keep = self.kept(field, &selection);
        let tail = keep.end..keep.end.saturating_add(after).min(units);
        if !tail.is_empty() {
            field.replace(tail, "", 1);
        }
        let head = keep.start.saturating_sub(before)..keep.start;
        let cut = head.len();
        if !head.is_empty() {
            field.replace(head, "", 1);
        }
        let back = |at: usize| at.saturating_sub(cut);
        self.composing = self
            .composing
            .take()
            .map(|c| back(c.start)..back(c.end));
        field.select(back(selection.start)..back(selection.end));
        if before > 0 && cut == 0 && selection == (0..0) && self.composing.is_none() {
            ImeOutcome::Backspace
        } else {
            ImeOutcome::Applied
        }
    }
}

/// The focused field, with what it takes to call it.
struct Field<'a> {
    handler: &'a mut dyn InputHandler,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Field<'_> {
    /// Anchor to caret: `start` is past `end` when the caret is before the anchor.
    fn selection(&mut self) -> Option<Range<usize>> {
        let s = self
            .handler
            .selected_text_range(true, self.window, self.cx)?;
        Some(if s.reversed {
            s.range.end..s.range.start
        } else {
            s.range
        })
    }

    fn marked(&mut self) -> Option<Range<usize>> {
        self.handler.marked_text_range(self.window, self.cx)
    }

    fn text(&mut self) -> String {
        let mut adjusted = None;
        self.handler
            .text_for_range(0..usize::MAX, &mut adjusted, self.window, self.cx)
            .unwrap_or_default()
    }

    fn len(&mut self) -> usize {
        len16(&self.text())
    }

    fn select(&mut self, range: Range<usize>) {
        self.handler
            .set_selected_text_range(range, self.window, self.cx);
    }

    /// Selects `target` first where the selection is elsewhere: a Return acts at the field's
    /// own selection, whatever range it is given.
    fn select_if_not(&mut self, target: &Range<usize>) {
        if self.selection().map(|s| ordered(&s)).as_ref() != Some(target) {
            self.select(target.clone());
        }
    }

    /// The same, except for text the field itself has marked: it takes that range as it is, and
    /// moving the selection there would end the undo step the composed letters share.
    fn select_unless_marked(&mut self, target: &Range<usize>) {
        if self.marked().as_ref() != Some(target) {
            self.select_if_not(target);
        }
    }

    fn replace(&mut self, target: Range<usize>, text: &str, new_cursor: i32) {
        if matches!(text, "\n" | "\r" | "\r\n") {
            self.select_if_not(&target);
        } else {
            self.select_unless_marked(&target);
        }
        if !(text.is_empty() && target.is_empty()) {
            self.handler.replace_text_in_range(
                Some(target.clone()),
                text,
                self.window,
                self.cx,
            );
        }
        self.place_cursor(target.start, len16(text), new_cursor);
    }

    /// Moves the caret for any `new_cursor` but 1, where the field has it already (and may have
    /// rewritten the text, a smart quote say).
    fn place_cursor(&mut self, start: usize, len: usize, new_cursor: i32) {
        if new_cursor == 1 {
            return;
        }
        let shift = new_cursor.unsigned_abs() as usize;
        let at = if new_cursor > 0 {
            start.saturating_add(len).saturating_add(shift - 1)
        } else {
            start.saturating_sub(shift)
        };
        let at = at.min(self.len());
        self.select(at..at);
    }
}

fn ordered(range: &Range<usize>) -> Range<usize> {
    range.start.min(range.end)..range.start.max(range.end)
}

fn len16(text: &str) -> usize {
    text.encode_utf16().count()
}
