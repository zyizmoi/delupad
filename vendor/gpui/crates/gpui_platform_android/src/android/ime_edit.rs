//! Pure helpers of the Android IME bridge (delu): the edit a `TextInputState`
//! delivery makes, in UTF-16 units. No Android or GPUI types, so the tests here
//! build and run on the host:
//! `rustc --edition 2024 --test ime_edit.rs -o target/ime-host/ime_edit && target/ime-host/ime_edit`.
//! window.rs drives them from `dispatch_text_event`.

use std::ops::Range;

/// delu android-ime-compose-mark: the `replace_and_mark_text_in_range` call for a
/// composing delivery, or `None` to fall back to a plain replace. The replacement
/// is the whole compose span of `new_text` (UTF-16 units, like every range here);
/// the range it replaces in the handler's (previous) text is the previous compose
/// span, or the diff when composition is just starting. Handlers with a live
/// marked range replace that range and ignore the argument, so the span only
/// matters on the first composing keystroke. The diff must land inside the new
/// span: a change that also touches text outside it goes out plain, because
/// marking it would drop the outside edit.
pub(crate) fn compose_replacement(
    new_text: &str,
    prev_text_len: usize,
    prev_compose: &Option<Range<usize>>,
    new_compose: &Range<usize>,
    diff_range: &Range<usize>,
    inserted_end: usize,
    selection_start: usize,
) -> Option<(Range<usize>, String, Range<usize>)> {
    if new_compose.start > diff_range.start
        || inserted_end > new_compose.end
        || new_compose.start >= new_compose.end
        || new_compose.end > utf16_len(new_text)
    {
        return None;
    }
    let composed_utf16: Vec<u16> = new_text
        .encode_utf16()
        .skip(new_compose.start)
        .take(new_compose.end - new_compose.start)
        .collect();
    // A span that splits a surrogate pair is not a replacement anyone can apply.
    let composed = String::from_utf16(&composed_utf16).ok()?;
    let composed_len = composed_utf16.len();
    let sel = if (new_compose.start..=new_compose.end).contains(&selection_start) {
        selection_start - new_compose.start
    } else {
        composed_len
    };
    let old_range = prev_compose
        .clone()
        .filter(|r| r.start <= r.end && r.end <= prev_text_len)
        .unwrap_or_else(|| diff_range.clone());
    Some((old_range, composed, sel..sel))
}

/// delu android-ime-compose-mark: the inferred composing replacement for a
/// commit-per-letter delivery (see the call site). Returns the same triple as
/// [`compose_replacement`]: the word-so-far span in the previous text, the
/// whole word in the new text, and the caret at its end (UTF-16 units).
pub(crate) fn inferred_replacement(
    new_text: &str,
    diff_range: &Range<usize>,
    inserted: &str,
    inserted_end: usize,
    selection_start: usize,
    selection_end: usize,
) -> Option<(Range<usize>, String, Range<usize>)> {
    let word_char = |c: char| c.is_alphanumeric() || c == '\'';
    if diff_range.start != diff_range.end
        || inserted.is_empty()
        || !inserted.chars().all(word_char)
        || selection_start != selection_end
        || selection_start != inserted_end
        || inserted_end > utf16_len(new_text)
    {
        return None;
    }
    // Byte offset of inserted_end (UTF-16 units) → walk back over word chars.
    let mut end_byte = None;
    let mut units = 0usize;
    for (i, c) in new_text.char_indices() {
        if units == inserted_end {
            end_byte = Some(i);
            break;
        }
        units += c.len_utf16();
    }
    let end_byte = end_byte.or(if units == inserted_end {
        Some(new_text.len())
    } else {
        None
    })?;
    let mut start_byte = end_byte;
    for (i, c) in new_text[..end_byte].char_indices().rev() {
        if !word_char(c) {
            break;
        }
        start_byte = i;
    }
    let word_start = utf16_len(&new_text[..start_byte]);
    if word_start > diff_range.start {
        return None;
    }
    let composed = new_text[start_byte..end_byte].to_owned();
    let composed_len = utf16_len(&composed);
    Some((word_start..diff_range.start, composed, composed_len..composed_len))
}

/// Compute the UTF-16 range in `old` and the replacement text such that
/// applying `replace_text_in_range(diff_range, inserted)` to a document
/// equal to `old` produces `new`. Operates in UTF-16 code units because
/// that's the unit `PlatformInputHandler` ranges are documented in (matches
/// macOS's `NSTextInputClient` and the Android `CharSequence` surface that
/// android-activity's `TextSpan` indexes into).
pub(crate) fn utf16_diff(old: &str, new: &str) -> (Range<usize>, String) {
    let old_u16: Vec<u16> = old.encode_utf16().collect();
    let new_u16: Vec<u16> = new.encode_utf16().collect();
    let mut prefix = old_u16
        .iter()
        .zip(new_u16.iter())
        .take_while(|(a, b)| a == b)
        .count();
    // A shared high surrogate is not a shared character: keep the whole pair in the edit,
    // or the insertion starts with a lone low surrogate and decodes to nothing.
    if prefix > 0 && (0xD800..=0xDBFF).contains(&old_u16[prefix - 1]) {
        prefix -= 1;
    }
    let mut suffix = old_u16[prefix..]
        .iter()
        .rev()
        .zip(new_u16[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if suffix > 0 && (0xDC00..=0xDFFF).contains(&old_u16[old_u16.len() - suffix]) {
        suffix -= 1;
    }
    let old_end = old_u16.len() - suffix;
    let new_end = new_u16.len() - suffix;
    let inserted = String::from_utf16(&new_u16[prefix..new_end]).unwrap_or_default();
    (prefix..old_end, inserted)
}

pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// delu 0174 android-ime-push-generation: one IME snapshot in pure terms
/// (UTF-16 units, like every range here). `generation` is the push this
/// snapshot's buffer was built on, stamped by GameTextInput (vendored
/// android-activity): 0 before the first push, incremented by every
/// `setState` push. The placeholder generation on snapshots this side builds
/// for a push is overwritten by [`ImeDispatch::note_push`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ImeSnapshot {
    pub text: String,
    pub selection: Range<usize>,
    pub compose: Option<Range<usize>>,
    pub generation: u64,
}

impl ImeSnapshot {
    /// Text/selection/compose equality ignoring generation (the resync check).
    pub(crate) fn same_buffer(&self, other: &ImeSnapshot) -> bool {
        self.text == other.text && self.selection == other.selection && self.compose == other.compose
    }
}

/// Why a delivery was dropped with an editor push instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PushReason {
    FocusChange,
    StaleBaseline,
    /// Built on an older push, differs from its base text, and the editor no
    /// longer holds that base text, so the edit cannot land where it belongs.
    CrossedEdit,
    /// Built on a push whose base snapshot was already pruned.
    UnknownBase,
}

/// What `dispatch_text_event` should do with one snapshot. The whole consume
/// order lives here (delu 0174, extracted for host testing): identical to the
/// baseline, no handler, focus change, first snapshot, generation
/// classification, keyboard-down reset, stale baseline, then the edit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ImeAction {
    /// Nothing changes (equal to baseline, no handler, echo, keyboard-down reset).
    Drop,
    /// First snapshot of a connection: it became the baseline, no edit.
    SetBaseline,
    /// Push the editor's state (which re-baselines) and drop this delivery.
    PushEditorDrop(PushReason),
    /// Composition cleared only; the handler unmarks, then `finish_edit` runs.
    UnmarkOnly,
    /// Plain replace at `range` (the diff against the baseline).
    ApplyPlain { range: Range<usize>, inserted: String },
    /// Composing replace-and-mark.
    ApplyMark {
        range: Range<usize>,
        composed: String,
        selection: Range<usize>,
    },
    /// A real edit built on an older push, applied where it belongs: the
    /// editor still holds the exact base text the snapshot was built on, so
    /// the diff against that base applies verbatim.
    ApplyCrossed { range: Range<usize>, inserted: String },
}

/// After an applied edit: whether the snapshot became the baseline, or the
/// editor's result diverged and must be pushed (the caller then pushes and
/// calls `note_push`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterEdit {
    SetBaseline,
    PushEditor,
}

/// How many superseded push bases are remembered for echo classification.
/// In-flight snapshots are consumed within a poll burst; sixteen pushes of
/// slack is far beyond any observed burst and bounds the memory.
const SUPERSEDED_KEPT: usize = 16;

/// delu 0174 android-ime-push-generation: the dispatch decision state machine.
///
/// Every push to the IME is numbered (`note_push`, mirroring the native
/// GameTextInput counter, which increments on every `setState` call; window.rs
/// calls `note_push` exactly once per `set_text_input_state` call) and every
/// snapshot arrives stamped with the push its buffer was built on. Order, not
/// text, decides what a snapshot is:
///
/// - built on the newest push: always a real edit, whatever its text (undo a
///   letter, retype it: the snapshot restores the superseded text exactly and
///   must land — comparing text against a remembered superseded snapshot, as
///   Flutter's Android plugin does with its last framework state
///   (https://raw.githubusercontent.com/flutter/engine/main/shell/platform/android/io/flutter/plugin/editing/TextInputPlugin.java),
///   loses that letter when the writer stops there);
/// - built on an older push: compared with the text that push built on (the
///   base recorded when the newer push superseded it). No difference: an echo
///   of the replaced buffer, dropped. A difference: a real edit that crossed
///   our push — applied when the editor still holds that base text, otherwise
///   dropped with a fresh push so nothing diverges silently (the caller logs
///   it; the machine never lets editor and buffer disagree without a push).
///
/// Chromium gets the same guarantee by queueing text states FIFO through
/// `ThreadedInputConnection`
/// (https://chromium.googlesource.com/chromium/src/+/refs/heads/main/content/public/android/java/src/org/chromium/content/browser/input/ThreadedInputConnection.java);
/// generation stamps give the snapshot store both threads share the same
/// ordering without a queue.
#[derive(Default)]
pub(crate) struct ImeDispatch {
    baseline: Option<ImeSnapshot>,
    newest_gen: u64,
    /// Snapshots superseded by pushes, keyed by the generation they were
    /// built on: the buffer as of that push, before any later push replaced it.
    superseded: Vec<(u64, ImeSnapshot)>,
    /// The snapshot whose edit the caller is applying; `finish_edit` settles it.
    pending: Option<ImeSnapshot>,
    /// The pending snapshot was built on an older generation (a crossed
    /// edit): settling it always pushes, because the IME buffer still holds
    /// the newer generation's text, not this snapshot's.
    pending_crossed: bool,
}

impl ImeDispatch {
    pub(crate) fn baseline(&self) -> Option<&ImeSnapshot> {
        self.baseline.as_ref()
    }

    pub(crate) fn newest_gen(&self) -> u64 {
        self.newest_gen
    }

    /// Keyboard hidden / connection reset: forget the baseline and the
    /// superseded bases. The generation counter keeps counting (the native
    /// counter does too), so snapshots after a reconnect stay comparable.
    pub(crate) fn hide(&mut self) {
        self.baseline = None;
        self.superseded.clear();
        self.pending = None;
        self.pending_crossed = false;
    }

    /// Record a push of `pushed` to the IME and return its generation. The
    /// caller must call this exactly once per `set_text_input_state` call, in
    /// order, on the same thread that makes the call.
    pub(crate) fn note_push(&mut self, pushed: ImeSnapshot) -> u64 {
        if let Some(base) = self.baseline.take() {
            self.superseded.push((base.generation, base));
        } else if self.newest_gen == 0 {
            // First push ever: the buffer being replaced is the connection's
            // initial empty Editable, so generation 0's base is the empty
            // snapshot. Without this, the IME's first empty echo has no base
            // to classify against.
            self.superseded.push((
                0,
                ImeSnapshot {
                    text: String::new(),
                    selection: 0..0,
                    compose: None,
                    generation: 0,
                },
            ));
        }
        if self.superseded.len() > SUPERSEDED_KEPT {
            let excess = self.superseded.len() - SUPERSEDED_KEPT;
            self.superseded.drain(..excess);
        }
        self.newest_gen += 1;
        let mut pushed = pushed;
        pushed.generation = self.newest_gen;
        self.baseline = Some(pushed);
        self.newest_gen
    }

    /// Decide one snapshot. `editor_text` is the focused block's current text
    /// (read by the caller only when a comparison needs it; the stale and
    /// crossed checks are the only readers).
    pub(crate) fn on_snapshot(
        &mut self,
        snap: ImeSnapshot,
        editor_text: &str,
        handler_present: bool,
        focus_changed: bool,
        keyboard_up: bool,
    ) -> ImeAction {
        self.pending = None;
        self.pending_crossed = false;
        // Identical to the baseline (the echo of our own push, a duplicate
        // delivery): nothing to do, and nothing is consumed.
        if self.baseline.as_ref() == Some(&snap) {
            return ImeAction::Drop;
        }
        if !handler_present {
            return ImeAction::Drop;
        }
        if focus_changed {
            return ImeAction::PushEditorDrop(PushReason::FocusChange);
        }
        let Some(prev) = self.baseline.clone() else {
            self.baseline = Some(snap);
            return ImeAction::SetBaseline;
        };
        // A snapshot stamped ahead of every push we noted (a push path that
        // bypassed note_push): adopt its generation so it classifies as newest.
        if snap.generation > self.newest_gen {
            self.newest_gen = snap.generation;
        }
        // A snapshot built on the baseline's own generation is a continuation
        // of the baseline lineage (a crossed snapshot applied from an older
        // generation became the baseline): real edit by the same rule.
        if snap.generation < self.newest_gen && snap.generation != prev.generation {
            let Some(pos) = self
                .superseded
                .iter()
                .rposition(|(g, _)| *g == snap.generation)
            else {
                return ImeAction::PushEditorDrop(PushReason::UnknownBase);
            };
            let base = self.superseded[pos].1.clone();
            if snap.text == base.text {
                self.superseded.remove(pos);
                return ImeAction::Drop;
            }
            if editor_text != base.text {
                return ImeAction::PushEditorDrop(PushReason::CrossedEdit);
            }
            let (range, inserted) = utf16_diff(&base.text, &snap.text);
            self.pending = Some(snap);
            self.pending_crossed = true;
            return ImeAction::ApplyCrossed { range, inserted };
        }
        // Built on the newest push: always a real edit.
        if snap.text.is_empty() && !prev.text.is_empty() && !keyboard_up {
            return ImeAction::Drop;
        }
        if prev.text != snap.text && editor_text != prev.text {
            return ImeAction::PushEditorDrop(PushReason::StaleBaseline);
        }
        let (diff_range, inserted) = utf16_diff(&prev.text, &snap.text);
        let text_changed = !inserted.is_empty() || diff_range.start != diff_range.end;
        let compose_changed = prev.compose != snap.compose;
        if text_changed {
            let inserted_end = diff_range.start + utf16_len(&inserted);
            let marking = snap
                .compose
                .as_ref()
                .and_then(|compose| {
                    compose_replacement(
                        &snap.text,
                        utf16_len(&prev.text),
                        &prev.compose,
                        compose,
                        &diff_range,
                        inserted_end,
                        snap.selection.start,
                    )
                })
                .or_else(|| {
                    inferred_replacement(
                        &snap.text,
                        &diff_range,
                        &inserted,
                        inserted_end,
                        snap.selection.start,
                        snap.selection.end,
                    )
                });
            self.pending = Some(snap);
            return match marking {
                Some((range, composed, selection)) => {
                    ImeAction::ApplyMark { range, composed, selection }
                }
                None => ImeAction::ApplyPlain {
                    range: diff_range,
                    inserted,
                },
            };
        }
        if compose_changed && snap.compose.is_none() {
            self.pending = Some(snap);
            return ImeAction::UnmarkOnly;
        }
        // Selection-only delivery: the baseline advances, no edit.
        self.baseline = Some(snap);
        ImeAction::Drop
    }

    /// Settle the snapshot an `Apply*`/`UnmarkOnly` action applied: the
    /// baseline becomes it when the editor now holds its text, otherwise the
    /// caller pushes the editor's state (calling `note_push`).
    pub(crate) fn finish_edit(&mut self, editor: &ImeSnapshot) -> AfterEdit {
        let crossed = std::mem::replace(&mut self.pending_crossed, false);
        let Some(pending) = self.pending.take() else {
            return AfterEdit::SetBaseline;
        };
        if crossed {
            // The edit landed on the base text it was built on. Become the
            // baseline at its generation (so the caller's push records it as
            // that generation's base and later snapshots of the same lineage
            // keep classifying against it), then push: the IME buffer still
            // holds the newer generation's text.
            if editor.text == pending.text {
                self.baseline = Some(pending);
            }
            return AfterEdit::PushEditor;
        }
        if editor.text == pending.text {
            self.baseline = Some(pending);
            AfterEdit::SetBaseline
        } else {
            AfterEdit::PushEditor
        }
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::{AfterEdit, ImeAction, ImeDispatch, ImeSnapshot, PushReason, utf16_len};
    use std::collections::VecDeque;

    fn snap(text: &str, generation: u64) -> ImeSnapshot {
        let end = utf16_len(text);
        ImeSnapshot {
            text: text.to_owned(),
            selection: end..end,
            compose: None,
            generation,
        }
    }

    fn splice16(block: &str, range: std::ops::Range<usize>, inserted: &str) -> String {
        let mut units: Vec<u16> = block.encode_utf16().collect();
        let end = range.end.min(units.len());
        let start = range.start.min(end);
        units.splice(start..end, inserted.encode_utf16());
        String::from_utf16(&units).unwrap_or_default()
    }

    /// A simulated window driving the real [`ImeDispatch`] machine, with a
    /// simulated IME buffer whose generation mirrors the machine's push
    /// counter exactly as GameTextInput mirrors GPUI's pushes. Delayed
    /// snapshots keep the generation they were taken at.
    struct Sim {
        blocks: Vec<String>,
        head: usize,
        ime_buffer: String,
        ime_gen: u64,
        machine: ImeDispatch,
        handler: bool,
        focus: String,
        last_focus_seen: Option<String>,
        keyboard_up: bool,
        queue: VecDeque<ImeSnapshot>,
        transform: Option<(String, String)>,
    }

    impl Sim {
        fn new() -> Self {
            let mut sim = Sim {
                blocks: vec![String::new()],
                head: 0,
                ime_buffer: String::new(),
                ime_gen: 0,
                machine: ImeDispatch::default(),
                handler: true,
                focus: "A".to_owned(),
                last_focus_seen: None,
                keyboard_up: true,
                queue: VecDeque::new(),
                transform: None,
            };
            // First-state delivery: establishes the "" baseline, as the
            // real first snapshot of a connection does.
            sim.deliver(snap("", 0));
            sim
        }
        fn editor_snap(&self) -> ImeSnapshot {
            snap(&self.blocks[self.head], 0)
        }
        fn buffer_snap(&self) -> ImeSnapshot {
            snap(&self.ime_buffer.clone(), self.ime_gen)
        }
        fn push_editor(&mut self) {
            let editor = self.editor_snap();
            self.ime_gen = self.machine.note_push(editor);
            self.ime_buffer = self.blocks[self.head].clone();
        }
        fn resync(&mut self) {
            let Some(base) = self.machine.baseline().cloned() else {
                return;
            };
            if base.compose.is_some() {
                return;
            }
            if !self.editor_snap().same_buffer(&base) {
                self.push_editor();
            }
        }
        fn hide(&mut self) {
            self.machine.hide();
        }
        fn after_edit(&mut self) {
            let editor = self.editor_snap();
            if self.machine.finish_edit(&editor) == AfterEdit::PushEditor {
                self.push_editor();
            }
        }
        fn deliver(&mut self, snapshot: ImeSnapshot) {
            let focus_changed = self.handler
                && self.last_focus_seen.is_some()
                && self.last_focus_seen.as_deref() != Some(self.focus.as_str());
            if self.handler {
                self.last_focus_seen = Some(self.focus.clone());
            }
            let editor_text = self.blocks[self.head].clone();
            match self.machine.on_snapshot(snapshot, &editor_text, self.handler, focus_changed, self.keyboard_up) {
                ImeAction::Drop | ImeAction::SetBaseline => {}
                ImeAction::PushEditorDrop(_) => self.push_editor(),
                ImeAction::UnmarkOnly => self.after_edit(),
                ImeAction::ApplyPlain { range, inserted } => {
                    if inserted == "\n" {
                        self.blocks.push(String::new());
                        self.head = self.blocks.len() - 1;
                    } else {
                        let cur = self.blocks[self.head].clone();
                        self.blocks[self.head] = splice16(&cur, range, &inserted);
                    }
                    if let Some((from, to)) = self.transform.take() {
                        let cur = self.blocks[self.head].clone();
                        if let Some(at) = cur.find(&from) {
                            self.blocks[self.head] =
                                format!("{}{}{}", &cur[..at], to, &cur[at + from.len()..]);
                        }
                    }
                    self.after_edit();
                }
                ImeAction::ApplyMark { range, composed, .. } => {
                    let cur = self.blocks[self.head].clone();
                    self.blocks[self.head] = splice16(&cur, range, &composed);
                    self.after_edit();
                }
                ImeAction::ApplyCrossed { range, inserted } => {
                    let cur = self.blocks[self.head].clone();
                    self.blocks[self.head] = splice16(&cur, range, &inserted);
                    self.after_edit();
                }
            }
        }
        fn process_all(&mut self) {
            while let Some(s) = self.queue.pop_front() {
                self.deliver(s);
            }
        }
        fn ime_type(&mut self, s: &str, live: bool) {
            self.ime_buffer.push_str(s);
            let snapshot = self.buffer_snap();
            self.queue.push_back(snapshot);
            if live {
                self.process_all();
            }
        }
        fn ime_type_text(&mut self, full: &str, live: bool) {
            self.ime_buffer = full.to_owned();
            let snapshot = self.buffer_snap();
            self.queue.push_back(snapshot);
            if live {
                self.process_all();
            }
        }
        fn ime_backspace(&mut self, live: bool) {
            self.ime_buffer.pop();
            let snapshot = self.buffer_snap();
            self.queue.push_back(snapshot);
            if live {
                self.process_all();
            }
        }
        fn type_live(&mut self, s: &str) {
            for ch in s.chars() {
                let mut b = [0u8; 4];
                self.ime_type(ch.encode_utf8(&mut b), true);
            }
        }
        fn direct_edit(&mut self, new_text: &str) {
            self.blocks[self.head] = new_text.to_owned();
        }
    }

    fn check(name: &str, expected: &[&str], sim: Sim) {
        assert_eq!(
            sim.blocks,
            expected.iter().map(|b| b.to_string()).collect::<Vec<_>>(),
            "{name}"
        );
    }

    #[test]
    fn s1_enter_echo_fifo_then_next_paragraph() {
        let mut w = Sim::new();
        w.type_live("Alpha para");
        w.ime_type("\n", true);
        w.queue.push_back(snap("Alpha para\n", 0));
        for ch in "Bravo para".chars() {
            let mut b = [0u8; 4];
            w.ime_type(ch.encode_utf8(&mut b), false);
        }
        w.process_all();
        check("S1", &["Alpha para", "Bravo para"], w);
    }

    #[test]
    fn s1b_push_echo_then_finish_echo_stop() {
        let mut w = Sim::new();
        w.type_live("Alpha para");
        w.ime_type("\n", true);
        w.queue.push_back(snap("", 1));
        w.queue.push_back(snap("Alpha para\n", 0));
        w.process_all();
        check("S1b", &["Alpha para", ""], w);
    }

    #[test]
    fn s2_fast_after_enter_out_of_order_echo() {
        let mut w = Sim::new();
        w.type_live("Alpha para");
        w.ime_type("\n", true);
        w.ime_type("D", true);
        w.deliver(snap("Alpha para\n", 0));
        check("S2", &["Alpha para", "D"], w);
    }

    #[test]
    fn s3_undo_retype_stop() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.deliver(w.buffer_snap());
        w.ime_type("b", true);
        check("S3", &["ab"], w);
    }

    #[test]
    fn s3b_undo_retype_then_continue() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.deliver(w.buffer_snap());
        w.ime_type("b", true);
        w.ime_type("c", true);
        check("S3b", &["abc"], w);
    }

    #[test]
    fn s4_two_pushes_then_echo() {
        let mut w = Sim::new();
        w.type_live("Alpha para");
        w.ime_type("\n", true);
        w.direct_edit("D");
        w.resync();
        w.deliver(snap("Alpha para\n", 0));
        check("S4", &["Alpha para", "D"], w);
    }

    #[test]
    fn s5_paste_via_ime() {
        let mut w = Sim::new();
        w.type_live("hello ");
        w.ime_type("paste", true);
        check("S5", &["hello paste"], w);
    }

    #[test]
    fn s5b_paste_restores_superseded_text() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.deliver(w.buffer_snap());
        w.ime_type("b", true);
        check("S5b", &["ab"], w);
    }

    #[test]
    fn s6_checkbox_tap_then_type() {
        let mut w = Sim::new();
        w.type_live("- [ ] milk");
        w.direct_edit("- [x] milk");
        w.resync();
        w.ime_type("!", true);
        check("S6", &["- [x] milk!"], w);
    }

    #[test]
    fn s7_remote_revert_retype_stop() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.deliver(w.buffer_snap());
        w.ime_type("b", true);
        check("S7", &["ab"], w);
    }

    #[test]
    fn s8_note_switch_then_delete_in_new_field() {
        let mut w = Sim::new();
        w.type_live("Notes");
        w.direct_edit("Note");
        w.resync();
        w.direct_edit("Notes");
        w.focus = "B".to_owned();
        w.deliver(snap("Notes", 0));
        w.ime_type_text("Note", true);
        check("S8", &["Note"], w);
    }

    #[test]
    fn s9_punct_transform_then_restore() {
        let mut w = Sim::new();
        w.transform = Some(("--".to_owned(), "\u{2014}".to_owned()));
        w.ime_type_text("-- ", true);
        w.ime_type_text("-- ", true);
        check("S9", &["-- "], w);
    }

    #[test]
    fn s10_direct_key_letter_before_echo_no_resync_between() {
        let mut w = Sim::new();
        w.type_live("Alpha para");
        w.ime_type("\n", true);
        w.direct_edit("D");
        w.deliver(snap("Alpha para\n", 0));
        w.resync();
        w.ime_type("e", true);
        check("S10", &["Alpha para", "De"], w);
    }

    #[test]
    fn s11_no_handler_gap_then_restoring_edit() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.handler = false;
        w.deliver(snap("ac", 1));
        w.handler = true;
        w.deliver(w.buffer_snap());
        w.ime_type_text("ab", true);
        check("S11", &["ab"], w);
    }

    #[test]
    fn s13_flag_survives_switch_same_text_push() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.focus = "B".to_owned();
        w.deliver(snap("ab", 0));
        w.ime_type_text("ab", true);
        check("S13", &["ab"], w);
    }

    #[test]
    fn s14_ime_letters_between_push_and_next_event() {
        let mut w = Sim::new();
        w.type_live("new para");
        w.ime_type("\n", true);
        w.ime_type("X", true);
        w.ime_type("Y", true);
        check("S14", &["new para", "XY"], w);
    }

    #[test]
    fn s15_keyboard_hide_clears_then_retype() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.direct_edit("a");
        w.resync();
        w.hide();
        w.deliver(w.buffer_snap());
        w.ime_type_text("ab", true);
        check("S15", &["ab"], w);
    }

    #[test]
    fn crossed_edit_applies_where_base_still_held() {
        // Selection-only push (same text, new generation), then a snapshot
        // built on the older generation with a real insertion: the editor
        // still holds the base text, so the edit lands verbatim.
        let mut w = Sim::new();
        w.type_live("ab");
        w.push_editor(); // gen 1, same text "ab"
        w.ime_buffer = "abc".to_owned();
        w.deliver(snap("abc", 0));
        check("crossed-on-base", &["abc"], w);
    }

    #[test]
    fn crossed_edit_dropped_with_push_when_base_gone() {
        // Same crossed snapshot, but the editor moved on (undo): the edit
        // cannot land where it belongs, so a push re-syncs instead of
        // splicing it into the wrong text.
        let mut w = Sim::new();
        w.type_live("ab");
        w.push_editor();
        w.direct_edit("a");
        w.ime_buffer = "abc".to_owned();
        let action = w.machine.on_snapshot(snap("abc", 0), "a", true, false, true);
        assert_eq!(action, ImeAction::PushEditorDrop(PushReason::CrossedEdit));
    }

    struct Lcg(u64);
    impl Lcg {
        fn below(&mut self, n: u64) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n) as usize
        }
    }

    /// Random bursts of live and delayed typing, Enters, backspaces, undo +
    /// retype, remote edits and delayed snapshots delivered across pushes:
    /// after every settle (queue drained, resync pushed) the saved blocks
    /// must equal the oracle the operations intended, and the editor must
    /// agree with the IME buffer.
    #[test]
    fn random_bursts_saved_equals_typed() {
        const WORDS: [&str; 10] = [
            "alpha", "bravo", "kestrel", "harbor", "lantern", "meadow", "velvet", "timber",
            "zephyr", "quartz",
        ];
        let mut rng = Lcg(0x9E37_79B9_7F4A_7C15);
        let mut w = Sim::new();
        let mut oracle: Vec<String> = vec![String::new()];
        let mut ohead = 0usize;
        for phase in 0..60 {
            let ops = 1 + rng.below(8);
            for _ in 0..ops {
                match rng.below(7) {
                    0 | 1 => {
                        let word = WORDS[rng.below(WORDS.len() as u64)];
                        for ch in word.chars() {
                            let mut b = [0u8; 4];
                            w.ime_type(ch.encode_utf8(&mut b), true);
                            oracle[ohead].push(ch);
                        }
                        w.ime_type(" ", true);
                        oracle[ohead].push(' ');
                    }
                    2 => {
                        let word = WORDS[rng.below(WORDS.len() as u64)];
                        for ch in word.chars() {
                            let mut b = [0u8; 4];
                            w.ime_type(ch.encode_utf8(&mut b), false);
                            oracle[ohead].push(ch);
                        }
                    }
                    3 => {
                        w.ime_type("\n", true);
                        oracle.push(String::new());
                        ohead += 1;
                    }
                    4 => {
                        if !oracle[ohead].is_empty() {
                            w.ime_backspace(true);
                            oracle[ohead].pop();
                        }
                    }
                    5 => {
                        // Delayed snapshot across a push: queue a snapshot of
                        // the current buffer, change the editor (undo-shaped),
                        // resync-push, then let the burst settle deliver it.
                        let stale = w.buffer_snap();
                        w.queue.push_back(stale);
                        if !oracle[ohead].is_empty() {
                            oracle[ohead].pop();
                            let edited = oracle[ohead].clone();
                            w.direct_edit(&edited);
                            w.resync();
                        }
                    }
                    _ => {
                        w.ime_type(" ", true);
                        oracle[ohead].push(' ');
                    }
                }
            }
            w.process_all();
            // Undo then retype the same letter, then stop (the F1 shape),
            // every few phases, with the push echo delivered first.
            if phase % 3 == 0 && !oracle[ohead].is_empty() {
                let last = oracle[ohead].pop().unwrap();
                let edited = oracle[ohead].clone();
                w.direct_edit(&edited);
                w.resync();
                let echo = w.buffer_snap();
                w.deliver(echo);
                let mut b = [0u8; 4];
                w.ime_type(last.encode_utf8(&mut b), true);
                oracle[ohead].push(last);
            }
            w.process_all();
            w.resync();
            assert_eq!(w.blocks, oracle, "phase {phase}");
            assert_eq!(w.blocks[w.head], w.ime_buffer, "sync phase {phase}");
            assert_eq!(w.head, ohead, "head phase {phase}");
        }
    }
}

#[cfg(test)]
mod compose_replacement_tests {
    use super::compose_replacement;
    use super::inferred_replacement;

    /// The second letter of a Gboard word: the span covers "ho", the diff only
    /// the new "o". The call replaces the previous span with the whole word and
    /// keeps the caret after it (android-sweep F3b).
    #[test]
    fn second_letter_replaces_the_whole_word() {
        let got = compose_replacement(
            "say ho",
            5,
            &Some(4..5),
            &(4..6),
            &(5..5),
            6,
            6,
        );
        assert_eq!(got, Some((4..5, "ho".to_owned(), 2..2)));
    }

    #[test]
    fn first_letter_replaces_the_empty_diff() {
        let got = compose_replacement("say h", 4, &None, &(4..5), &(4..4), 5, 5);
        assert_eq!(got, Some((4..4, "h".to_owned(), 1..1)));
    }

    #[test]
    fn a_change_outside_the_span_stays_plain() {
        // The diff starts before the span: marking it would drop the outside edit.
        let got = compose_replacement("acb", 2, &None, &(2..3), &(1..1), 2, 3);
        assert_eq!(got, None);
    }

    #[test]
    fn a_span_past_the_text_stays_plain() {
        let got = compose_replacement("ab", 2, &None, &(0..9), &(2..2), 2, 2);
        assert_eq!(got, None);
    }

    #[test]
    fn a_span_splitting_a_surrogate_pair_stays_plain() {
        // "a" + lone high surrogate of U+1F600: not valid UTF-16 on its own.
        let got = compose_replacement("a\u{1F600}b", 4, &None, &(0..2), &(0..0), 2, 2);
        assert_eq!(got, None);
    }

    #[test]
    fn committed_letter_infers_the_word_so_far() {
        // "say ho" from "say h": the Gboard path (no compose span ever arrives).
        let got = inferred_replacement("say ho", &(5..5), "o", 6, 6, 6);
        assert_eq!(got, Some((4..5, "ho".to_owned(), 2..2)));
        // First letter after a space infers just itself.
        let got = inferred_replacement("say h", &(4..4), "h", 5, 5, 5);
        assert_eq!(got, Some((4..4, "h".to_owned(), 1..1)));
        // An apostrophe stays inside the word.
        let got = inferred_replacement("don't", &(3..3), "'t", 5, 5, 5);
        assert_eq!(got, Some((0..3, "don't".to_owned(), 5..5)));
    }

    #[test]
    fn non_word_or_off_caret_insertions_stay_plain() {
        // Space ends the word: no inference (the editor ends the mark instead).
        assert_eq!(inferred_replacement("say ho ", &(6..6), " ", 7, 7, 7), None);
        // A replacement (suggestion commit) is not an append.
        assert_eq!(
            inferred_replacement("say house", &(4..6), "house", 9, 9, 9),
            None
        );
        // Caret not at the insertion end (mid-word edit elsewhere).
        assert_eq!(inferred_replacement("say ho", &(5..5), "o", 6, 4, 4), None);
        // Deletion is not an insertion.
        assert_eq!(inferred_replacement("say h", &(5..6), "", 5, 5, 5), None);
    }
}

#[cfg(test)]
mod utf16_diff_tests {
    use super::{utf16_diff, utf16_len};

    #[test]
    fn an_insertion_is_the_new_units() {
        assert_eq!(utf16_diff("say", "say ho"), (3..3, " ho".to_owned()));
    }

    #[test]
    fn a_deletion_has_an_empty_insertion() {
        assert_eq!(utf16_diff("say ho", "say"), (3..6, String::new()));
    }

    #[test]
    fn a_replacement_keeps_shared_prefix_and_suffix() {
        assert_eq!(utf16_diff("a cat b", "a dog b"), (2..5, "dog".to_owned()));
    }

    #[test]
    fn ranges_count_utf16_units_past_a_surrogate_pair() {
        // U+1F600 is two UTF-16 units: the insertion after it starts at 3, not 2.
        assert_eq!(utf16_diff("a\u{1F600}", "a\u{1F600}b"), (3..3, "b".to_owned()));
        assert_eq!(utf16_len("a\u{1F600}"), 3);
    }

    #[test]
    fn a_new_emoji_next_to_an_old_one_is_inserted_whole() {
        // Both emoji share their high surrogate: the diff must still yield valid text
        // that, applied to the old text, gives the new one.
        let old = "\u{1F600}";
        let new = "\u{1F600}\u{1F601}";
        let (range, inserted) = utf16_diff(old, new);
        let mut units: Vec<u16> = old.encode_utf16().collect();
        units.splice(range, inserted.encode_utf16());
        assert_eq!(String::from_utf16(&units).ok().as_deref(), Some(new));
    }

    #[test]
    fn a_changed_emoji_is_replaced_whole_not_split() {
        // U+1F600 and U+1F601 share their high surrogate. Diffing per unit left a lone
        // low surrogate as the insertion, which decoded to "" and deleted half a pair.
        let (range, inserted) = utf16_diff("a\u{1F600}b", "a\u{1F601}b");
        assert_eq!((range, inserted.as_str()), (1..3, "\u{1F601}"));
    }

    #[test]
    fn a_changed_emoji_before_a_shared_one_is_replaced_whole() {
        // U+1F600 (D83D DE00) and U+10600 (D801 DE00) share their low surrogate: the
        // suffix must not split it.
        let (range, inserted) = utf16_diff("x\u{1F600}", "x\u{10600}");
        assert_eq!((range, inserted.as_str()), (1..3, "\u{10600}"));
    }

    #[test]
    fn identical_text_is_no_edit() {
        assert_eq!(utf16_diff("same", "same"), (4..4, String::new()));
    }
}

/// Log lines must hold no note text (CONSTITUTION Article 6: logs hold no note title or
/// text; logcat is readable over adb and lands in bug reports). Each `log::*!` call in the
/// IME bridge may name the text only through `utf16_len(..)` (repo review V02-01).
#[cfg(test)]
mod no_text_in_logs {
    /// Identifiers that hold the focused block's text or a typed insertion.
    const TEXT: &[&str] = &[
        "state.text",
        "inserted",
        "new_text",
        "prev_text",
        "editor_text",
        "composed",
    ];

    /// The argument lists of every `log::<level>!(..)` call in `source`, with each
    /// `utf16_len(..)` call removed (a length is fine to log).
    fn log_args(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find("log::") {
            rest = &rest[at + "log::".len()..];
            let Some(open) = rest.find("!(") else { break };
            if !rest[..open].chars().all(|c| c.is_ascii_lowercase()) {
                continue;
            }
            let body = &rest[open + 2..];
            let mut depth = 1usize;
            let mut end = body.len();
            for (i, c) in body.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            out.push(strip_strings(&strip_lengths(&body[..end])));
            rest = &body[end..];
        }
        out
    }

    /// `args` with the contents of string literals removed (the format text may say
    /// "inserted"; only arguments carry values).
    fn strip_strings(args: &str) -> String {
        let mut out = String::new();
        let mut in_str = false;
        let mut escaped = false;
        for c in args.chars() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                    out.push(c);
                }
            } else {
                if c == '"' {
                    in_str = true;
                }
                out.push(c);
            }
        }
        out
    }

    fn strip_lengths(args: &str) -> String {
        let mut out = String::new();
        let mut rest = args;
        while let Some(at) = rest.find("utf16_len(") {
            out.push_str(&rest[..at]);
            let tail = &rest[at + "utf16_len(".len()..];
            let mut depth = 1usize;
            let mut end = tail.len();
            for (i, c) in tail.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = &tail[end.min(tail.len())..];
        }
        out.push_str(rest);
        out
    }

    fn assert_no_text(file: &str, source: &str) {
        let args = log_args(source);
        assert!(!args.is_empty(), "{file}: no log calls found; the scan is broken");
        for call in args {
            for name in TEXT {
                assert!(
                    !call.contains(name),
                    "{file}: a log call names {name}, which holds note text: {call}"
                );
            }
        }
    }

    #[test]
    fn the_ime_bridge_never_logs_note_text() {
        assert_no_text("window.rs", include_str!("window.rs"));
    }

    #[test]
    fn the_scan_sees_a_text_argument() {
        let leaky = "log::info!(\"t={:?}\", state.text);";
        assert_eq!(log_args(leaky), ["\"\", state.text"]);
        let named = "log::info!(\"inserted {}\", n);";
        assert_eq!(log_args(named), ["\"\", n"]);
        let fine = "log::info!(\"len {}\", utf16_len(&state.text));";
        assert!(!log_args(fine)[0].contains("state.text"));
    }
}
