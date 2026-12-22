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
    let text_len = utf16_len(new_text);
    if diff_range.start != diff_range.end
        || inserted.is_empty()
        || !inserted.chars().all(word_char)
        || selection_start != selection_end
        || selection_start > text_len
        || inserted_end > text_len
    {
        return None;
    }
    // The caret at the diff's inserted end is the common case. When it is
    // not, the insertion may still be a pure one the diff misplaced: typing
    // a letter that repeats the next character ("e" before an old "e")
    // diffs after that character, while the caret sits after the typed
    // letter. The caret then places the insertion (as in
    // `diff_with_cursor`), provided the text ending at the caret is the
    // inserted text and the placed start is the diff's start or earlier.
    // Anything else stays plain.
    let (diff_start, inserted_end) = if selection_start == inserted_end {
        (diff_range.start, inserted_end)
    } else {
        let cand = selection_start.checked_sub(utf16_len(inserted))?;
        if cand > diff_range.start {
            return None;
        }
        let units: Vec<u16> = new_text.encode_utf16().collect();
        // Full reproduces check (round-7 review blocker 1): placing the
        // insertion the caret delimits (`cand..selection_start` of the
        // snapshot) at `cand` must rebuild the snapshot exactly —
        // prefix + inserted + suffix. The candidate text is the
        // snapshot's own, not the diff's `inserted`: a multi-character
        // insertion before matching text diffs rotated ("te" before
        // "the" diffs as insertion "et" one place later), and only the
        // snapshot's slice is what was typed. The suffix after the caret
        // must equal the text the misplaced diff skipped over
        // (`cand..diff_start`) followed by the text after the diff's
        // inserted end — exactly `diff_with_cursor`'s reproduces check
        // restated on the new text (the base is the new text minus the
        // diff). Without it, a caret that merely coincides with equal
        // text (abxz -> abxabz, caret 2) places the insertion at 0 and
        // corrupts the editor text. Lengths match by construction when
        // the candidate is honest; the slices prove the rest.
        let ie = diff_range.start + utf16_len(inserted);
        let lhs = units.get(selection_start..)?;
        let mid = units.get(cand..diff_range.start)?;
        let tail = units.get(ie..)?;
        if lhs.len() != mid.len() + tail.len()
            || lhs[..mid.len()] != *mid
            || lhs[mid.len()..] != *tail
        {
            return None;
        }
        (cand, selection_start)
    };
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
    if word_start > diff_start {
        return None;
    }
    let composed = new_text[start_byte..end_byte].to_owned();
    let composed_len = utf16_len(&composed);
    Some((word_start..diff_start, composed, composed_len..composed_len))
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

/// delu 0174 android-ime-push-generation: the dispatch decision state machine.
///
/// Every push to the IME is numbered (`note_push`, mirroring the native
/// GameTextInput counter, which increments on every `setState` call; window.rs
/// calls `note_push` exactly once per `set_text_input_state` call) and every
/// snapshot arrives stamped with the push its buffer was built on. Order, not
/// text, decides what a snapshot is:
///
/// - built on the newest push (or on the lineage of the last applied
///   snapshot): always a real edit, whatever its text (undo a letter, retype
///   it: the snapshot restores the superseded text exactly and must land —
///   comparing text against a remembered superseded snapshot, as Flutter's
///   Android plugin does with its last framework state
///   (https://raw.githubusercontent.com/flutter/engine/main/shell/platform/android/io/flutter/plugin/editing/TextInputPlugin.java),
///   loses that letter when the writer stops there);
/// - built on an older push: compared with the base text that push built on
///   (immutable recorded pushed snapshots). No difference: an echo, dropped.
///   A difference: a real edit that crossed our push. It is rebased
///   (operational transformation) through every push since, plus any editor
///   divergence, and applied as one edit — typed text always survives; only
///   the part of a deletion that still exists is deleted. Push bases are
///   retained by confirmation frontier (round 5), never pruned by count: a
///   snapshot still queued in the store always finds its base (or the
///   lineage base, or the last agreed text as seatbelt) — `PushEditorDrop`
///   on a genuine edit is a bug, counted in debug builds.
///
/// Chromium gets the same guarantee by queueing text states FIFO through
/// `ThreadedInputConnection`
/// (https://chromium.googlesource.com/chromium/src/+/refs/heads/main/content/public/android/java/src/org/chromium/content/browser/input/ThreadedInputConnection.java);
/// generation stamps give the snapshot store both threads share the same
/// ordering, and the vendored store now queues snapshots a push overwrote
/// before the app thread read them, delivered FIFO ahead of the pushed state.
#[derive(Default)]
pub(crate) struct ImeDispatch {
    baseline: Option<ImeSnapshot>,
    newest_gen: u64,
    /// Immutable pushed snapshots keyed by generation (plus generation 0:
    /// the buffer before the first push). `push_base(g)` is the text a
    /// snapshot built on push g was built on.
    superseded: Vec<(u64, ImeSnapshot)>,
    /// The snapshot whose edit the caller is applying; `finish_edit` settles it.
    pending: Option<ImeSnapshot>,
    /// The pending snapshot was built on an older generation (a crossed
    /// edit): settling it always pushes, because the IME buffer still holds
    /// the newer generation's text, not this snapshot's.
    pending_crossed: bool,
    /// The last applied snapshot itself: the base for lineage continuations
    /// arriving behind newer pushes (their diff is against this text, then
    /// transformed through the pushes since).
    lineage_snap: Option<ImeSnapshot>,
    /// Confirmation frontier: generations below this have been delivered
    /// and settled, so their push bases can never be needed again (store
    /// delivery is FIFO by generation). Bases at or after it are retained
    /// without count cap — the lag queued in the store is the bound.
    confirmed_gen: u64,
    /// Last generation the frontier prune actually ran at (batching: prune
    /// runs when the frontier advanced at least 8 past this, or on settle).
    pruned_through: u64,
    /// The last text both sides agreed on (a snapshot the editor settled
    /// against verbatim). Seatbelt base for a crossed snapshot whose own
    /// base is somehow gone: rebasing against this may duplicate in
    /// theory, but never loses typed text.
    last_agreed: Option<ImeSnapshot>,
    #[cfg(delu_ime_counters)]
    dbg_fallback: u64,
    /// Debug-only letter accounting (delu round 4): lengths in vs applied,
    /// so a lost character shows up by itself in the log instead of hiding
    /// in a saved note. Compiled only under `--cfg delu_ime_counters`
    /// (local trial builds via RUSTFLAGS); release, beta and default dev
    /// builds carry none of it.
    #[cfg(delu_ime_counters)]
    dbg_in_inserted: u64,
    #[cfg(delu_ime_counters)]
    dbg_in_deleted: u64,
    #[cfg(delu_ime_counters)]
    dbg_applied_inserted: u64,
    #[cfg(delu_ime_counters)]
    dbg_applied_deleted: u64,
    #[cfg(delu_ime_counters)]
    dbg_dropped_push: u64,
}

impl ImeDispatch {
    pub(crate) fn baseline(&self) -> Option<&ImeSnapshot> {
        self.baseline.as_ref()
    }

    pub(crate) fn newest_gen(&self) -> u64 {
        self.newest_gen
    }

    /// Debug-only letter accounting (debug builds only): cumulative
    /// (incoming inserted, incoming deleted, applied inserted, applied
    /// deleted, dropped-with-push) in UTF-16 units, lengths only.
    #[cfg(delu_ime_counters)]
    pub(crate) fn debug_counters(&self) -> (u64, u64, u64, u64, u64, u64) {
        (
            self.dbg_in_inserted,
            self.dbg_in_deleted,
            self.dbg_applied_inserted,
            self.dbg_applied_deleted,
            self.dbg_dropped_push,
            self.dbg_fallback,
        )
    }

    /// Rebase one crossed edit: the person's diff against `base`, moved
    /// through the composed diff from the base text to the current editor
    /// text (one operational-transformation step). Shared by the
    /// behind-newest crossed path and the unified stale path (step 5): both
    /// are the same shape — a real edit whose base the editor has diverged
    /// from — so neither drops. `PushEditorDrop` remains only for the
    /// unreachable invalid-UTF-16 transform failure, after one retry
    /// against the last agreed text.
    fn rebase_crossed(
        &mut self,
        base: &ImeSnapshot,
        snap: &ImeSnapshot,
        editor_text: &str,
    ) -> ImeAction {
        fn attempt(
            base: &ImeSnapshot,
            snap: &ImeSnapshot,
            editor_text: &str,
        ) -> Option<(Range<usize>, String)> {
            let ours: Vec<(Range<usize>, String)> = if editor_text == base.text {
                Vec::new()
            } else {
                vec![utf16_diff(&base.text, editor_text)]
            };
            transform_person_op(&base.text, &snap.text, snap.selection.start, &ours)
        }
        #[cfg(delu_ime_counters)]
        {
            let (p_range, p_text) = diff_with_cursor(&base.text, &snap.text, snap.selection.start);
            self.dbg_in_inserted += utf16_len(&p_text) as u64;
            self.dbg_in_deleted += (p_range.end - p_range.start) as u64;
        }
        let Some((range, inserted)) = attempt(base, snap, editor_text).or_else(|| {
            // Seatbelt: rebase against the last agreed text instead of
            // dropping (duplicate risk accepted, loss never).
            let agreed = self.last_agreed.as_ref()?;
            #[cfg(delu_ime_counters)]
            {
                self.dbg_fallback += 1;
            }
            attempt(agreed, snap, editor_text)
        }) else {
            #[cfg(delu_ime_counters)]
            {
                self.dbg_dropped_push += 1;
            }
            return ImeAction::PushEditorDrop(PushReason::CrossedEdit);
        };
        #[cfg(delu_ime_counters)]
        {
            self.dbg_applied_inserted += utf16_len(&inserted) as u64;
            self.dbg_applied_deleted += (range.end - range.start) as u64;
        }
        self.pending = Some(snap.clone());
        self.pending_crossed = true;
        ImeAction::ApplyCrossed { range, inserted }
    }

    /// Keyboard hidden / connection reset: forget the baseline. The
    /// generation counter keeps counting (the native counter does too), and
    /// the push bases, applied lineage and applied texts stay: a snapshot
    /// built on a pre-hide push can still arrive after the reconnect push
    /// (queued in the store), and its edit is rebased against its base like
    /// any other crossed edit instead of duplicating the lineage's text.
    pub(crate) fn hide(&mut self) {
        self.baseline = None;
        self.pending = None;
        self.pending_crossed = false;
    }

    /// The immutable pushed snapshot for `gen` (generation 0 is the buffer
    /// before the first push), if still retained.
    fn push_base(&self, generation: u64) -> Option<&ImeSnapshot> {
        self.superseded
            .iter()
            .rev()
            .find(|(g, _)| *g == generation)
            .map(|(_, snap)| snap)
    }

    /// Prune push bases older than the confirmation frontier: every
    /// generation below `confirmed_gen` has been delivered and settled
    /// (store delivery is FIFO by generation), so no queued snapshot can
    /// be built on them. Bases at or after the frontier are retained
    /// without a count cap — a snapshot built on any of them can still be
    /// in the store queue, and dropping its base would lose its text.
    fn prune_superseded(&mut self) {
        self.prune_superseded_forced(false);
    }
    fn prune_superseded_forced(&mut self, force: bool) {
        let frontier = self.confirmed_gen;
        if frontier <= self.pruned_through {
            return;
        }
        if !force && frontier - self.pruned_through < 8 && self.superseded.len() <= 64 {
            return;
        }
        self.superseded.retain(|(g, _)| *g >= frontier);
        self.pruned_through = frontier;
    }

    /// Record a push of `pushed` to the IME and return its generation. The
    /// caller must call this exactly once per `set_text_input_state` call, in
    /// order, on the same thread that makes the call.
    pub(crate) fn note_push(&mut self, pushed: ImeSnapshot) -> u64 {
        if self.newest_gen == 0 {
            // First push ever: generation 0's base is the buffer being
            // replaced — the last applied snapshot, or the connection's
            // initial empty Editable when nothing was applied yet.
            let base0 = self.baseline.clone().unwrap_or(ImeSnapshot {
                text: String::new(),
                selection: 0..0,
                compose: None,
                generation: 0,
            });
            self.superseded.push((0, base0));
        }
        self.newest_gen += 1;
        let mut pushed = pushed;
        pushed.generation = self.newest_gen;
        // Immutable base for this generation: snapshots built on this push
        // compare against exactly this text, whatever happens later.
        self.superseded.push((self.newest_gen, pushed.clone()));
        self.prune_superseded();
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
        // Delivery frontier: store delivery is FIFO by generation, so every
        // generation up to this snapshot's has now been delivered; bases
        // below it can never be needed by a later snapshot. Prune lazily
        // (only when the frontier actually advanced past the last prune).
        if snap.generation > self.confirmed_gen {
            self.confirmed_gen = snap.generation;
            self.prune_superseded();
        }
        // Identical to the baseline (the echo of our own push, a duplicate
        // delivery): nothing to do, and nothing is consumed.
        if self.baseline.as_ref() == Some(&snap) {
            return ImeAction::Drop;
        }
        if !handler_present {
            return ImeAction::Drop;
        }
        // No focus-change drop (round 3): a snapshot from the previous field
        // classifies by generation like any other — an echo of that field's
        // pushed base drops, a genuine crossed edit rebases into the current
        // block (text preserved in the current place, never nowhere). The
        // 0143 palette-preseed case was the echo shape, so it stays dropped;
        // the new field's own push follows via resync (editor != baseline).
        let _ = focus_changed;
        let Some(prev) = self.baseline.clone() else {
            self.lineage_snap = Some(snap.clone());
            self.confirmed_gen = self.confirmed_gen.max(snap.generation);
            self.last_agreed = Some(snap.clone());
            self.baseline = Some(snap);
            return ImeAction::SetBaseline;
        };
        // A snapshot stamped ahead of every push we noted (a push path that
        // bypassed note_push): adopt its generation so it classifies as newest.
        if snap.generation > self.newest_gen {
            self.newest_gen = snap.generation;
        }
        // Behind the newest push: either a crossed snapshot (built on a
        // push whose buffer was replaced before its edit was applied) or a
        // continuation of the last applied lineage. Both rebase: the person
        // edit is the diff against its own base (the lineage snapshot for
        // continuations, the immutable pushed snapshot otherwise), moved
        // through every push since, plus applied-on-newest typing and any
        // editor divergence.
        if snap.generation < self.newest_gen {
            // Base resolution (step 5): lineage continuation first, then the
            // immutable pushed snapshot for this generation (retained by
            // frontier, so present for every snapshot the FIFO store can
            // still deliver), then the last agreed text as seatbelt. An
            // unknown base never drops the edit.
            let base = if self
                .lineage_snap
                .as_ref()
                .is_some_and(|l| l.generation == snap.generation)
            {
                self.lineage_snap.clone()
            } else if let Some(pushed) = self.push_base(snap.generation).cloned() {
                Some(pushed)
            } else if snap.generation < self.confirmed_gen {
                // Stale echo: this generation was already delivered and
                // settled past (FIFO), so the snapshot is a redelivery of
                // an applied edit (the round-1 out-of-order echo), not a
                // genuine undelivered edit. Dropping it loses nothing —
                // its text already landed. Genuine crossed edits always
                // carry generation >= the frontier.
                return ImeAction::Drop;
            } else if let Some(agreed) = self.last_agreed.clone() {
                #[cfg(delu_ime_counters)]
                {
                    self.dbg_fallback += 1;
                }
                Some(agreed)
            } else {
                Some(ImeSnapshot {
                    text: String::new(),
                    selection: 0..0,
                    compose: None,
                    generation: snap.generation,
                })
            };
            let base = base.expect("base resolution is total");
            if snap.text == base.text {
                return ImeAction::Drop;
            }
            // No applied-text dedup: the same text legitimately recurs
            // (backspace to an earlier text, delete + retype) under the
            // same generation, and a text match cannot tell that from a
            // redelivery. True redeliveries are caught where identifiable:
            // identical to the baseline (echo, above) or to this snap's
            // own base text (checked above). FIFO store delivery keeps
            // any other order intact.
            // Rebase through everything the editor side did since the base as
            // one composed diff (base text -> current editor text). Diffing
            // push-by-push loses identity when a push deletes text a later
            // push re-inserts (e.g. an undo-pop followed by a resync push of
            // the pre-undo text): the person's deletion must stay deleted.
            return self.rebase_crossed(&base, &snap, editor_text);
        }
        // Built on the newest push: always a real edit.
        if snap.text.is_empty() && !prev.text.is_empty() && !keyboard_up {
            return ImeAction::Drop;
        }
        if prev.text != snap.text && editor_text != prev.text {
            // Unified stale path (step 5): an editor direct edit crossed
            // this snapshot in the same pump. This is the crossed shape
            // with the retained baseline as base — rebase, never drop (the
            // old StaleBaseline drop lost the IME edit for good; echoes of
            // our own push still classify Drop above by baseline identity,
            // and a snapshot whose text equals its base diffs empty here).
            if snap.text == prev.text {
                return ImeAction::Drop;
            }
            return self.rebase_crossed(&prev, &snap, editor_text);
        }
        let (diff_range, inserted) = utf16_diff(&prev.text, &snap.text);
        let text_changed = !inserted.is_empty() || diff_range.start != diff_range.end;
        let compose_changed = prev.compose != snap.compose;
        if text_changed {
            #[cfg(delu_ime_counters)]
            {
                self.dbg_in_inserted += utf16_len(&inserted) as u64;
                self.dbg_in_deleted += (diff_range.end - diff_range.start) as u64;
            }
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
            let plain = marking.is_none().then(|| {
                diff_with_cursor(&prev.text, &snap.text, snap.selection.start)
            });
            self.pending = Some(snap);
            #[cfg(delu_ime_counters)]
            match &marking {
                Some((range, composed, _)) => {
                    self.dbg_applied_inserted += utf16_len(composed) as u64;
                    self.dbg_applied_deleted += (range.end - range.start) as u64;
                }
                None => {
                    self.dbg_applied_inserted += utf16_len(&inserted) as u64;
                    self.dbg_applied_deleted += (diff_range.end - diff_range.start) as u64;
                }
            }
            return match marking {
                Some((range, composed, selection)) => {
                    ImeAction::ApplyMark { range, composed, selection }
                }
                // Plain, but placed by the caret where the diff alone is
                // ambiguous (a space or letter typed before the same
                // character diffs after it): `diff_with_cursor` moves a
                // pure insertion/deletion only when the moved placement
                // reproduces the snapshot exactly, so the editor splices
                // where the keyboard inserted and its caret lands where
                // the keyboard's caret is.
                None => {
                    let (range, inserted) = plain.expect("plain placement computed above");
                    ImeAction::ApplyPlain { range, inserted }
                }
            };
        }
        if compose_changed && snap.compose.is_none() {
            self.pending = Some(snap);
            return ImeAction::UnmarkOnly;
        }
        // Selection-only delivery: the baseline advances, no edit.
        self.lineage_snap = Some(snap.clone());
        if snap.generation >= self.newest_gen {
            self.confirmed_gen = self.confirmed_gen.max(snap.generation);
            self.last_agreed = Some(snap.clone());
            self.prune_superseded();
        }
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
        self.lineage_snap = Some(pending.clone());
        if crossed {
            // The rebased edit landed. Its snapshot is the lineage base for
            // the snapshots behind it; become the baseline at that
            // generation when the editor holds its text, and push: the IME
            // buffer still holds the newer generation's text.
            if editor.text == pending.text {
                self.baseline = Some(pending);
            }
            return AfterEdit::PushEditor;
        }
        if editor.text == pending.text {
            if pending.generation >= self.newest_gen {
                // Confirmed on the newest push: bases older than it are
                // unreachable now (store deliveries are FIFO by generation).
                self.confirmed_gen = self.confirmed_gen.max(pending.generation);
                self.last_agreed = Some(pending.clone());
                self.prune_superseded_forced(true);
            }
            self.baseline = Some(pending);
            AfterEdit::SetBaseline
        } else {
            AfterEdit::PushEditor
        }
    }
}

/// A field's text as the keyboard's may be compared with it. A secret field reads as one dot per
/// character (the app never hands a key or a password back), so its reading says only how long the
/// text is: when that length is the keyboard's, the keyboard's text stands for it. Comparing the
/// dots themselves reads every keystroke as an edit of the app's own, which pushes the dots into
/// the keyboard's buffer while the next keys are on their way, and loses them.
pub(crate) fn text_as_ime(read: String, ime: Option<&str>, secret: bool) -> String {
    match ime {
        Some(ime) if secret && utf16_len(&read) == utf16_len(ime) => ime.to_owned(),
        _ => read,
    }
}

/// The person's edit in `snap` against its base, disambiguated by the
/// snapshot cursor where the text diff alone is ambiguous (repeated
/// letters: "aa" -> "aaa" inserts anywhere; the cursor says where). Pure
/// insertion: the candidate start is cursor minus the inserted length,
/// used only when it reproduces `snap` exactly. Pure deletion: the
/// candidate start is the cursor itself, same check.
fn diff_with_cursor(
    base: &str,
    snap: &str,
    cursor_utf16: usize,
) -> (Range<usize>, String) {
    let (mut range, inserted) = utf16_diff(base, snap);
    let ins_len = utf16_len(&inserted);
    let reproduces = |start: usize, len: usize, text: &str| -> bool {
        let base_units: Vec<u16> = base.encode_utf16().collect();
        if start > base_units.len() || len > base_units.len() - start {
            return false;
        }
        let mut built = base_units.clone();
        built.splice(start..start + len, text.encode_utf16());
        let snap_units: Vec<u16> = snap.encode_utf16().collect();
        built == snap_units
    };
    if range.start == range.end && ins_len > 0 && cursor_utf16 >= ins_len {
        let cand = cursor_utf16 - ins_len;
        // The candidate text is the snapshot's own slice ending at the
        // cursor, not the diff's `inserted`: a multi-character insertion
        // before matching text diffs rotated ("te" before "the" diffs
        // as "et" one place later), and only the snapshot's slice, placed
        // at `cand`, reproduces the snapshot with the caret where the
        // keyboard left it. A slice that splits a surrogate pair cannot
        // decode and keeps the diff placement.
        let cand_text = {
            let snap_units: Vec<u16> = snap.encode_utf16().collect();
            snap_units
                .get(cand..cursor_utf16)
                .and_then(|u| String::from_utf16(u).ok())
        };
        if cand != range.start
            && let Some(cand_text) = cand_text
            && reproduces(cand, 0, &cand_text)
        {
            return (cand..cand, cand_text);
        }
    } else if inserted.is_empty() && range.start < range.end {
        let cand = cursor_utf16;
        let len = range.end - range.start;
        if cand != range.start && reproduces(cand, len, "") {
            range = cand..cand + len;
        }
    }
    (range, inserted)
}

/// Merge one overlapping segment: apply both the person's op and our op to
/// the shared base segment, preserving both texts. Ranges are relative to
/// the segment start (UTF-16 units). Typed text is never dropped: a person
/// insertion inside our replaced range lands at its nearest edge; our
/// inserted text survives a person deletion that covers its base range
/// (the person never saw it).
fn merge_segment(
    seg: &[u16],
    p_range: &Range<usize>,
    p_text: &[u16],
    o_range: &Range<usize>,
    o_text: &[u16],
) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let first = p_range.start.min(o_range.start);
    out.extend(&seg[..first]);
    // Both texts always land in the core, in an order by nearest edge: a
    // text contained in the other's range is never dropped (the person
    // never saw our text; our change never saw the person's typing).
    let p_first = if p_range.start <= o_range.start {
        // Ours first only for a pure insertion of ours strictly inside the
        // person's range, nearer the person's left edge.
        !(o_range.start == o_range.end
            && o_range.start > p_range.start
            && o_range.start < p_range.end
            && (o_range.start - p_range.start) <= (p_range.end - o_range.start))
    } else {
        (p_range.start - o_range.start) <= (o_range.end - p_range.start)
    };
    if p_first {
        out.extend(p_text);
        out.extend(o_text);
    } else {
        out.extend(o_text);
        out.extend(p_text);
    }
    let pos = p_range.end.max(o_range.end);
    out.extend(&seg[pos.min(seg.len())..]);
    out
}

/// Rebase the person's edit (diff of `snap` against `base`, placed by
/// `cursor_utf16`) through `ours` (each push's diff, then any editor
/// divergence), returning the single edit to apply to the editor text the
/// chain ends at. The model text evolves through `ours` exactly as the
/// editor lineage did, so the returned range is in editor coordinates.
///
/// Enter special case: when one of our changes replaces the whole model
/// (a block switch — the Enter split already happened editor-side), a
/// leading '\n' in the person's insertion belongs to that same Enter and
/// is stripped once, so typing after the Enter lands at the new block's
/// edge instead of creating a spurious extra block. Typed letters after
/// the newline always survive.
fn transform_person_op(
    base: &str,
    snap: &str,
    cursor_utf16: usize,
    ours: &[(Range<usize>, String)],
) -> Option<(Range<usize>, String)> {
    let (mut p_range, p_text_str) = diff_with_cursor(base, snap, cursor_utf16);
    let mut p_text: Vec<u16> = p_text_str.encode_utf16().collect();
    let mut model: Vec<u16> = base.encode_utf16().collect();
    for (o_range, o_text_str) in ours {
        let o_text: Vec<u16> = o_text_str.encode_utf16().collect();
        let whole = o_range.start == 0 && o_range.end == model.len();
        let pure_insert = p_range.start == p_range.end;
        let delta = o_text.len() as isize - (o_range.end - o_range.start) as isize;
        // Undo/backspace wins over a redelivered insertion of exactly the
        // deleted text at the deletion point: the snapshot predates the
        // deletion, and the deletion was aimed at that character. (A retype
        // after the deletion arrives on a newer generation and lands in the
        // real path, unaffected.)
        let cancels_deleted =
            pure_insert
                && o_text.is_empty()
                && p_range.start >= o_range.start
                && p_range.start < o_range.end
                && p_text == model[o_range.clone()];
        // A pure insertion exactly at our insertion point lands after our
        // text: the snapshot was built on the older buffer, so the typing
        // happened after our push was queued (the remaining order between
        // two texts at one cursor point is ambiguous; after-ours is the
        // consistent choice and keeps later typing after earlier text).
        let insert_at_our_start =
            p_range.start == p_range.end && p_range.start == o_range.start;
        if cancels_deleted {
            p_range = p_range.start..p_range.start;
            p_text.clear();
        } else if p_range.end <= o_range.start && !insert_at_our_start {
            // Before ours.
        } else if p_range.start >= o_range.end || insert_at_our_start {
            p_range.start = (p_range.start as isize + delta).max(0) as usize;
            p_range.end = (p_range.end as isize + delta).max(0) as usize;
            if whole && pure_insert && p_text.first() == Some(&10u16) {
                p_text.remove(0);
            }
        } else {
            // Overlapping: merge the shared segment, preserving both texts.
            let seg_start = p_range.start.min(o_range.start);
            let seg_end = p_range.end.max(o_range.end);
            let p_rel = (p_range.start - seg_start)..(p_range.end - seg_start);
            let o_rel = (o_range.start - seg_start)..(o_range.end - seg_start);
            let mut merged = merge_segment(&model[seg_start..seg_end], &p_rel, &p_text, &o_rel, &o_text);
            if whole && pure_insert && merged.first() == Some(&10u16) {
                merged.remove(0);
            }
            // The range to replace in the editor is the segment as ours
            // left it (segment length plus our delta), not the merged
            // text: a person deletion overlapping our deletion must still
            // delete the part of the segment we kept, and merged text
            // longer than our segment must replace all of it.
            let editor_span = ((seg_end - seg_start) as isize + delta).max(0) as usize;
            p_range = seg_start..seg_start + editor_span;
            p_text = merged;
        }
        model.splice(o_range.clone(), o_text.into_iter());
        // The person range may extend past the evolved model mid-chain (its
        // text is not spliced in yet): clamp it to the model each step —
        // the part beyond the end is an append, and a deletion part that no
        // longer exists is dropped, never invented.
        p_range.end = p_range.end.min(model.len());
        p_range.start = p_range.start.min(p_range.end);
    }
    let text = String::from_utf16(&p_text).ok()?;
    Some((p_range, text))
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
        w.resync(); // window reconcile pushes the new field's state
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

    /// F6 reviewer repro (disjoint): a letter committed on the IME buffer,
    /// a checkbox tap in the editor, then the snapshot arrives. The letter
    /// must survive, rebased after the tap's change.
    #[test]
    fn disjoint_checkbox_crossing_keeps_typed_letter() {
        let mut w = Sim::new();
        w.type_live("- [ ] milk");
        w.ime_type("!", false);
        w.direct_edit("- [x] milk");
        w.resync();
        w.process_all();
        check("checkbox-crossing", &["- [x] milk!"], w);
    }

    /// F6 Enter queue variant: Enter and the next letter both built on the
    /// pre-split buffer; the split already happened editor-side, so the
    /// rebased insertion must not create a spurious extra block.
    #[test]
    fn enter_crossing_lands_in_new_block_without_extra_block() {
        let mut w = Sim::new();
        w.type_live("Alpha");
        w.ime_type("\n", false);
        w.ime_type("D", false);
        w.process_all();
        check("enter-crossing", &["Alpha", "D"], w);
    }

    /// Sync edit crossing: a remote insert lands in the editor while a
    /// typed character is in flight on the old buffer.
    #[test]
    fn sync_insert_crossing_keeps_typed_character() {
        let mut w = Sim::new();
        w.type_live("hello world");
        w.ime_type("!", false);
        w.direct_edit("hello brave world");
        w.resync();
        w.process_all();
        check("sync-crossing", &["hello brave world!"], w);
    }

    /// Autocorrect crossing: the correction commit (a word replacement)
    /// crosses a sync insert after the word.
    #[test]
    fn autocorrect_crossing_keeps_correction() {
        let mut w = Sim::new();
        w.type_live("we recieve");
        w.ime_type_text("we receive ", false);
        w.direct_edit("we recieve today");
        w.resync();
        w.process_all();
        // Both spaces survive: the correction commit's trailing space and
        // the sync-inserted " today" space.
        check("autocorrect-crossing", &["we receive  today"], w);
    }

    /// Paste crossing at the same insertion point as a sync insert: both
    /// texts survive; the tie-break puts the later-applied sync text first
    /// (the paste snapshot was built on the older buffer, so its typing
    /// followed the push in real time).
    #[test]
    fn paste_crossing_at_sync_insert_point() {
        let mut w = Sim::new();
        w.type_live("hello ");
        w.ime_type("paste", false);
        w.direct_edit("hello brave ");
        w.resync();
        w.process_all();
        check("paste-crossing", &["hello brave paste"], w);
    }

    /// Undo crossing: undo deletes the last letter in the editor; a letter
    /// typed on the old buffer after it must survive (rebased), the undo
    /// must not be resurrected.
    #[test]
    fn undo_crossing_keeps_typed_letter() {
        let mut w = Sim::new();
        w.type_live("abcd");
        w.ime_type("e", false);
        w.direct_edit("abc");
        w.resync();
        w.process_all();
        check("undo-crossing", &["abce"], w);
    }

    /// Composing text (Japanese) crossing a push: the composed character
    /// lands after the editor's replacement text, unmarked for now (the
    /// next composing snapshot on the newest generation marks normally).
    #[test]
    fn composing_crossing_keeps_character() {
        let mut w = Sim::new();
        w.type_live("ab");
        w.push_editor();
        w.direct_edit("xy");
        let mut s = snap("ab\u{306b}", 0);
        s.selection = 3..3;
        s.compose = Some(2..3);
        w.deliver(s);
        check("composing-crossing", &["xy\u{306b}"], w);
    }

    /// Block-gone fallback (item 5): the block a crossed snapshot was typed
    /// in no longer holds the caret (note/field switched and edited); the
    /// rebased text lands in the current block instead of nowhere.
    #[test]
    fn crossed_after_switch_lands_in_current_block() {
        let mut w = Sim::new();
        w.type_live("Notes");
        w.push_editor();
        w.direct_edit("Note");
        w.deliver(snap("Notes!", 0));
        check("switch-crossing", &["Note!"], w);
    }

    #[test]
    fn crossed_edit_rebases_when_editor_moved() {
        // Same crossed snapshot as round 2's drop test, now rebased: the
        // typed 'c' lands after the undo deletion, both changes survive.
        let mut w = Sim::new();
        w.type_live("ab");
        w.push_editor();
        w.direct_edit("a");
        w.ime_buffer = "abc".to_owned();
        let action = w.machine.on_snapshot(snap("abc", 0), "a", true, false, true);
        assert_eq!(
            action,
            ImeAction::ApplyCrossed {
                range: 1..1,
                inserted: "c".to_owned()
            }
        );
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

    /// Two-thread simulator (round 3): the editor/app thread (real
    /// [`ImeDispatch`] machine, blocks, pushes into a coalescing slot) and
    /// the UI thread (IME Java buffer, the C++ store, the pending-snapshot
    /// queue, CMD slot application), interleaved op by op — including the
    /// round-2 Q1 order 1 (push CMD overwrites an undispatched store
    /// snapshot: the queue must hand it to the app thread first) and order 6
    /// (two pushes coalesce in the slot: the applied state carries the
    /// second push's generation). Typed characters are private-use symbols
    /// with unique ids, so "every typed character exactly once, in an order
    /// a person would accept" is checked as id-sequence equality after the
    /// threads settle.
    struct ThreadSim {
        blocks: Vec<String>,
        head: usize,
        machine: ImeDispatch,
        focus: String,
        last_focus_seen: Option<String>,
        // UI-thread side:
        ime_buffer: String,
        store: ImeSnapshot,
        store_unread: bool,
        queue: VecDeque<ImeSnapshot>,
        slot: Option<ImeSnapshot>,
        applied_gen: u64,
        push_counter: u64,
        // Lag-test accounting (spec section 5/6):
        push_drops: u64,
        peak_bases: usize,
        peak_queue: usize,
        draining: bool,
        /// Post-fix window semantics toggle: old-pump lag runs disable
        /// drain-on-push so lag can actually build (caps then bite).
        drain_on_push: bool,
    }

    impl ThreadSim {
        fn new() -> Self {
            let mut t = ThreadSim {
                blocks: vec![String::new()],
                head: 0,
                machine: ImeDispatch::default(),
                focus: "A".to_owned(),
                last_focus_seen: None,
                ime_buffer: String::new(),
                store: snap("", 0),
                store_unread: false,
                queue: VecDeque::new(),
                slot: None,
                applied_gen: 0,
                push_counter: 0,
                push_drops: 0,
                peak_bases: 0,
                peak_queue: 0,
                draining: false,
                drain_on_push: true,
            };
            t.deliver(snap("", 0));
            t
        }
        fn editor_snap(&self) -> ImeSnapshot {
            snap(&self.blocks[self.head], 0)
        }
        /// App thread: record the push in the machine and place it in the
        /// coalescing slot with the next slot generation.
        /// Drain-before-destroy mirror (spec step 3): poll the store to
        /// empty before a push/clear, so a push never overwrites a buffer
        /// holding an undispatched snapshot. Reentry-safe: nested pushes
        /// during the drain skip re-draining (the outer loop continues).
        fn drain_store(&mut self) {
            if self.draining {
                return;
            }
            self.draining = true;
            for _ in 0..4096 {
                if self.queue.is_empty() && !self.store_unread {
                    break;
                }
                self.app_poll();
            }
            self.draining = false;
        }
        fn app_push(&mut self) {
            if self.drain_on_push {
                self.drain_store();
            }
            let editor = self.editor_snap();
            let selection = editor.selection.clone();
            let generation = self.machine.note_push(editor);
            self.peak_bases = self.peak_bases.max(self.machine.superseded.len());
            self.push_counter += 1;
            assert_eq!(generation, self.push_counter, "machine and slot counters diverge");
            let mut placed = snap(&self.blocks[self.head], generation);
            placed.selection = selection;
            self.slot = Some(placed);
        }
        fn resync(&mut self) {
            let Some(base) = self.machine.baseline().cloned() else {
                return;
            };
            if base.compose.is_some() {
                return;
            }
            if !self.editor_snap().same_buffer(&base) {
                self.app_push();
            }
        }
        fn enqueue_store(&mut self) {
            let entry = self.store.clone();
            if let Some(back) = self.queue.back_mut()
                && back.generation == entry.generation
            {
                *back = entry;
                return;
            }
            self.queue.push_back(entry);
            self.peak_queue = self.peak_queue.max(self.queue.len());
        }
        /// UI thread: apply the CMD work item (the slot, latest text wins).
        fn ui_apply_cmd(&mut self) {
            let Some(pushed) = self.slot.take() else {
                return;
            };
            if self.store_unread {
                self.enqueue_store();
            }
            self.applied_gen = self.applied_gen.max(pushed.generation);
            self.ime_buffer = pushed.text.clone();
            self.store = snap(&pushed.text, self.applied_gen);
            self.store.selection = pushed.selection;
            self.store_unread = false;
        }
        fn ui_store(&mut self) {
            self.store = snap(&self.ime_buffer.clone(), self.applied_gen);
            self.store_unread = true;
        }
        fn ui_type(&mut self, s: &str) {
            self.ime_buffer.push_str(s);
            self.ui_store();
        }
        fn ui_backspace(&mut self) {
            self.ime_buffer.pop();
            self.ui_store();
        }
        /// App thread: read one state (queued FIFO first, else the store)
        /// and dispatch it through the real machine.
        fn app_poll(&mut self) {
            let snapshot = if let Some(front) = self.queue.pop_front() {
                front
            } else {
                self.store_unread = false;
                self.store.clone()
            };
            self.deliver(snapshot);
        }
        fn apply_insert(&mut self, range: std::ops::Range<usize>, inserted: &str) {
            // Editor insert_text semantics: embedded newlines split blocks.
            // A replace whose range starts past the focused block's end is
            // dropped by the editor handler (device-verified round 4: the
            // split-race settle readback editor_len=0) — earlier sims clamped
            // it into the block, masking that loss.
            let cur = self.blocks[self.head].clone();
            if range.start > utf16_len(&cur) {
                return;
            }
            let merged = splice16(&cur, range, inserted);
            let parts: Vec<String> = merged.split('\n').map(str::to_owned).collect();
            let head = self.head;
            self.blocks.splice(head..head + 1, parts.iter().cloned());
            self.head = head + parts.len() - 1;
        }
        fn after_edit(&mut self) {
            let editor = self.editor_snap();
            if self.machine.finish_edit(&editor) == AfterEdit::PushEditor {
                self.app_push();
            }
        }
        fn apply_action(&mut self, action: ImeAction) {
            match action {
                ImeAction::Drop | ImeAction::SetBaseline => {}
                ImeAction::PushEditorDrop(_reason) => {
                    self.push_drops += 1;
                    self.app_push();
                }
                ImeAction::UnmarkOnly => self.after_edit(),
                ImeAction::ApplyPlain { range, inserted } => {
                    self.apply_insert(range, &inserted);
                    self.after_edit();
                }
                ImeAction::ApplyMark { range, composed, .. } => {
                    self.apply_insert(range, &composed);
                    self.after_edit();
                }
                ImeAction::ApplyCrossed { range, inserted } => {
                    self.apply_insert(range, &inserted);
                    self.after_edit();
                }
            }
        }
        /// Round-4 race order with the window deferral: the machine decides
        /// against the pre-split block and applies there; the Enter key
        /// event that would have split the block mid-dispatch is queued
        /// (window.rs `deferred_inputs`) and runs only after the dispatch
        /// completes. Sim: apply first, then split at the end.
        fn deliver_split_race(&mut self, snapshot: ImeSnapshot) {
            let editor_text = self.blocks[self.head].clone();
            let action = self.machine.on_snapshot(
                snapshot.clone(),
                &editor_text,
                true,
                false,
                true,
            );
            self.apply_action(action);
            let head = self.head;
            let cur = self.blocks[head].clone();
            self.blocks.splice(head..head + 1, [cur, String::new()]);
            self.head = head + 1;
            self.resync();
        }
        fn deliver(&mut self, snapshot: ImeSnapshot) {
            let focus_changed = self.last_focus_seen.is_some()
                && self.last_focus_seen.as_deref() != Some(self.focus.as_str());
            self.last_focus_seen = Some(self.focus.clone());
            if focus_changed {
                // Focus change drains before clearing (spec step 3).
                self.drain_store();
            }
            let editor_text = self.blocks[self.head].clone();
            let action = self.machine.on_snapshot(
                snapshot.clone(),
                &editor_text,
                true,
                focus_changed,
                true,
            );
            if std::env::var_os("IME_DEBUG").is_some() {
                eprintln!(
                    "deliver gen={} text={:?} editor={:?} -> {:?} blocks={:?} buffer={:?} store_gen={} queue={} slot={}",
                    snapshot.generation,
                    snapshot.text,
                    editor_text,
                    action,
                    self.blocks,
                    self.ime_buffer,
                    self.store.generation,
                    self.queue.len(),
                    self.slot.is_some()
                );
            }
            self.apply_action(action);
        }
        /// Pump with post-fix semantics (spec step 2): poll the store to
        /// empty (bounded per call so a keyboard that keeps sending cannot
        /// starve the frame; leftovers stay queued, nothing dropped).
        fn pump_new(&mut self) {
            self.ui_apply_cmd();
            for _ in 0..32 {
                if self.queue.is_empty() && !self.store_unread {
                    break;
                }
                self.app_poll();
            }
        }
        /// Editor-side direct edit at the head block end (hardware-key path
        /// in sim terms): appends without touching the IME buffer.
        fn editor_append(&mut self, s: &str) {
            self.blocks[self.head].push_str(s);
        }
        /// Window hide path with drain-before-clear (spec step 3): poll the
        /// store empty, then hide and clear the queue.
        fn hide_keyboard(&mut self) {
            self.drain_store();
            self.machine.hide();
            self.queue.clear();
            self.app_push();
        }
        fn settle(&mut self) {
            for _ in 0..24 {
                self.ui_apply_cmd();
                while !self.queue.is_empty() || self.store_unread {
                    self.app_poll();
                }
                self.resync();
                self.ui_apply_cmd();
                if self.slot.is_none() && self.queue.is_empty() && !self.store_unread {
                    break;
                }
            }
            // One last store read so a selection-only tail lands too.
            self.app_poll();
            self.ui_apply_cmd();
            self.app_poll();
        }
        fn flattened_ids(&self) -> Vec<u32> {
            let mut out = Vec::new();
            for block in &self.blocks {
                for ch in block.chars() {
                    let c = ch as u32;
                    if (0xE000..0xF900).contains(&c) {
                        out.push(c - 0xE000);
                    }
                }
            }
            out
        }
    }

    /// 100,000 randomised two-thread sequences across several seed bases:
    /// typing (live and long-delayed across the poll boundary), Enters,
    /// backspaces, pastes, undo-shaped direct edits, resync pushes, slot
    /// coalescing, store clobbers, focus flips and keyboard hides. After
    /// settling, every typed character must be in the editor exactly once,
    /// in the order it was typed (PUA id sequence), and the editor head
    /// must agree with the IME buffer. The seed prints on any failure.
    /// Round-4 device order (the lost 'b', settle editor_len=0): a tail
    /// character committed on the IME buffer, then an Enter split processed
    /// between the dispatch decision and the apply. Window dispatch now
    /// queues key/motion inputs while a text dispatch runs, so the split
    /// lands after the apply: the character stays in its block.
    #[test]
    fn split_race_tail_char_survives_in_new_block() {
        let mut w = ThreadSim::new();
        w.ui_type("ab");
        w.app_poll();
        assert_eq!(w.blocks, ["ab"]);
        w.ui_type("c");
        // Plain-commit shape (the device 'b' delivery): selection away
        // from the insert end, so inferred marking declines.
        let mut snap = w.store.clone();
        snap.selection = 0..0;
        w.deliver_split_race(snap);
        w.settle();
        // Deferred split: 'c' lands in the old block first, then the
        // queued Enter splits after it.
        assert_eq!(w.blocks, ["abc", ""]);
        assert_eq!(w.blocks[w.head], w.ime_buffer);
    }

    /// One lag-burst cycle (spec section 5). Variants rotate through the
    /// drain->replace gap interleavings: A append after a direct edit;
    /// B character committed after the push is recorded but before the
    /// buffer is replaced (carried only by the queued snapshot `setState`
    /// takes at CMD time); C two pushes coalescing in the slot (the first
    /// recorded base is never applied by Java); D Enter split on the
    /// editor side with the character still on the buffer; E direct edit
    /// and IME commit in the same pump (the stale-baseline D3 shape).
    fn lagged_cycle(
        w: &mut ThreadSim,
        buffer_intent: &mut Vec<u32>,
        direct_intent: &mut Vec<u32>,
        next_id: &mut u32,
        variant: usize,
        cycle: usize,
    ) {
        fn pua(id: u32) -> char {
            char::from_u32(0xE000 + id).expect("PUA id fits")
        }
        fn take_buffer(
            buffer_intent: &mut Vec<u32>,
            next_id: &mut u32,
        ) -> String {
            let id = *next_id;
            *next_id += 1;
            buffer_intent.push(id);
            pua(id).to_string()
        }
        fn take_direct(
            direct_intent: &mut Vec<u32>,
            next_id: &mut u32,
        ) -> String {
            let id = *next_id;
            *next_id += 1;
            direct_intent.push(id);
            pua(id).to_string()
        }
        match variant {
            0 => {
                let ds = take_direct(direct_intent, next_id);
                w.editor_append(&ds);
                let cs = take_buffer(buffer_intent, next_id);
                w.ui_type(&cs);
                w.resync();
                w.ui_apply_cmd();
            }
            1 => {
                let ds = take_direct(direct_intent, next_id);
                w.editor_append(&ds);
                w.resync();
                let cs = take_buffer(buffer_intent, next_id);
                w.ui_type(&cs);
                w.ui_apply_cmd();
            }
            2 => {
                let d1s = take_direct(direct_intent, next_id);
                w.editor_append(&d1s);
                w.resync();
                let d2s = take_direct(direct_intent, next_id);
                w.editor_append(&d2s);
                w.resync();
                let cs = take_buffer(buffer_intent, next_id);
                w.ui_type(&cs);
                w.ui_apply_cmd();
            }
            3 => {
                let ds = take_direct(direct_intent, next_id);
                w.editor_append(&ds);
                let cs = take_buffer(buffer_intent, next_id);
                w.ui_type(&cs);
                w.ui_type("\n");
                let head = w.head;
                let cur = w.blocks[head].clone();
                w.blocks.splice(head..head + 1, [cur, String::new()]);
                w.head = head + 1;
                w.resync();
                w.ui_apply_cmd();
            }
            _ => {
                let ds = take_direct(direct_intent, next_id);
                w.editor_append(&ds);
                let cs = take_buffer(buffer_intent, next_id);
                w.ui_type(&cs);
                if cycle % 97 == 96 {
                    w.hide_keyboard();
                }
            }
        }
    }

    fn run_lagged_burst(lag: usize, pump_new: bool) -> Result<String, String> {
        let mut w = ThreadSim::new();
        w.drain_on_push = pump_new;
        // Oracle (spec section 5, concurrent-append aware): every typed
        // character exactly once; buffer-origin characters in commit order
        // and direct-origin characters in commit order (the two streams
        // race at the caret append point, so cross-stream interleave may
        // land either way — same-origin order is causal and must hold).
        let mut buffer_intent: Vec<u32> = Vec::new();
        let mut direct_intent: Vec<u32> = Vec::new();
        let mut next_id: u32 = 0;
        // Phase 1: build the lag — pushes advance generations while no
        // poll runs (the 12k-flush drain-burst shape).
        for i in 0..lag {
            lagged_cycle(
                &mut w,
                &mut buffer_intent,
                &mut direct_intent,
                &mut next_id,
                i % 5,
                i,
            );
        }
        // Phase 2: drain while typing continues. Old pump: one poll per
        // tick (pushes stay ahead). New pump (step 2): poll to empty.
        for i in 0..(lag + 40) {
            if i % 2 == 0 {
                lagged_cycle(
                    &mut w,
                    &mut buffer_intent,
                    &mut direct_intent,
                    &mut next_id,
                    (i / 2) % 5,
                    lag + i,
                );
            }
            if pump_new {
                w.pump_new();
            } else {
                w.ui_apply_cmd();
                w.app_poll();
            }
        }
        w.settle();
        let got = w.flattened_ids();
        let tag = format!("lag={lag} pump_new={pump_new}");
        let total_want = buffer_intent.len() + direct_intent.len();
        let mut sorted_got = got.clone();
        sorted_got.sort_unstable();
        let mut sorted_want: Vec<u32> = buffer_intent
            .iter()
            .chain(&direct_intent)
            .copied()
            .collect();
        sorted_want.sort_unstable();
        if sorted_got != sorted_want {
            return Err(format!(
                "{tag} typed-exactly-once violated: got {} chars, want {} (missing/dup in sorted compare)",
                got.len(),
                total_want,
            ));
        }
        let buffer_set: std::collections::HashSet<u32> = buffer_intent.iter().copied().collect();
        let got_buffer: Vec<u32> = got.iter().copied().filter(|id| buffer_set.contains(id)).collect();
        let got_direct: Vec<u32> = got.iter().copied().filter(|id| !buffer_set.contains(id)).collect();
        if got_buffer != buffer_intent {
            return Err(format!(
                "{tag} buffer-stream order violated: got {} buffer chars in wrong order (first diff {:?})",
                got_buffer.len(),
                got_buffer.iter().zip(&buffer_intent).position(|(g, want)| g != want),
            ));
        }
        if got_direct != direct_intent {
            return Err(format!(
                "{tag} direct-stream order violated: got {} direct chars in wrong order (first diff {:?})",
                got_direct.len(),
                got_direct.iter().zip(&direct_intent).position(|(g, want)| g != want),
            ));
        }
        let intent_len = total_want;
        if w.blocks[w.head] != w.ime_buffer {
            return Err(format!("{tag} editor/buffer desync"));
        }
        if w.push_drops != 0 {
            return Err(format!(
                "{tag} PushEditorDrop count {} must be 0",
                w.push_drops
            ));
        }
        if w.machine.superseded.len() > 12 {
            return Err(format!(
                "{tag} retained bases must shrink after backlog clears, have {}",
                w.machine.superseded.len()
            ));
        }
        if !w.queue.is_empty() || w.store_unread {
            return Err(format!("{tag} store must be drained at rest"));
        }
        if w.peak_bases > 2 * lag + 16 {
            return Err(format!(
                "{tag} peak bases {} exceeds in-flight bound",
                w.peak_bases
            ));
        }
        if w.peak_queue > lag + 40 {
            return Err(format!(
                "{tag} peak queue {} exceeds bound",
                w.peak_queue
            ));
        }
        Ok(format!(
            "{tag} OK chars={} peak_bases={} peak_queue={} final_bases={}",
            intent_len,
            w.peak_bases,
            w.peak_queue,
            w.machine.superseded.len()
        ))
    }

    /// Spec section 5: pump-modelled lag sweep across both historical
    /// caps (16 retained bases, lag 17; 64 queued snapshots, lag 65) and
    /// far past them. Old pump (one poll per tick) and new pump (poll to
    /// empty, step 2) must both keep every typed character exactly once:
    /// retention by frontier (step 4) makes any lag safe, drain-first
    /// (steps 2-3) keeps lag itself small in production.
    #[test]
    fn lagged_burst_typed_exactly_once() {
        let mut failures: Vec<String> = Vec::new();
        for lag in [0usize, 17, 65, 200, 1000] {
            for pump_new in [false, true] {
                match run_lagged_burst(lag, pump_new) {
                    Ok(summary) => eprintln!("{summary}"),
                    Err(msg) => {
                        eprintln!("FAIL {msg}");
                        failures.push(msg);
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} lagged-burst runs failed:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn random_two_thread_typed_exactly_once() {
        const SEED_BASES: [u64; 4] = [0xA11C_E001, 0xB0B5_EED5, 0xC0FF_EE12, 0xDEAD_BEEF];
        const SEQUENCES: usize = 25_000;
        for &base in &SEED_BASES {
            for seq in 0..SEQUENCES {
                let seed = base.wrapping_add(seq as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                run_random_sequence(seed, seq);
            }
        }
    }

    fn run_random_sequence(seed: u64, seq: usize) {
        if std::env::var_os("IME_DEBUG").is_some() {
            eprintln!("SEQ seed={seed:#x} seq={seq}");
        }
        let mut rng = Lcg(seed | 1);
        let mut w = ThreadSim::new();
        let mut intent: Vec<u32> = Vec::new();
        let mut next_id: u32 = 0;
        let mut trace: Vec<&'static str> = Vec::new();
        let pua = |id: u32| char::from_u32(0xE000 + id).expect("PUA id fits");
        let ops = 14 + rng.below(18);
        for _ in 0..ops {
            match rng.below(11) {
                0 | 1 => {
                    trace.push("ui-type-word");
                    let n = 1 + rng.below(4);
                    for _ in 0..n {
                        let id = next_id;
                        next_id += 1;
                        let ch = pua(id);
                        let mut b = [0u8; 4];
                        w.ui_type(ch.encode_utf8(&mut b));
                        intent.push(id);
                    }
                }
                2 => {
                    trace.push("ui-enter");
                    w.ui_type("\n");
                }
                3 => {
                    // Backspace intent is only well-defined while buffer and
                    // editor head agree (a backspace on a stale buffer whose
                    // last char the editor already dropped/kept differently
                    // has no person-level intent to check against).
                    if w.ime_buffer == w.blocks[w.head] {
                        trace.push("ui-backspace");
                        if let Some(ch) = w.ime_buffer.chars().last() {
                            w.ui_backspace();
                            let c = ch as u32;
                            if (0xE000..0xF900).contains(&c)
                                && let Some(at) = intent.iter().rposition(|&i| i == c - 0xE000)
                            {
                                intent.remove(at);
                            }
                        }
                    } else {
                        trace.push("ui-backspace-skip");
                    }
                }
                4 => {
                    trace.push("app-poll");
                    w.app_poll();
                }
                5 => {
                    trace.push("ui-cmd+poll");
                    w.ui_apply_cmd();
                    w.app_poll();
                }
                6 => {
                    trace.push("undo-pop");
                    let popped = w.blocks[w.head].pop();
                    if let Some(ch) = popped {
                        let c = ch as u32;
                        if (0xE000..0xF900).contains(&c)
                            && let Some(at) = intent.iter().rposition(|&i| i == c - 0xE000)
                        {
                            intent.remove(at);
                        }
                    }
                    w.resync();
                }
                7 => {
                    trace.push("ui-paste");
                    let n = 1 + rng.below(3);
                    for _ in 0..n {
                        let id = next_id;
                        next_id += 1;
                        let ch = pua(id);
                        let mut b = [0u8; 4];
                        w.ui_type(ch.encode_utf8(&mut b));
                        intent.push(id);
                    }
                }
                8 => {
                    trace.push("focus-flip");
                    w.focus = if w.focus == "A" { "B" } else { "A" }.to_owned();
                }
                10 => {
                    // Round-4 race order: a tail character committed on the
                    // buffer, then an Enter split processed between the
                    // dispatch decision and the apply (device: the lost 'b',
                    // settle editor_len=0). The window recheck must rebase
                    // the character into the new block. Only while buffer
                    // and head agree (like backspace): on a stale buffer the
                    // intent model cannot say which characters the person
                    // meant (an editor-side undo the buffer has not seen
                    // yet would resurrect through the snapshot).
                    if w.ime_buffer == w.blocks[w.head] {
                        trace.push("split-race");
                        let id = next_id;
                        next_id += 1;
                        let ch = pua(id);
                        let mut b = [0u8; 4];
                        w.ui_type(ch.encode_utf8(&mut b));
                        intent.push(id);
                        let snap = w.store.clone();
                        w.deliver_split_race(snap);
                    } else {
                        trace.push("split-race-skip");
                    }
                }
                _ => {
                    trace.push("hide+poll");
                    // Real flow: the poll burst drains queued/store snapshots
                    // before the hide lands, and showing the keyboard pushes
                    // the editor state (overwriting the Java buffer).
                    while !w.queue.is_empty() || w.store_unread {
                        w.app_poll();
                    }
                    w.machine.hide();
                    w.queue.clear();
                    w.app_push();
                }
            }
        }
        w.settle();
        let got = w.flattened_ids();
        assert!(
            got == intent,
            "seed={seed:#x} seq={seq} typed-once/order violated\n trace tail: {:?}\n got={got:?}\n want={intent:?}\n blocks={:?} buffer={:?}",
            &trace[trace.len().saturating_sub(24)..],
            w.blocks,
            w.ime_buffer,
        );
        assert_eq!(
            w.blocks[w.head], w.ime_buffer,
            "seed={seed:#x} seq={seq} editor/buffer desync\n trace tail: {:?}",
            &trace[trace.len().saturating_sub(24)..],
        );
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
    fn a_letter_typed_before_the_same_letter_still_infers() {
        // Phone, round 7 (Pixel 7): typing "timbe" into a title that already
        // held "...timbe46..." — the typed "e" lands before the old "e", and
        // utf16_diff's greedy prefix puts the insertion after it
        // (11..11), while Gboard's caret sits at 11 (after the typed "e" at
        // 10), not at the diff's inserted end (12). The caret places the
        // insertion; the word-so-far still infers. Before this, the letter
        // went out plain inside the mark and the next letter's composed word
        // ("timbeer") duplicated the plain letter in the editor.
        let got = inferred_replacement("pwnot timbee46", &(11..11), "e", 12, 11, 11);
        assert_eq!(got, Some((6..10, "timbe".to_owned(), 5..5)));
        // Same shape at a note's start: typing "Juni" before "indigo" (the
        // swhome9 word) — the typed "i" lands before the word's own "i".
        let got = inferred_replacement(" Juniindigo", &(5..5), "i", 6, 5, 5);
        assert_eq!(got, Some((1..4, "Juni".to_owned(), 4..4)));
    }

    #[test]
    fn repeated_letters_place_by_the_caret_before_inside_and_after() {
        // Round-7 review cases (host): a typed letter that repeats a neighbour
        // diffs after that neighbour (greedy prefix) while the caret sits right
        // after the typed letter. The caret placement must reproduce the
        // keyboard text from the previous text for "aa" before, inside and
        // after the same letter, "haha" and "the the" shapes.
        // "aa": typed before the existing "a" (prev "a", caret 1 of 2).
        assert_eq!(
            inferred_replacement("aa", &(1..1), "a", 2, 1, 1),
            Some((0..0, "a".to_owned(), 1..1))
        );
        // "aa": typed after the existing "a" (the common branch).
        assert_eq!(
            inferred_replacement("aa", &(1..1), "a", 2, 2, 2),
            Some((0..1, "aa".to_owned(), 2..2))
        );
        // "aaa" -> "aaaa": typed inside, between the first and second "a".
        assert_eq!(
            inferred_replacement("aaaa", &(3..3), "a", 4, 2, 2),
            Some((0..1, "aa".to_owned(), 2..2))
        );
        // "haha": "h" typed before the existing "ha" word.
        assert_eq!(
            inferred_replacement("hha", &(1..1), "h", 2, 1, 1),
            Some((0..0, "h".to_owned(), 1..1))
        );
        // "haha": "h" typed inside, before the last "a".
        assert_eq!(
            inferred_replacement("hahha", &(3..3), "h", 4, 4, 4),
            Some((0..3, "hahh".to_owned(), 4..4))
        );
        // "the the": "t" typed at the second word's start, before its "t".
        assert_eq!(
            inferred_replacement("the tthe", &(5..5), "t", 6, 5, 5),
            Some((4..4, "t".to_owned(), 1..1))
        );
        // "the the": "h" typed after that "t", before the word's own "h".
        assert_eq!(
            inferred_replacement("the thhe", &(6..6), "h", 7, 6, 6),
            Some((4..5, "th".to_owned(), 2..2))
        );
        // A two-letter commit before the same two letters ("in" + "indigo").
        assert_eq!(
            inferred_replacement("inindigo", &(2..2), "in", 4, 2, 2),
            Some((0..0, "in".to_owned(), 2..2))
        );
    }

    #[test]
    fn deletion_plus_insertion_and_non_word_insertions_stay_plain() {
        use super::{utf16_diff, utf16_len};
        // Deletion plus insertion in one snapshot is not a pure insertion:
        // the range is non-empty, so no inference (the plain diff applies).
        assert_eq!(inferred_replacement("adc", &(1..2), "d", 2, 2, 2), None);
        // Coalesced autocorrect shape: "tommorow" -> "tomorrow " diffs to
        // replacing "morow" with "orrow ", also not a pure insertion.
        let (range, inserted) = utf16_diff("tommorow", "tomorrow ");
        assert_eq!(
            inferred_replacement(
                "tomorrow ",
                &range,
                &inserted,
                range.start + utf16_len(&inserted),
                9,
                9,
            ),
            None
        );
        // Emoji (with or without a skin-tone modifier, in a ZWJ sequence) and
        // combining marks are not word chars here: they stay plain, so the
        // editor splices them at the diff range instead of marking a word.
        for (prev, snap) in [
            ("a\u{1F600}", "a\u{1F600}\u{1F601}"),
            ("a\u{1F44D}", "a\u{1F44D}\u{1F3FD}"),
            ("a", "a\u{1F468}\u{200D}\u{1F469}"),
            ("e", "e\u{301}"),
        ] {
            let (range, inserted) = utf16_diff(prev, snap);
            let end = range.start + utf16_len(&inserted);
            assert_eq!(
                inferred_replacement(snap, &range, &inserted, end, end, end),
                None,
                "prev={prev:?} snap={snap:?}"
            );
        }
    }

    #[test]
    fn cjk_commits_infer_over_the_word_run() {
        use super::utf16_len;
        // Kana are alphanumeric here: a plain kana commit infers the kana run
        // ending at the caret (BMP chars are one UTF-16 unit each).
        assert_eq!(
            inferred_replacement("あいう", &(2..2), "う", 3, 3, 3),
            Some((0..2, "あいう".to_owned(), 3..3))
        );
        // A kana typed before the same kana places by the caret.
        assert_eq!(
            inferred_replacement("あああ", &(2..2), "あ", 3, 1, 1),
            Some((0..0, "あ".to_owned(), 1..1))
        );
        // A kanji commit likewise infers the run so far.
        assert_eq!(
            inferred_replacement("你好吗", &(2..2), "吗", 3, 3, 3),
            Some((0..2, "你好吗".to_owned(), 3..3))
        );
        assert_eq!(utf16_len("あいう"), 3);
    }

    #[test]
    fn caret_far_from_the_change_stays_plain() {
        // Caret past the inserted text's end plus the next char: the caret
        // candidate start (2) is after the diff start (1), so no placement.
        assert_eq!(inferred_replacement("aab", &(1..1), "a", 2, 3, 3), None);
        // Text ending at the caret is not the inserted text.
        assert_eq!(inferred_replacement("abayx", &(2..2), "ay", 4, 3, 3), None);
        // Caret inside a surrogate pair (mid-emoji) cannot place anything.
        assert_eq!(
            inferred_replacement("a\u{1F600}b", &(3..3), "b", 4, 2, 2),
            None
        );
        // Caret past the text, and a non-collapsed selection, stay plain.
        assert_eq!(inferred_replacement("ab", &(1..1), "b", 2, 5, 5), None);
        assert_eq!(inferred_replacement("aa", &(1..1), "a", 2, 1, 2), None);
    }

    #[test]
    fn a_caret_coincidence_without_reproduction_stays_plain() {
        // Round-7 review blocker 1 counterexample: previous "abxz",
        // snapshot "abxabz", diff (3..3, "ab"), caret at 2. The text at
        // the caret is "ab", so the bare candidate check placed the
        // insertion at 0 and applying it gave "ababxz". The suffix after
        // the caret ("xabz") is not the skipped text plus the diff tail
        // ("abx" + "z"), so no inference: plain applies at the diff
        // range, which always reproduces the snapshot.
        let got = inferred_replacement("abxabz", &(3..3), "ab", 5, 2, 2);
        assert_eq!(got, None);
        // A rotated multi-character insertion: typing "te" before "the"
        // diffs as insertion "et" at 11, caret at 12. The snapshot's own
        // slice at the caret ("te" at 10) is what was typed, and placing
        // it there reproduces the snapshot — inference over the word.
        let got = inferred_replacement("the rdaewvtethe the", &(11..11), "et", 13, 12, 12);
        assert_eq!(got, Some((4..10, "rdaewvte".to_owned(), 8..8)));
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
mod caret_placement_roundtrip_tests {
    //! Round-7 review: plain commits through the real dispatch machine and
    //! a faithful editor model (the range-trusting contract of
    //! `replace_and_mark_text_in_range` and the mark rules of
    //! `replace_text_in_range`, in UTF-16 units). The editor must equal the
    //! keyboard's text and caret after every delivery: insertions only in
    //! `random_letter_by_letter_plain_commits_match_keyboard` (the recorded
    //! Gboard flow), then the full op mix in
    //! `random_keyboard_ops_match_keyboard` and its long ignored forms.
    //! The op mix follows the recorded Pixel ledgers (commitText per
    //! letter, deleteSurroundingText autocorrect as its own delivery,
    //! commitCompletion suggestions, setSelection, stale generations
    //! dropped/rebased after pushes) plus the shapes those ledgers do
    //! not reach but other IMEs deliver (a composing region kept over
    //! commits and finished by one commit, a commit coalesced with a
    //! caret move, a selection replaced by typing, a phrase committed
    //! at once). Crossed edits with a diverged editor (hardware-key
    //! edits racing IME snapshots) stay covered by the deterministic
    //! dispatch tests (`crossed_edit_*`); this harness's editor never
    //! diverges on its own, so it cannot reach that path honestly. Its
    //! editor transforms (Markdown/typographic shortcuts on unmark) are
    //! likewise not modelled, and its text is a single block, so block
    //! splits (Enter, pasted newlines) are out of scope here.
    use super::{AfterEdit, ImeAction, ImeDispatch, ImeSnapshot, utf16_len};
    use std::ops::Range;

    fn splice16(text: &str, range: Range<usize>, ins: &str) -> String {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let end = range.end.min(units.len());
        let start = range.start.min(end);
        units.splice(start..end, ins.encode_utf16());
        String::from_utf16(&units).unwrap_or_default()
    }

    fn insert16(text: &str, at: usize, ins: &str) -> String {
        splice16(text, at..at, ins)
    }

    #[derive(Default)]
    struct MarkEditor {
        text: String,
        mark: Option<Range<usize>>,
        caret: usize,
    }

    impl MarkEditor {
        fn apply_mark(&mut self, range: Range<usize>, composed: &str, sel_start: usize) {
            // Editor contract (apps/delu-pad/src/editor/view.rs
            // `replace_and_mark_text_in_range`): an explicit range from the
            // platform wins over the editor's live mark, and the mark then
            // follows the applied range. On the Android newest-generation
            // path the machine range is in editor coordinates (its text
            // equals the editor's), and the keyboard's snapshot is the one
            // truth; the live mark is only the fallback when no range
            // arrives (Windows/Linux/web pass `None`).
            let mut r = range;
            let len = utf16_len(&self.text);
            r.end = r.end.min(len);
            r.start = r.start.min(r.end);
            self.text = splice16(&self.text, r.clone(), composed);
            self.mark = (!composed.is_empty()).then(|| r.start..r.start + utf16_len(composed));
            self.caret = r.start + sel_start;
        }

        fn apply_plain(&mut self, range: Range<usize>, ins: &str) {
            if let Some(m) = self.mark.clone() {
                let len = utf16_len(&self.text);
                if range.start == m.end && range.end == m.end {
                    // Pure insertion at the mark end commits the word.
                    self.mark = None;
                } else if ins.is_empty()
                    && range.end == m.end
                    && range.start >= m.start
                    && range.start < m.end
                {
                    // Backspace into the mark shrinks it.
                    let cut = range.start.min(len);
                    self.text = splice16(&self.text, range, ins);
                    self.mark = (cut > m.start).then_some(m.start..cut);
                    self.caret = cut;
                    return;
                } else if range == m {
                    self.mark = None;
                } else if range.end <= m.start {
                    let delta = utf16_len(ins) as isize - (range.end - range.start) as isize;
                    self.text = splice16(&self.text, range.clone(), ins);
                    self.mark = Some(
                        ((m.start as isize + delta) as usize)..((m.end as isize + delta) as usize),
                    );
                    self.caret = range.start + utf16_len(ins);
                    return;
                } else if range.start >= m.end {
                    // Disjoint after the mark: the mark stays.
                    self.text = splice16(&self.text, range.clone(), ins);
                    self.caret = range.start + utf16_len(ins);
                    return;
                } else {
                    // Inside or covering the mark: the mark is gone.
                    self.mark = None;
                }
            }
            self.text = splice16(&self.text, range.clone(), ins);
            self.caret = range.start + utf16_len(ins);
        }
    }

    struct RoundTrip {
        machine: ImeDispatch,
        editor: MarkEditor,
        keyboard: String,
        kcaret: usize,
        generation: u64,
    }

    impl RoundTrip {
        fn new(initial: &str, caret16: usize) -> Self {
            let mut rt = RoundTrip {
                machine: ImeDispatch::default(),
                editor: MarkEditor {
                    text: initial.to_owned(),
                    mark: None,
                    caret: caret16,
                },
                keyboard: initial.to_owned(),
                kcaret: caret16,
                generation: 0,
            };
            rt.deliver();
            rt
        }

        /// One snapshot of the keyboard buffer as it now stands (plain
        /// commit per letter: no compose span, caret after the insertion).
        fn deliver(&mut self) {
            let snap = ImeSnapshot {
                text: self.keyboard.clone(),
                selection: self.kcaret..self.kcaret,
                compose: None,
                generation: self.generation,
            };
            self.deliver_snap(snap, false);
        }

        /// Deliver an explicit snapshot. `allow_push_drop` permits the
        /// crossed/stale path's PushEditorDrop (the window pushes the
        /// editor state and the edit is dropped — the stale-echo shape);
        /// on the current-generation path a push-drop is a bug here.
        fn deliver_snap(&mut self, snap: ImeSnapshot, allow_push_drop: bool) {
            let action =
                self.machine
                    .on_snapshot(snap.clone(), &self.editor.text, true, false, true);
            match &action {
                ImeAction::ApplyMark {
                    range,
                    composed,
                    selection,
                } => {
                    self.editor
                        .apply_mark(range.clone(), composed, selection.start);
                }
                ImeAction::ApplyPlain { range, inserted }
                | ImeAction::ApplyCrossed { range, inserted } => {
                    self.editor.apply_plain(range.clone(), inserted);
                }
                ImeAction::UnmarkOnly => self.editor.mark = None,
                ImeAction::Drop | ImeAction::SetBaseline => {}
                ImeAction::PushEditorDrop(r) => {
                    assert!(allow_push_drop, "push-editor drop {r:?} snap={snap:?}");
                    // The window pushes the editor state; the dropped edit
                    // never lands and the keyboard buffer becomes the editor's.
                    let editor_snap = ImeSnapshot {
                        text: self.editor.text.clone(),
                        selection: self.editor.caret..self.editor.caret,
                        compose: None,
                        generation: 0,
                    };
                    self.generation = self.machine.note_push(editor_snap);
                    self.keyboard = self.editor.text.clone();
                    self.kcaret = self.editor.caret;
                    return;
                }
            }
            let editor_snap = ImeSnapshot {
                text: self.editor.text.clone(),
                selection: self.editor.caret..self.editor.caret,
                compose: None,
                generation: 0,
            };
            if self.machine.finish_edit(&editor_snap) == AfterEdit::PushEditor {
                // The window pushes the editor state; the keyboard buffer
                // is overwritten with it (divergence made permanent).
                self.generation = self.machine.note_push(editor_snap);
                self.keyboard = self.editor.text.clone();
                self.kcaret = self.editor.caret;
            } else {
                self.keyboard = snap.text.clone();
                self.kcaret = snap.selection.start;
            }
        }

        /// One composing letter: the compose span (kept across commits, as
        /// finishComposingText-ledgers and non-Gboard IMEs do) grows by the
        /// letter at the caret, which sits at the span's end.
        fn compose_type(&mut self, ch: char, span_start: usize) {
            self.keyboard = insert16(&self.keyboard, self.kcaret, &ch.to_string());
            self.kcaret += ch.len_utf16();
            let snap = ImeSnapshot {
                text: self.keyboard.clone(),
                selection: self.kcaret..self.kcaret,
                compose: Some(span_start..self.kcaret),
                generation: self.generation,
            };
            self.deliver_snap(snap, false);
        }

        /// Same composing text, caret moved inside the span (a conversion
        /// cursor, as Japanese IMEs deliver): a selection-only delivery
        /// inside the composition. The keyboard caret itself does not move.
        fn compose_cursor(&mut self, span: Range<usize>, sel16: usize) {
            let snap = ImeSnapshot {
                text: self.keyboard.clone(),
                selection: sel16..sel16,
                compose: Some(span.clone()),
                generation: self.generation,
            };
            self.deliver_snap(snap, false);
            // deliver_snap settled the keyboard caret to the snapshot's;
            // the real buffer's caret stays at the span end.
            self.kcaret = span.end;
        }

        /// Commit the composing span: one delivery, compose cleared, the
        /// span replaced by the committed text, caret after it.
        fn compose_commit(&mut self, span: Range<usize>, committed: &str) {
            self.keyboard = splice16(&self.keyboard, span.clone(), committed);
            self.kcaret = span.start + utf16_len(committed);
            self.deliver();
        }

        /// Autocorrect as two deliveries (deleteSurroundingText, then
        /// commitText — the recorded Gboard shape): delete the span, then
        /// insert the correction at its start.
        fn two_step_replace(&mut self, span: Range<usize>, replacement: &str) {
            self.keyboard = splice16(&self.keyboard, span.clone(), "");
            self.kcaret = span.start;
            self.deliver();
            self.keyboard = insert16(&self.keyboard, self.kcaret, replacement);
            self.kcaret += utf16_len(replacement);
            self.deliver();
        }

        /// A commit and a caret move in one delivery (commitText with a
        /// cursor position, or a setSelection coalesced into the same
        /// snapshot between polls): text inserted at the caret, selection
        /// ends at `new_sel16` in the new text.
        fn commit_move(&mut self, ins: &str, new_sel16: usize) {
            self.keyboard = insert16(&self.keyboard, self.kcaret, ins);
            self.kcaret = new_sel16;
            self.deliver();
        }

        /// Replace a selected range by typing (one delivery: the selected
        /// text is deleted and the typed text inserted, caret after it).
        fn selection_replace(&mut self, sel: Range<usize>, ins: &str) {
            self.keyboard = splice16(&self.keyboard, sel.clone(), ins);
            self.kcaret = sel.start + utf16_len(ins);
            self.deliver();
        }

        /// Caret moved on the keyboard side only (setSelection): a
        /// selection-only delivery. The editor is not notified — its
        /// caret and live mark stay where they were.
        fn ime_move(&mut self, pos16: usize) {
            self.kcaret = pos16;
            self.deliver();
        }

        /// The window pushes the editor state to the IME as the new
        /// baseline generation (the resync after a caret divergence):
        /// the keyboard buffer and caret become the editor's.
        fn resync_push(&mut self) {
            // Every editor push in window.rs carries `compose: None`
            // (editor_state and the dispatch push alike; resync_ime even
            // bails while the baseline is composing), so a pushed
            // baseline never carries a stale compose span into
            // compose_replacement's prev_compose.
            let snap = ImeSnapshot {
                text: self.editor.text.clone(),
                selection: self.editor.caret..self.editor.caret,
                compose: None,
                generation: 0,
            };
            self.generation = self.machine.note_push(snap);
            self.keyboard = self.editor.text.clone();
            self.kcaret = self.editor.caret;
        }

        fn type_batch(&mut self, batch: &str) {
            for ch in batch.chars() {
                self.keyboard = insert16(&self.keyboard, self.kcaret, &ch.to_string());
                self.kcaret += ch.len_utf16();
            }
            self.deliver();
        }

        /// Caret moved by tap in the editor: both carets move, the live
        /// mark clears (the editor's caret-move paths drop it), and a
        /// selection-only snapshot follows.
        fn tap(&mut self, pos16: usize) {
            self.editor.caret = pos16;
            self.editor.mark = None;
            self.kcaret = pos16;
            self.deliver();
        }

        fn backspace(&mut self) {
            let Some(len) = prev_char_len16(&self.keyboard, self.kcaret) else {
                return;
            };
            self.keyboard = splice16(&self.keyboard, self.kcaret - len..self.kcaret, "");
            self.kcaret -= len;
            self.deliver();
        }

        fn delete_forward(&mut self) {
            let Some(len) = next_char_len16(&self.keyboard, self.kcaret) else {
                return;
            };
            self.keyboard = splice16(&self.keyboard, self.kcaret..self.kcaret + len, "");
            self.deliver();
        }

        /// Autocorrect / suggestion: the word at the caret (caret at its
        /// end, as when a word was just typed) is replaced in one
        /// delivery. The replacement differs at both ends, so the diff is
        /// the whole word span. Returns false when no word is there.
        fn replace_word(&mut self, replacement: &str) -> bool {
            let Some((span, _word)) = word_span16(&self.keyboard, self.kcaret) else {
                return false;
            };
            if span.end != self.kcaret {
                return false;
            }
            self.keyboard = splice16(&self.keyboard, span.clone(), replacement);
            self.kcaret = span.start + utf16_len(replacement);
            self.deliver();
            true
        }

        /// Hide then show: the dispatch baseline is forgotten
        /// (`ime_dispatch.hide()`) and the reconnect pushes the editor
        /// state (always `compose: None`) as the new baseline generation;
        /// the keyboard buffer becomes the editor's. The editor's live
        /// mark itself survives a hide in the real window (no unmark call
        /// at the hide sites), so it is kept here too: range-trusting
        /// ApplyMark ignores it and the plain path's mark rules handle it.
        fn hide_show(&mut self) {
            let snap = ImeSnapshot {
                text: self.editor.text.clone(),
                selection: self.editor.caret..self.editor.caret,
                compose: None,
                generation: 0,
            };
            self.generation = self.machine.note_push(snap);
            self.keyboard = self.editor.text.clone();
            self.kcaret = self.editor.caret;
        }
    }

    fn prev_char_len16(text: &str, caret16: usize) -> Option<usize> {
        let mut units = 0usize;
        for c in text.chars() {
            let l = c.len_utf16();
            if units + l == caret16 {
                return Some(l);
            }
            if units >= caret16 {
                return None;
            }
            units += l;
        }
        None
    }

    fn next_char_len16(text: &str, caret16: usize) -> Option<usize> {
        let mut units = 0usize;
        for c in text.chars() {
            if units == caret16 {
                return Some(c.len_utf16());
            }
            units += c.len_utf16();
        }
        None
    }

    /// The alphanumeric/apostrophe word span touching `caret16`, in UTF-16
    /// units of `text`, with the word itself.
    fn word_span16(text: &str, caret16: usize) -> Option<(Range<usize>, String)> {
        let word_char = |c: char| c.is_alphanumeric() || c == '\'';
        let chars: Vec<char> = text.chars().collect();
        let mut cum: Vec<usize> = Vec::with_capacity(chars.len() + 1);
        let mut u = 0usize;
        cum.push(0);
        for c in &chars {
            u += c.len_utf16();
            cum.push(u);
        }
        let ix = cum.iter().position(|&x| x == caret16)?;
        let mut s = ix;
        while s > 0 && word_char(chars[s - 1]) {
            s -= 1;
        }
        let mut e = ix;
        while e < chars.len() && word_char(chars[e]) {
            e += 1;
        }
        if s == e {
            return None;
        }
        Some((cum[s]..cum[e], chars[s..e].iter().collect()))
    }

    fn run_word(initial: &str, caret16: usize, word: &str, expected: &str) {
        let mut rt = RoundTrip::new(initial, caret16);
        let mut intent = initial.to_owned();
        let mut icaret = caret16;
        for ch in word.chars() {
            intent = insert16(&intent, icaret, &ch.to_string());
            icaret += ch.len_utf16();
            rt.type_batch(&ch.to_string());
            assert_eq!(
                rt.editor.text, rt.keyboard,
                "editor diverged from keyboard typing {word:?} into {initial:?} at {caret16}"
            );
        }
        assert_eq!(rt.editor.text, expected, "word {word:?} into {initial:?}");
        assert_eq!(intent, expected);
    }

    #[test]
    fn phone_shapes_letter_by_letter() {
        // Round 7, swnote4: "timbe" typed before the existing "e46".
        run_word("pwnot timbe46", 10, "er", "pwnot timbere46");
        // Round 7, swhome9: "Juniper" typed before "indigo".
        run_word("indigo", 0, "Juniper", "Juniperindigo");
        // Repeated letters and words at assorted carets.
        run_word("a", 0, "aa", "aaa");
        run_word("aaa", 1, "a", "aaaa");
        run_word("haha", 3, "h", "hahha");
        run_word("the the", 4, "the", "the thethe");
        run_word("mississippi", 4, "miss", "missmississippi");
    }

    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 32) as usize) % n
        }
    }

    fn char_boundary16(text: &str, char_ix: usize) -> usize {
        text.char_indices()
            .nth(char_ix)
            .map_or_else(|| utf16_len(text), |(b, _)| utf16_len(&text[..b]))
    }

    #[test]
    fn random_letter_by_letter_plain_commits_match_keyboard() {
        let fragments = [
            "aa",
            "haha",
            "the",
            "timber",
            "indigo",
            "juniper",
            "a",
            "abab",
            "the the",
            "mississippi",
            "bookkeeper",
            "zzz",
            "e",
            "あい",
            "你好",
            "x\u{1F600}y",
            "don't",
        ];
        let letters: Vec<char> = "aaaeehhttinopsbmkjrzdgcfvwlxyu '".chars().collect();
        let extras = ["\u{1F600}", "あ", "う", "漢", "字", "e\u{301}"];
        for seed in 0..240u64 {
            let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1));
            let mut initial = String::new();
            for _ in 0..=rng.below(2) {
                if !initial.is_empty() && rng.below(2) == 0 {
                    initial.push(' ');
                }
                initial.push_str(fragments[rng.below(fragments.len())]);
            }
            let nchars = initial.chars().count();
            let caret16 = char_boundary16(&initial, rng.below(nchars + 1));
            let mut rt = RoundTrip::new(&initial, caret16);
            let mut intent = initial.clone();
            let mut icaret = caret16;
            let steps = 1 + rng.below(36);
            for _ in 0..steps {
                // One letter (or one emoji/CJK char) per snapshot: the
                // commit-per-letter flow. The caret always ends right after
                // it, as a plain commit leaves it.
                let mut batch = String::new();
                if rng.below(12) == 0 {
                    batch.push_str(extras[rng.below(extras.len())]);
                } else {
                    batch.push(letters[rng.below(letters.len())]);
                }
                for ch in batch.chars() {
                    intent = insert16(&intent, icaret, &ch.to_string());
                    icaret += ch.len_utf16();
                }
                rt.type_batch(&batch);
                assert_eq!(
                    rt.editor.text, intent,
                    "seed={seed} initial={initial:?} caret={caret16} batch={batch:?} keyboard={:?}",
                    rt.keyboard
                );
            }
            assert_eq!(rt.editor.text, intent, "seed={seed} initial={initial:?}");
        }
    }

    /// One seeded run of the full op mix. `intent` mirrors the keyboard
    /// ops independently; after every step the editor must equal the
    /// keyboard text with the caret in the same place. The seed (and the
    /// recent-op trace) prints on any failure.
    fn run_random_ops(seed: u64, steps: usize) -> usize {
        use std::collections::VecDeque;
        let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(97));
        let fragments = [
            "aa", "haha", "the", "timber", "indigo", "juniper", "a", "abab", "the the",
            "mississippi", "bookkeeper", "zzz", "e", "x\u{1F600}y", "don't",
        ];
        let letters: Vec<char> = "aaaeehhttinopsbmkjrzdgcfvwlxyu".chars().collect();
        let extras = ["\u{1F600}", "e\u{301}", "\u{301}", "あ", "漢", "字", "う"];
        let corrections = ["zebra", "apple", "omega", "harbor", "timber", "bogus", "willow"];
        let mut initial = String::new();
        for _ in 0..=rng.below(2) {
            if !initial.is_empty() && rng.below(2) == 0 {
                initial.push(' ');
            }
            initial.push_str(fragments[rng.below(fragments.len())]);
        }
        let nchars = initial.chars().count();
        let caret16 = char_boundary16(&initial, rng.below(nchars + 1));
        let mut rt = RoundTrip::new(&initial, caret16);
        let mut intent = initial.clone();
        let mut icaret = caret16;
        let mut trace: VecDeque<String> = VecDeque::new();
        for step in 0..steps {
            let overlong = utf16_len(&intent) > 160;
            let roll = if overlong { 55 + rng.below(45) } else { rng.below(122) };
            let mut desc = String::new();
            // Ops that can legitimately leave the editor caret where the
            // diff landed it (a coalesced caret move, a replacement
            // commit sharing a suffix): the window resync then pushes
            // the editor caret to the IME, modelled below.
            let mut caret_checked = true;
            match roll {
                0..=34 => {
                    let ch = letters[rng.below(letters.len())];
                    desc.push_str(&format!("type {ch:?}"));
                    intent = insert16(&intent, icaret, &ch.to_string());
                    icaret += ch.len_utf16();
                    rt.type_batch(&ch.to_string());
                }
                35..=44 => {
                    desc.push_str("type space");
                    intent = insert16(&intent, icaret, " ");
                    icaret += 1;
                    rt.type_batch(" ");
                }
                45..=54 => {
                    let n = 2 + rng.below(3);
                    let batch: String =
                        (0..n).map(|_| letters[rng.below(letters.len())]).collect();
                    desc.push_str(&format!("commit {batch:?}"));
                    for ch in batch.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                    }
                    rt.type_batch(&batch);
                }
                55..=64 => {
                    desc.push_str("backspace");
                    if let Some(len) = prev_char_len16(&intent, icaret) {
                        intent = splice16(&intent, icaret - len..icaret, "");
                        icaret -= len;
                    }
                    rt.backspace();
                }
                65..=69 => {
                    desc.push_str("delete-forward");
                    if let Some(len) = next_char_len16(&intent, icaret) {
                        intent = splice16(&intent, icaret..icaret + len, "");
                    }
                    rt.delete_forward();
                }
                70..=74 => {
                    let extra = extras[rng.below(extras.len())];
                    desc.push_str(&format!("extra {extra:?}"));
                    for ch in extra.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                    }
                    rt.type_batch(extra);
                }
                75..=79 => {
                    let extra = extras[rng.below(extras.len())];
                    desc.push_str(&format!("extra {extra:?}"));
                    for ch in extra.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                    }
                    rt.type_batch(extra);
                }
                80..=89 => {
                    let kind = if roll < 85 { "autocorrect" } else { "suggestion" };
                    desc.push_str(kind);
                    let applied = word_span16(&intent, icaret).and_then(|(span, word)| {
                        if span.end != icaret {
                            return None;
                        }
                        let first = word.chars().next()?;
                        let last = word.chars().last()?;
                        let cand = (0..corrections.len())
                            .map(|i| {
                                corrections[(rng.below(corrections.len()) + i) % corrections.len()]
                            })
                            .find(|c| {
                                let mut cs = c.chars();
                                cs.next() != Some(first) && c.chars().last() != Some(last)
                            })?;
                        intent = splice16(&intent, span.clone(), cand);
                        icaret = span.start + utf16_len(cand);
                        Some(cand)
                    });
                    let done = applied.is_some_and(|cand| rt.replace_word(cand));
                    assert_eq!(done, applied.is_some(), "seed={seed} step={step} {desc}: intent/keyboard span disagreement");
                }
                90..=94 => {
                    let n = intent.chars().count();
                    let pos = char_boundary16(&intent, rng.below(n + 1));
                    desc.push_str(&format!("tap caret {pos}"));
                    icaret = pos;
                    rt.tap(pos);
                }
                95..=99 => {
                    desc.push_str("hide-show");
                    rt.hide_show();
                }
                100..=104 => {
                    // A composing region kept over several letters, then
                    // finished by one commit (same word, a correction, or
                    // a CJK conversion). Sometimes the caret sits inside
                    // the span between letters (a conversion cursor).
                    caret_checked = false;
                    let composed: String = (0..(2 + rng.below(4)))
                        .map(|_| letters[rng.below(letters.len())])
                        .collect();
                    let committed: String = match rng.below(3) {
                        0 => composed.clone(),
                        1 => corrections[rng.below(corrections.len())].to_owned(),
                        _ => ["\u{4F60}\u{597D}", "\u{6F22}\u{5B57}", "\u{3042}\u{3044}\u{3046}"]
                            [rng.below(3)]
                            .to_owned(),
                    };
                    desc.push_str(&format!("compose {composed:?}->{committed:?}"));
                    let span_start = icaret;
                    let mut composed_len = 0usize;
                    for ch in composed.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                        composed_len += ch.len_utf16();
                        rt.compose_type(ch, span_start);
                        assert_eq!(
                            rt.editor.text, intent,
                            "seed={seed} step={step} compose letter {ch:?} editor={:?} keyboard={:?} mark={:?}",
                            rt.editor.text, rt.keyboard, rt.editor.mark,
                        );
                    }
                    if rng.below(2) == 0 {
                        rt.compose_cursor(span_start..span_start + composed_len, span_start);
                        assert_eq!(
                            rt.editor.text, intent,
                            "seed={seed} step={step} compose cursor editor={:?} keyboard={:?} mark={:?}",
                            rt.editor.text, rt.keyboard, rt.editor.mark,
                        );
                    }
                    intent = splice16(&intent, span_start..icaret, &committed);
                    icaret = span_start + utf16_len(&committed);
                    rt.compose_commit(span_start..span_start + composed_len, &committed);
                    assert_eq!(
                        rt.editor.text, intent,
                        "seed={seed} step={step} compose commit editor={:?} keyboard={:?} mark={:?}",
                        rt.editor.text, rt.keyboard, rt.editor.mark,
                    );
                }
                105..=108 => {
                    // Autocorrect as two deliveries: deleteSurroundingText
                    // takes the word, commitText brings the correction.
                    desc.push_str("autocorrect-2step");
                    let applied = word_span16(&intent, icaret).and_then(|(span, word)| {
                        if span.end != icaret {
                            return None;
                        }
                        let cand = corrections[rng.below(corrections.len())];
                        if cand == word {
                            return None;
                        }
                        intent = splice16(&intent, span.clone(), "");
                        icaret = span.start;
                        intent = insert16(&intent, icaret, cand);
                        icaret += utf16_len(cand);
                        Some((span, cand))
                    });
                    match applied {
                        Some((span, cand)) => rt.two_step_replace(span, cand),
                        None => {
                            intent = insert16(&intent, icaret, "a");
                            icaret += 1;
                            rt.type_batch("a");
                        }
                    }
                }
                109..=112 => {
                    // A commit coalesced with a caret move in one delivery.
                    caret_checked = false;
                    let ins: String = (0..(1 + rng.below(2)))
                        .map(|_| letters[rng.below(letters.len())])
                        .collect();
                    for ch in ins.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                    }
                    let n = intent.chars().count();
                    let new_sel = char_boundary16(&intent, rng.below(n + 1));
                    desc.push_str(&format!("commit-move {ins:?}->{new_sel}"));
                    icaret = new_sel;
                    rt.commit_move(&ins, new_sel);
                }
                113..=115 => {
                    // Behind-newest generations after a push: a stale echo
                    // (the base text redelivered: dropped) or a genuine
                    // edit built on the pre-push buffer (rebased crossed).
                    if rng.below(2) == 0 {
                        desc.push_str("stale-echo");
                        rt.hide_show();
                        let snap = ImeSnapshot {
                            text: rt.keyboard.clone(),
                            selection: rt.kcaret..rt.kcaret,
                            compose: None,
                            generation: rt.generation.saturating_sub(1),
                        };
                        rt.deliver_snap(snap, true);
                    } else {
                        desc.push_str("stale-crossed-type");
                        rt.hide_show();
                        let old_gen = rt.generation - 1;
                        let ch = letters[rng.below(letters.len())];
                        let stale_text = insert16(&rt.keyboard.clone(), rt.kcaret, &ch.to_string());
                        let sel = rt.kcaret + ch.len_utf16();
                        let snap = ImeSnapshot {
                            text: stale_text,
                            selection: sel..sel,
                            compose: None,
                            generation: old_gen,
                        };
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                        rt.deliver_snap(snap, true);
                    }
                }
                116..=118 => {
                    // A selected range replaced by typing, in one delivery.
                    caret_checked = false;
                    let n = intent.chars().count();
                    if n == 0 {
                        desc.push_str("sel-replace (empty) type");
                        intent = insert16(&intent, icaret, "a");
                        icaret += 1;
                        rt.type_batch("a");
                    } else {
                        let s_ix = rng.below(n + 1);
                        let e_ix = (s_ix + 1 + rng.below(3)).min(n);
                        let sel_start = char_boundary16(&intent, s_ix);
                        let sel_end = char_boundary16(&intent, e_ix);
                        let ins: String = (0..(1 + rng.below(3)))
                            .map(|_| letters[rng.below(letters.len())])
                            .collect();
                        desc.push_str(&format!("sel-replace {sel_start}..{sel_end} {ins:?}"));
                        intent = splice16(&intent, sel_start..sel_end, &ins);
                        icaret = sel_start + utf16_len(&ins);
                        rt.selection_replace(sel_start..sel_end, &ins);
                    }
                }
                119..=120 => {
                    // A phrase committed at once (gesture typing, dictation,
                    // a paste): spaces and punctuation inside one delivery.
                    let phrases = [
                        "harbor light",
                        "don't stop.",
                        "a, b: c",
                        "timber! Yang?",
                        "e-mail me at 5",
                    ];
                    let phrase = phrases[rng.below(phrases.len())];
                    desc.push_str(&format!("phrase {phrase:?}"));
                    for ch in phrase.chars() {
                        intent = insert16(&intent, icaret, &ch.to_string());
                        icaret += ch.len_utf16();
                    }
                    rt.type_batch(phrase);
                }
                121 => {
                    // Caret moved on the keyboard side only (setSelection),
                    // editor mark and caret untouched, then a letter typed
                    // before any resync runs.
                    let n = intent.chars().count();
                    let pos = char_boundary16(&intent, rng.below(n + 1));
                    let ch = letters[rng.below(letters.len())];
                    desc.push_str(&format!("ime-move {pos} type {ch:?}"));
                    icaret = pos;
                    rt.ime_move(pos);
                    intent = insert16(&intent, icaret, &ch.to_string());
                    icaret += ch.len_utf16();
                    rt.type_batch(&ch.to_string());
                }
                _ => {
                    desc.push_str("backspace-fallback");
                    if let Some(len) = prev_char_len16(&intent, icaret) {
                        intent = splice16(&intent, icaret - len..icaret, "");
                        icaret -= len;
                    }
                    rt.backspace();
                }
            }
            trace.push_back(format!("{step}:{desc}"));
            if trace.len() > 24 {
                trace.pop_front();
            }
            if !caret_checked && rt.editor.caret != icaret {
                // The window resync pushes the editor caret to the IME;
                // typing continues from there.
                rt.resync_push();
                icaret = rt.editor.caret;
            }
            assert!(
                rt.editor.text == intent
                    && rt.keyboard == intent
                    && rt.editor.caret == icaret
                    && rt.kcaret == icaret,
                "seed={seed} step={step} op={desc}\n trace tail: {trace:?}\n editor={:?}@{} keyboard={:?}@{} intent={:?}@{} mark={:?}",
                rt.editor.text,
                rt.editor.caret,
                rt.keyboard,
                rt.kcaret,
                intent,
                icaret,
                rt.editor.mark,
            );
        }
        steps
    }

    #[test]
    fn random_keyboard_ops_match_keyboard() {
        // Short form, fixed seeds, in every normal run.
        let mut total = 0usize;
        for seed in 0..48u64 {
            total += run_random_ops(seed, 220);
        }
        assert!(total >= 10_000, "short ops run steps: {total}");
    }

    /// Long acceptance form (ignored by default): 64 seeds × 16384 steps
    /// = 1,048,576 steps of the full op mix. Run with:
    /// `target/ime-host/ime_edit --ignored --nocapture` after building by
    /// `scripts/test-android-ime.sh` (or that script's rustc line).
    #[test]
    #[ignore = "long random acceptance (1M+ steps); run with --ignored"]
    fn random_keyboard_ops_long_acceptance() {
        let mut total = 0usize;
        for seed in 0..64u64 {
            total += run_random_ops(seed, 16_384);
            eprintln!("seed {seed} ok ({total} steps so far)");
        }
        assert!(total >= 1_000_000, "long ops run steps: {total}");
    }

    /// Second long form on disjoint seeds (round-2 review): another
    /// 64 × 16384 = 1,048,576 steps, seeds 10_000..10_064, so the two
    /// ignored runs together exceed two million steps.
    #[test]
    #[ignore = "long random acceptance B (1M+ steps, seeds 10000..); run with --ignored"]
    fn random_keyboard_ops_long_acceptance_b() {
        let mut total = 0usize;
        for seed in 10_000..10_064u64 {
            total += run_random_ops(seed, 16_384);
            eprintln!("seed {seed} ok ({total} steps so far)");
        }
        assert!(total >= 1_000_000, "long ops run steps: {total}");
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

#[cfg(test)]
mod secret_field_tests {
    //! A masked field (a key, a password) reads as one dot per character, so the keyboard never
    //! gets the characters back from the app. The dispatch must not take that reading for an
    //! edit of the editor's own.
    use super::{AfterEdit, ImeAction, ImeDispatch, ImeSnapshot, text_as_ime, utf16_len};

    fn snap(text: &str, generation: u64) -> ImeSnapshot {
        let end = utf16_len(text);
        ImeSnapshot {
            text: text.to_owned(),
            selection: end..end,
            compose: None,
            generation,
        }
    }

    /// The field as `window.rs` sees it: the real characters, read back as dots.
    #[derive(Default)]
    struct Masked {
        machine: ImeDispatch,
        text: String,
    }

    impl Masked {
        fn read(&self) -> String {
            "\u{2022}".repeat(self.text.chars().count())
        }

        /// One delivery, as `dispatch_text_event` runs it; true when it pushed to the keyboard.
        fn deliver(&mut self, delivery: ImeSnapshot) -> bool {
            let baseline = self.machine.baseline().map(|b| b.text.clone());
            let editor = text_as_ime(self.read(), baseline.as_deref(), true);
            let sent = delivery.text.clone();
            let action = self
                .machine
                .on_snapshot(delivery, &editor, true, false, true);
            let (range, inserted) = match action {
                ImeAction::ApplyPlain { range, inserted }
                | ImeAction::ApplyCrossed { range, inserted } => (range, inserted),
                ImeAction::ApplyMark {
                    range, composed, ..
                } => (range, composed),
                ImeAction::PushEditorDrop(_) => {
                    let read = self.read();
                    self.machine.note_push(snap(&read, 0));
                    return true;
                }
                _ => return false,
            };
            let mut units: Vec<u16> = self.text.encode_utf16().collect();
            let end = range.end.min(units.len());
            units.splice(range.start.min(end)..end, inserted.encode_utf16());
            self.text = String::from_utf16_lossy(&units);
            let read = snap(&text_as_ime(self.read(), Some(&sent), true), 0);
            if self.machine.finish_edit(&read) == AfterEdit::PushEditor {
                self.machine.note_push(read);
                return true;
            }
            false
        }
    }

    const KEY: &str = "sk-ant-api03-abcdefgh9876";

    /// A burst (a hardware keyboard, a script): every delivery is made before any push of the
    /// app's reaches the keyboard, so each holds the typed characters at the first generation.
    #[test]
    fn a_burst_into_a_masked_field_keeps_every_character() {
        let mut field = Masked::default();
        field.deliver(snap("", 0));
        for i in 1..=KEY.len() {
            field.deliver(snap(&KEY[..i], 0));
        }
        assert_eq!(field.text, KEY);
    }

    /// The length is all a masked field can vouch for: a different one is the app's own edit.
    #[test]
    fn a_masked_reading_of_another_length_is_the_apps_edit() {
        let dots = "\u{2022}\u{2022}".to_owned();
        assert_eq!(text_as_ime(dots.clone(), Some("ab"), true), "ab");
        assert_eq!(text_as_ime(dots.clone(), Some("abc"), true), dots);
        assert_eq!(text_as_ime(dots.clone(), Some("ab"), false), dots);
        assert_eq!(text_as_ime(dots.clone(), None, true), dots);
    }

    /// Fast typing: a push of the app's lands on the keyboard `lag` keys after the delivery that
    /// made it, replacing its buffer, so the keys around it are built on one side or the other.
    #[test]
    fn keys_around_a_landing_push_all_arrive() {
        for lag in 0..4 {
            let mut field = Masked::default();
            let (mut buffer, mut generation) = (String::new(), 0_u64);
            let mut landing: Vec<(usize, ImeSnapshot)> = Vec::new();
            let mut queued: std::collections::VecDeque<ImeSnapshot> = Default::default();
            field.deliver(snap("", 0));
            for (i, c) in KEY.chars().enumerate() {
                if let Some(at) = landing.iter().rposition(|(due, _)| *due <= i) {
                    let (_, pushed) = landing[at].clone();
                    (buffer, generation) = (pushed.text, pushed.generation);
                    landing.drain(..=at);
                }
                buffer.push(c);
                queued.push_back(snap(&buffer, generation));
                // the app reads one delivery behind the keyboard
                if queued.len() > 1 {
                    let delivery = queued.pop_front().expect("queued");
                    if field.deliver(delivery) {
                        let read = field.read();
                        landing.push((i + lag, snap(&read, field.machine.newest_gen())));
                    }
                }
            }
            while let Some(delivery) = queued.pop_front() {
                field.deliver(delivery);
            }
            assert_eq!(field.text.chars().count(), KEY.len(), "lag {lag}: {}", field.text);
        }
    }

    /// Typing at a pace: whatever the app pushed reaches the keyboard before the next key.
    #[test]
    fn typing_into_a_masked_field_never_pushes_the_dots_back() {
        let mut field = Masked::default();
        field.deliver(snap("", 0));
        for i in 1..=KEY.len() {
            assert!(!field.deliver(snap(&KEY[..i], 0)), "pushed after {i}");
        }
        assert_eq!(field.text, KEY);
    }
}
