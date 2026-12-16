//! The reader engine: a pure state machine that decides when to review.
//! Time is passed in as milliseconds; nothing here reads a clock.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::gate::{
    Gate, GateInput, GateReason, HeuristicGate, RemoteSignals, automatic_kinds, content_hash,
    with_related_contradiction,
};
use crate::ids::{BlockId, NoteId};
use crate::prompt::BlockText;
use crate::schema::{Confidence, Kind, Severity};
use crate::stop::{Stop, StopSubject};
use crate::text::{has_alphanumeric, words_changed};

const SETTLE_MS: u64 = 20_000;
const SWEEP_MS: u64 = 5 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
const MAX_BLOCKS_PER_RUN: usize = 8;
/// Bound on content hashes of paragraphs already read, kept across block-id
/// changes (a split-off half returns under a new id with its text untouched).
/// Oldest hashes fall out first; the cap keeps this a few hundred KiB at most.
const MAX_REVIEWED_HASHES: usize = 4096;

/// When the reader runs by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mode {
    /// When a paragraph settles.
    #[default]
    AfterParagraph,
    /// A sweep every five minutes while writing.
    Every5Min,
    /// Only when asked.
    Manual,
}

/// User settings for the reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderSettings {
    /// Automatic trigger.
    pub mode: Mode,
    /// Annotations kept per run.
    pub max_per_run: usize,
    /// Annotations kept per block.
    pub max_per_block: usize,
    /// Minimum gap between automatic runs.
    pub cooldown_ms: u64,
    /// Automatic runs allowed per rolling hour.
    pub hourly_cap: u32,
    /// On battery, run only when asked.
    pub on_battery_manual_only: bool,
    /// Kinds the user wants.
    pub enabled_kinds: Vec<Kind>,
    /// Kinds the user has turned off with a switch. Only kinds that have a
    /// switch can be in here; a local run asks for the local-tier kinds
    /// minus these, so the tier kinds without a switch stay on. Cloud runs
    /// read `enabled_kinds` only, unchanged.
    pub disabled_kinds: Vec<Kind>,
    /// Lowest confidence shown from automatic runs.
    pub min_confidence_auto: Confidence,
    /// Stops raised by failures, kept as facts about what was asked
    /// (provider, model, key fingerprint, reason, end). Whether one holds
    /// is worked out when a call would go out, against what it would use
    /// now: changing the model, key or provider ends it by itself. Carried
    /// in settings so a rebuilt engine keeps what is still true. Manual
    /// presses are not blocked by a timed stop (a gone model is refused
    /// separately, in the session).
    pub stops: Vec<crate::Stop>,
    /// Also read on an explicit save (the host calls
    /// [`ReaderEngine::on_save_request`] after a save lands). Additive to `mode`: it fires
    /// in every mode, under the same automatic gates and eligibility rule as a settled run.
    /// Default off (BRIEF §5.2).
    pub on_save: bool,
}

impl Default for ReaderSettings {
    fn default() -> Self {
        Self {
            mode: Mode::AfterParagraph,
            max_per_run: 3,
            max_per_block: 1,
            cooldown_ms: 90_000,
            hourly_cap: 12,
            on_battery_manual_only: true,
            enabled_kinds: Kind::ALL.to_vec(),
            disabled_kinds: Vec::new(),
            stops: Vec::new(),
            min_confidence_auto: Confidence::Medium,
            on_save: false,
        }
    }
}

/// The environment at a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvState {
    /// Window has focus.
    pub focused: bool,
    /// Running on battery.
    pub on_battery: bool,
    /// Low-power mode is on.
    pub low_power: bool,
}

/// One review run: what to send and the limits to apply to the reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunPlan {
    /// Run id, unique within an engine.
    pub run_id: u64,
    /// Note being read.
    pub note_id: NoteId,
    /// Snapshot of the blocks to review.
    pub blocks: Vec<BlockText>,
    /// True when the author asked for it (low confidence is then shown).
    pub manual: bool,
    /// Kinds allowed in the reply: the enabled kinds narrowed by the gate (all enabled kinds on
    /// a manual run).
    pub kinds: Vec<Kind>,
    /// The answering model is local (see [`ProviderKind::is_local`](crate::ProviderKind::is_local)):
    /// only [`LOCAL_TIER_KINDS`](crate::LOCAL_TIER_KINDS) may be shown, whatever `kinds` asks for.
    /// Set by the host, which knows the model; the engine itself never picks a provider.
    pub local_limit: bool,
    /// A scoped check's quote ranges ("Check selection" / "Check from here"): per reviewed
    /// block, the byte range a margin note's quote must overlap to be kept. Empty on an
    /// unscoped run. Set by the host, which knows the selection; checked in
    /// post-processing before the caps, so an out-of-scope quote uses no slot.
    pub allowed: Vec<(BlockId, std::ops::Range<usize>)>,
    /// Cap per run.
    pub max_per_run: usize,
    /// Cap per block.
    pub max_per_block: usize,
    /// Lowest confidence kept on automatic runs.
    pub min_confidence_auto: Confidence,
    /// Lowest severity kept on automatic runs. [`Severity::Minor`] keeps everything; the host
    /// sets it from the model that answers ([`TierModel::min_severity_auto`](crate::TierModel)),
    /// because models rate severity differently.
    pub min_severity_auto: Severity,
    /// When the run started.
    pub started_at_ms: u64,
}

impl RunPlan {
    /// Asks for `contradiction` as well, when an earlier note was retrieved for this run. The
    /// decision gate cannot see earlier notes, so it never asks for the kind; the host calls this
    /// once its retrieval has put a block in `<earlier>`. Only automatic runs need it (a manual
    /// run already asks for every enabled kind). Nothing changes when the kind is not enabled
    /// or already asked for. The list stays in the order of `enabled`.
    ///
    /// ```
    /// use delu_ai::{BlockText, Confidence, Kind, NoteId, RunPlan, Severity};
    /// let mut plan = RunPlan {
    ///     run_id: 1, note_id: NoteId::new("n"), blocks: vec![BlockText::new("b", "Text.")],
    ///     manual: false, kinds: vec![Kind::Fallacy], max_per_run: 3, max_per_block: 1,
    ///     local_limit: false,
    ///     allowed: Vec::new(),
    ///     min_confidence_auto: Confidence::Medium, min_severity_auto: Severity::Minor,
    ///     started_at_ms: 0,
    /// };
    /// plan.request_contradiction(Kind::ALL, true);
    /// assert_eq!(plan.kinds, vec![Kind::Fallacy, Kind::Contradiction]);
    /// ```
    pub fn request_contradiction(&mut self, enabled: &[Kind], found_earlier: bool) {
        if !found_earlier
            || self.manual
            || self.local_limit
            || !enabled.contains(&Kind::Contradiction)
            || self.kinds.contains(&Kind::Contradiction)
        {
            return;
        }
        self.kinds = enabled
            .iter()
            .copied()
            .filter(|k| *k == Kind::Contradiction || self.kinds.contains(k))
            .collect();
    }
}

/// Why a manual request was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// A run is already in flight.
    #[error("a run is already in flight")]
    Busy,
    /// The block is not tracked by the engine.
    #[error("unknown block {0}")]
    UnknownBlock(BlockId),
    /// All requested blocks were empty.
    #[error("nothing to review")]
    NothingToReview,
    /// Every kind is switched off: nothing may be sent, whoever asked.
    #[error("everything Delu looks for is switched off")]
    NoKinds,
    /// A read after filing is held by a gate; the text says which.
    #[error("not now: {0}")]
    NotNow(&'static str),
    /// A read after filing waits for the 90 s spacing; the time is when it ends (ms).
    #[error("wait until {0}")]
    WaitUntil(u64),
}

/// One old block's contribution to a new block's text (char offsets in old block text).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockSpan {
    /// The old block these chars came from.
    pub block_id: BlockId,
    /// Start char offset in the old block's text.
    pub start: usize,
    /// End char offset (exclusive) in the old block's text.
    pub end: usize,
    /// Start char offset in the new block's text.
    pub new_start: usize,
    /// End char offset (exclusive) in the new block's text.
    pub new_end: usize,
}

/// What one sync says about a new/reused block that changed or appeared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockUpdate {
    /// The block in the new parse.
    pub block_id: BlockId,
    /// Its new text.
    pub text: String,
    /// Where its chars came from in the old parse; empty for a fresh block.
    pub from: Vec<BlockSpan>,
    /// True when non-whitespace words were inserted, deleted or replaced.
    pub edited: bool,
}

#[derive(Clone, Debug)]
struct BlockState {
    text: String,
    last_edit_ms: u64,
    cursor_left: bool,
    /// Reviewed text aligned to this block's extent; `None` = never read.
    baseline: Option<String>,
    /// A real word edit happened since the baseline (or on an unread block).
    pending: bool,
}

/// The state machine for one note.
#[derive(Clone)]
pub struct ReaderEngine {
    note_id: NoteId,
    settings: ReaderSettings,
    blocks: BTreeMap<BlockId, BlockState>,
    /// Content hashes of every paragraph already read, by text alone: a block
    /// whose text matches one was read whatever id it now carries (a merge
    /// then split renames the untouched half), so it is not read again.
    /// Bounded by [`MAX_REVIEWED_HASHES`], oldest first.
    reviewed_hashes: BTreeSet<u64>,
    reviewed_hash_order: VecDeque<u64>,
    in_flight: Option<RunPlan>,
    next_run_id: u64,
    run_starts: Vec<u64>,
    sweep_anchor: Option<u64>,
    gate: Arc<dyn Gate>,
    muted_kinds: Vec<Kind>,
    /// Decision-model answers per block, valid only for the text hash they were made for.
    remote: BTreeMap<BlockId, (u64, RemoteSignals)>,
    /// Whether local retrieval found a strongly related earlier note, per block, valid only for
    /// the text hash it was made for. One entry per block of the note, dropped with the block.
    related: BTreeMap<BlockId, (u64, bool)>,
    /// Blocks the gate skipped, valid until their text changes. Not the review ledger: a skip
    /// never hides a block from a manual or later run.
    gate_skipped: BTreeMap<BlockId, (u64, GateReason)>,
    /// What a call would use now, matched against the stops in settings
    /// (see [`Stop::holds`]). Set by the host when the choice changes.
    subject: StopSubject,
}

impl fmt::Debug for ReaderEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReaderEngine")
            .field("note_id", &self.note_id)
            .field("blocks", &self.blocks.len())
            .field("in_flight", &self.in_flight)
            .field("gate_skipped", &self.gate_skipped.len())
            .finish_non_exhaustive()
    }
}

fn char_slice(text: &str, start: usize, end: usize) -> String {
    if end <= start {
        return String::new();
    }
    text.chars().skip(start).take(end - start).collect()
}

/// The part of `baseline` that aligned to old-text chars `start..end`.
///
/// Maps the old range through a Myers diff from `baseline` to `old_text`:
/// equal runs contribute their baseline chars, and baseline chars deleted
/// inside the range are included (so a deletion still changes the ratio).
/// A replaced run contributes its whole baseline segment when it overlaps.
fn slice_baseline(old_text: &str, baseline: &str, start: usize, end: usize) -> String {
    let old: Vec<char> = old_text.chars().collect();
    let base: Vec<char> = baseline.chars().collect();
    let end = end.min(old.len());
    let start = start.min(end);
    if old == base {
        return base.get(start..end).unwrap_or_default().iter().collect();
    }
    let ops = capture_diff_slices(Algorithm::Myers, &base, &old);
    let mut out: Vec<char> = Vec::new();
    for op in &ops {
        let (tag, a, b) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                let lo = b.start.max(start);
                let hi = b.end.min(end);
                if lo < hi {
                    let off = lo - b.start;
                    out.extend_from_slice(
                        base.get(a.start + off..a.start + off + (hi - lo))
                            .unwrap_or_default(),
                    );
                }
            }
            DiffTag::Delete => {
                let p = b.start;
                if (start <= p && p < end) || (p == end && end == old.len() && p == old.len()) {
                    out.extend_from_slice(base.get(a.clone()).unwrap_or_default());
                }
            }
            DiffTag::Replace => {
                if b.start < end && start < b.end {
                    out.extend_from_slice(base.get(a.clone()).unwrap_or_default());
                }
            }
            DiffTag::Insert => {}
        }
    }
    out.into_iter().collect()
}

impl ReaderEngine {
    /// Creates an engine for one note.
    pub fn new(note_id: NoteId, settings: ReaderSettings) -> Self {
        Self {
            note_id,
            settings,
            subject: StopSubject::default(),
            blocks: BTreeMap::new(),
            reviewed_hashes: BTreeSet::new(),
            reviewed_hash_order: VecDeque::new(),
            in_flight: None,
            next_run_id: 1,
            run_starts: Vec::new(),
            sweep_anchor: None,
            gate: Arc::new(HeuristicGate),
            muted_kinds: Vec::new(),
            remote: BTreeMap::new(),
            related: BTreeMap::new(),
            gate_skipped: BTreeMap::new(),
        }
    }

    /// What the next call would use, for matching stops. The host sets it
    /// from the provider, model and credential fingerprint in use.
    pub fn set_subject(&mut self, subject: &StopSubject) {
        if self.subject != *subject {
            self.subject.clone_from(subject);
        }
    }

    /// Replaces the stop records (the host keeps the one list and pushes it
    /// here; kept only when it differs).
    pub fn set_stops(&mut self, stops: &[Stop]) {
        if self.settings.stops != stops {
            self.settings.stops.clear();
            self.settings.stops.extend_from_slice(stops);
        }
    }

    /// Records a stop: one per subject and reason, a newer failure
    /// replacing the older record.
    pub fn raise_stop(&mut self, stop: Stop) {
        self.settings.stops.retain(|s| {
            !(s.provider == stop.provider
                && s.model == stop.model
                && s.key == stop.key
                && s.reason == stop.reason)
        });
        self.settings.stops.push(stop);
    }

    /// The stop that holds for the current subject at `now_ms`, if any.
    fn active_stop(&self, now_ms: u64) -> Option<&Stop> {
        self.settings
            .stops
            .iter()
            .filter(|s| s.holds(now_ms, &self.subject))
            .min_by_key(|s| s.end_from(now_ms))
    }

    /// Replaces the gate (the default is [`HeuristicGate`]). Earlier skips are forgotten.
    pub fn set_gate(&mut self, gate: Arc<dyn Gate>) {
        self.gate = gate;
        self.gate_skipped.clear();
    }

    /// Kinds muted for this note (from dismissals). Gates drop them from the run's kinds.
    pub fn set_muted_kinds(&mut self, kinds: Vec<Kind>) {
        if self.muted_kinds != kinds {
            self.muted_kinds = kinds;
            self.gate_skipped.clear();
        }
    }

    /// Holds every block as it is now: none is read on its own until its text changes (Check me
    /// still reads it). The host calls this when the provider or model changes, so switching does
    /// not by itself start a read (and spend) the author did not ask for.
    pub fn hold_unread(&mut self) {
        for (id, st) in &self.blocks {
            self.gate_skipped
                .insert(id.clone(), (content_hash(&st.text), GateReason::Held));
        }
    }

    /// Holds only the blocks whose current text hashes to one of `hashes`
    /// (a restored pending read whose waiting conditions no longer hold):
    /// they read again only when their text changes, like [`Self::hold_unread`].
    pub fn hold_hashes(&mut self, hashes: &[u64]) {
        for (id, st) in &self.blocks {
            let hash = content_hash(&st.text);
            if hashes.contains(&hash) {
                self.gate_skipped
                    .insert(id.clone(), (hash, GateReason::Held));
            }
        }
    }

    /// Records a decision model's answer for `block`. Ignored unless `content_hash` is the hash
    /// of the block's current text, so a stale answer can never gate newer text.
    pub fn record_remote(&mut self, block: &BlockId, content_hash: u64, signals: RemoteSignals) {
        let current = self
            .blocks
            .get(block)
            .map(|s| crate::gate::content_hash(&s.text));
        if current == Some(content_hash) {
            self.remote.insert(block.clone(), (content_hash, signals));
            self.gate_skipped.remove(block);
        }
    }

    /// Records whether local retrieval found an earlier note strongly related to `block`. When it
    /// did, the next gate decision asks for `contradiction` whatever the decision model said (the
    /// model cannot see earlier notes). Ignored unless `content_hash` is the hash of the block's
    /// current text.
    pub fn record_related(&mut self, block: &BlockId, content_hash: u64, strongly_related: bool) {
        let current = self
            .blocks
            .get(block)
            .map(|s| crate::gate::content_hash(&s.text));
        if current == Some(content_hash) {
            let was = self
                .related
                .insert(block.clone(), (content_hash, strongly_related));
            if was.is_none_or(|(_, w)| w != strongly_related) {
                self.gate_skipped.remove(block);
            }
        }
    }

    /// Settled blocks that local retrieval has not looked at yet: the host searches the vault for
    /// each (embeddings, no model call), then calls [`ReaderEngine::record_related`]. Cheap, and
    /// done once per text of a block.
    pub fn blocks_for_related(&self, now_ms: u64) -> Vec<BlockText> {
        self.pending_blocks(now_ms, |id, h| {
            self.related.get(id).is_some_and(|(rh, _)| *rh == h)
        })
    }

    /// Settled blocks that a remote gate has not assessed yet: the host asks its decision model
    /// about these, calls [`ReaderEngine::record_remote`], then ticks. A block that is not
    /// assessed in time is simply let through (fail open).
    pub fn blocks_for_remote(&self, now_ms: u64) -> Vec<BlockText> {
        self.pending_blocks(now_ms, |id, h| {
            self.remote.get(id).is_some_and(|(rh, _)| *rh == h)
        })
    }

    /// The next run's candidate blocks (at most a run's worth) that `known` does not cover.
    fn pending_blocks(&self, now_ms: u64, known: impl Fn(&BlockId, u64) -> bool) -> Vec<BlockText> {
        let ids = match self.settings.mode {
            Mode::AfterParagraph => self.settled(now_ms),
            Mode::Every5Min => self.collect(|id, st| self.is_dirty(id, st)),
            Mode::Manual => Vec::new(),
        };
        ids.into_iter()
            .take(MAX_BLOCKS_PER_RUN)
            .filter_map(|id| {
                let st = self.blocks.get(&id)?;
                let h = content_hash(&st.text);
                (!known(&id, h)).then(|| BlockText {
                    block_id: id,
                    text: st.text.clone(),
                    heading: false,
                })
            })
            .collect()
    }

    /// Blocks the gate is currently skipping, with the reason (for the usage view).
    pub fn gate_skips(&self) -> impl Iterator<Item = (&BlockId, GateReason)> {
        self.gate_skipped.iter().map(|(id, (_, r))| (id, *r))
    }

    /// The reviewed text aligned to `block`'s current extent, if it was read.
    pub fn reviewed_text(&self, block: &BlockId) -> Option<&str> {
        self.blocks.get(block).and_then(|s| s.baseline.as_deref())
    }

    /// Whether `block` was read and its words are the same since.
    pub fn is_read(&self, block: &BlockId) -> bool {
        self.blocks.get(block).is_some_and(|s| {
            s.baseline
                .as_deref()
                .is_some_and(|read| !words_changed(read, &s.text))
        })
    }

    /// When `block`'s text last changed, in ms; 0 for one never edited.
    pub fn last_edit_ms(&self, block: &BlockId) -> u64 {
        self.blocks.get(block).map_or(0, |s| s.last_edit_ms)
    }

    /// Drops what was read of `blocks`, so a manual read can go over them again in parts.
    /// Nothing is read on its own because of this: only an edit makes a block pending.
    pub fn forget_read(&mut self, blocks: &[BlockId]) {
        for id in blocks {
            if let Some(s) = self.blocks.get_mut(id) {
                s.baseline = None;
                s.pending = false;
            }
        }
    }

    /// Takes blocks too big to send out of the run in flight. They stay unread, and no
    /// automatic run plans them again until their text changes.
    pub fn set_aside(&mut self, run_id: u64, blocks: &[BlockId]) {
        if let Some(plan) = self.in_flight.as_mut().filter(|p| p.run_id == run_id) {
            plan.blocks.retain(|b| !blocks.contains(&b.block_id));
        }
        for id in blocks {
            if let Some(s) = self.blocks.get_mut(id) {
                s.pending = false;
            }
        }
    }

    /// Current settings.
    pub fn settings(&self) -> &ReaderSettings {
        &self.settings
    }

    /// Replaces the settings.
    pub fn set_settings(&mut self, settings: ReaderSettings) {
        self.settings = settings;
    }

    /// The run currently waiting for a model reply, if any.
    pub fn in_flight(&self) -> Option<&RunPlan> {
        self.in_flight.as_ref()
    }

    /// Refiles the in-flight run under a newer note key (the note gained
    /// its id after the engine was made): the returned plan and the
    /// stored one then agree, which finish-time resolution relies on.
    pub fn set_in_flight_note_id(&mut self, note_id: NoteId) {
        if let Some(plan) = &mut self.in_flight {
            plan.note_id = note_id;
        }
    }

    /// Automatic runs started in the last hour.
    pub fn runs_in_last_hour(&self, now_ms: u64) -> usize {
        self.run_starts
            .iter()
            .filter(|&&t| now_ms.saturating_sub(t) < HOUR_MS)
            .count()
    }

    /// Records new text for a block. Returns true when this cancelled the
    /// in-flight run (see [`ReaderEngine::cancel_if_edited`]).
    pub fn on_block_edited(&mut self, block: &BlockId, text: &str, now_ms: u64) -> bool {
        let cancelled = self
            .in_flight
            .as_ref()
            .and_then(|p| p.blocks.iter().find(|b| &b.block_id == block))
            .is_some_and(|b| b.text != text)
            && self.cancel_if_edited(block);
        let state = self
            .blocks
            .entry(block.clone())
            .or_insert_with(|| BlockState {
                text: String::new(),
                last_edit_ms: now_ms,
                cursor_left: false,
                baseline: None,
                pending: false,
            });
        if state.text != text {
            text.clone_into(&mut state.text);
            state.last_edit_ms = now_ms;
            state.cursor_left = false;
            state.pending = true;
        }
        cancelled
    }

    /// Registers a block without marking an edit. A new block starts with
    /// `pending = false` and no baseline; an already tracked block keeps its
    /// baseline and pending flag (its text was already synced). For a manual
    /// request, whose run sets the baseline on completion: registering must
    /// not leave an untouched block dirty if that run fails.
    pub fn track_block(&mut self, block: &BlockId, text: &str) {
        match self.blocks.entry(block.clone()) {
            std::collections::btree_map::Entry::Vacant(e) => {
                // Never edited, so older than any edit: a Check me that cannot send
                // everything takes the newest edit first.
                e.insert(BlockState {
                    text: text.to_owned(),
                    last_edit_ms: 0,
                    cursor_left: false,
                    baseline: None,
                    pending: false,
                });
            }
            std::collections::btree_map::Entry::Occupied(mut e) => {
                if e.get().text != text {
                    text.clone_into(&mut e.get_mut().text);
                }
            }
        }
    }

    /// The cursor moved out of a block.
    pub fn on_cursor_left_block(&mut self, block: &BlockId, _now_ms: u64) {
        if let Some(s) = self.blocks.get_mut(block) {
            s.cursor_left = true;
        }
    }

    /// Forgets a deleted block. Its text's content hash stays in the reviewed
    /// set (bounded), so the same words returning under a new id after a
    /// merge/split are not read again.
    pub fn remove_block(&mut self, block: &BlockId) {
        self.blocks.remove(block);
        self.remote.remove(block);
        self.related.remove(block);
        self.gate_skipped.remove(block);
    }

    /// Ids among `old` whose current gate skip is a valid `Held` entry.
    fn held_parents(&self, old: &BTreeMap<BlockId, BlockState>) -> BTreeSet<BlockId> {
        old.iter()
            .filter(|(id, st)| {
                self.gate_skipped.get(*id).is_some_and(|(h, reason)| {
                    *h == content_hash(&st.text) && matches!(reason, GateReason::Held)
                })
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Drops the in-flight run if it covers `block`. Returns true if it did.
    /// Its results must then be discarded and baselines stay unchanged.
    pub fn cancel_if_edited(&mut self, block: &BlockId) -> bool {
        let hit = self
            .in_flight
            .as_ref()
            .is_some_and(|p| p.blocks.iter().any(|b| &b.block_id == block));
        if hit {
            self.in_flight = None;
        }
        hit
    }

    fn remember_hash(&mut self, hash: u64) {
        if self.reviewed_hashes.insert(hash) {
            self.reviewed_hash_order.push_back(hash);
            while self.reviewed_hash_order.len() > MAX_REVIEWED_HASHES {
                match self.reviewed_hash_order.pop_front() {
                    Some(old) => {
                        self.reviewed_hashes.remove(&old);
                    }
                    None => break,
                }
            }
        }
    }

    /// Takes blocks out of the run in flight because they were never sent (a local
    /// model's window took fewer than were planned): they stay unread and are planned
    /// again, so `run_completed` never marks a paragraph read that no model saw.
    pub fn leave_unread(&mut self, run_id: u64, unsent: &[BlockText]) {
        if let Some(plan) = self.in_flight.as_mut().filter(|p| p.run_id == run_id) {
            plan.blocks
                .retain(|b| !unsent.iter().any(|u| u.block_id == b.block_id));
        }
    }

    /// The model reply for `run_id` was applied: mark its blocks reviewed.
    /// Returns false for a stale (cancelled) run id.
    pub fn run_completed(&mut self, run_id: u64) -> bool {
        match self.in_flight.take_if(|p| p.run_id == run_id) {
            Some(plan) => {
                for b in plan.blocks {
                    self.remember_hash(content_hash(&b.text));
                    if let Some(st) = self.blocks.get_mut(&b.block_id) {
                        st.baseline = Some(b.text.clone());
                        st.pending = false;
                    }
                }
                true
            }
            None => false,
        }
    }

    /// Applies one sync's lineage: structural moves (splits, merges) carry each
    /// block's baseline and pending flag through the spans; only a real word
    /// edit (`edited`) originates pending. Old parent state is dropped when
    /// replaced by its halves.
    pub fn apply_sync(&mut self, updates: &[BlockUpdate], removed: &[BlockId], now_ms: u64) {
        let mut old: BTreeMap<BlockId, BlockState> = BTreeMap::new();
        for u in updates {
            if let Some(s) = self.blocks.get(&u.block_id) {
                old.entry(u.block_id.clone()).or_insert_with(|| s.clone());
            }
            for span in &u.from {
                if let Some(s) = self.blocks.get(&span.block_id) {
                    old.entry(span.block_id.clone())
                        .or_insert_with(|| s.clone());
                }
            }
        }
        for id in removed {
            if let Some(s) = self.blocks.get(id) {
                old.entry(id.clone()).or_insert_with(|| s.clone());
            }
        }
        // Parents held at sync entry, snapshotted before any rekeying below
        // overwrites a reused id's entry (a split's second half must still
        // see the parent's hold).
        let held_parents = self.held_parents(&old);
        for u in updates {
            let parent_pending = u
                .from
                .iter()
                .any(|sp| old.get(&sp.block_id).is_some_and(|s| s.pending));
            let inheriting = parent_pending && !u.edited;
            let last_edit_ms = if inheriting {
                u.from
                    .iter()
                    .filter_map(|sp| {
                        old.get(&sp.block_id)
                            .filter(|s| s.pending)
                            .map(|s| s.last_edit_ms)
                    })
                    .max()
                    .unwrap_or(now_ms)
            } else {
                now_ms
            };
            let mut baseline: Option<String> = None;
            let mut prev: Option<(usize, &BlockSpan)> = None;
            for (si, span) in u.from.iter().enumerate() {
                let Some(old_st) = old.get(&span.block_id) else {
                    continue;
                };
                let Some(old_base) = &old_st.baseline else {
                    continue;
                };
                let part = slice_baseline(&old_st.text, old_base, span.start, span.end);
                match (&mut baseline, prev) {
                    (None, _) => baseline = Some(part),
                    (Some(acc), Some((psi, pspan))) => {
                        if si == psi + 1 {
                            acc.push_str(&char_slice(&u.text, pspan.new_end, span.new_start));
                        } else {
                            acc.push(' ');
                        }
                        acc.push_str(&part);
                    }
                    (Some(_), None) => {}
                }
                prev = Some((si, span));
            }
            let pending = u.edited || parent_pending;
            // A structural (unedited) sync of a held block keeps the hold on
            // the new block: rekey the Held skip to the new text hash, so a
            // split/merge alone cannot spend what hold_unread deferred. A
            // real edit in the same sync does not carry it (the edit lifts
            // the hold by hash mismatch, as on_block_edited does).
            let carry_held =
                !u.edited && u.from.iter().any(|sp| held_parents.contains(&sp.block_id));
            let cancel = self.in_flight.as_ref().is_some_and(|p| {
                p.blocks
                    .iter()
                    .any(|b| b.block_id == u.block_id && b.text != u.text)
            });
            if cancel {
                self.in_flight = None;
            }
            if baseline.as_deref() == Some(u.text.as_str()) {
                let h = content_hash(&u.text);
                self.remember_hash(h);
            }
            self.blocks.insert(
                u.block_id.clone(),
                BlockState {
                    text: u.text.clone(),
                    last_edit_ms,
                    cursor_left: false,
                    baseline,
                    pending,
                },
            );
            if carry_held {
                self.gate_skipped.insert(
                    u.block_id.clone(),
                    (content_hash(&u.text), GateReason::Held),
                );
            }
        }
        for id in removed {
            if updates.iter().any(|u| &u.block_id == id) {
                continue;
            }
            self.cancel_if_edited(id);
            self.remove_block(id);
        }
    }

    /// The run failed; blocks stay unreviewed (the cooldown and hourly cap bound retries).
    pub fn run_failed(&mut self, run_id: u64) -> bool {
        self.in_flight.take_if(|p| p.run_id == run_id).is_some()
    }

    fn gates_open(&self, now_ms: u64, env: EnvState) -> bool {
        self.gates_open_inner(now_ms, env, true)
    }

    fn gates_open_inner(&self, now_ms: u64, env: EnvState, manual_mode_blocks: bool) -> bool {
        // A stop that still holds for what a call would use outranks every
        // other gate, reopening included. Worked out here, at this moment:
        // a changed model, key or provider simply stops matching.
        if self.active_stop(now_ms).is_some() {
            return false;
        }
        let s = &self.settings;
        if (manual_mode_blocks && s.mode == Mode::Manual) || !env.focused || env.low_power {
            return false;
        }
        if env.on_battery && s.on_battery_manual_only {
            return false;
        }
        if let Some(&last) = self.run_starts.last()
            && now_ms.saturating_sub(last) < s.cooldown_ms
        {
            return false;
        }
        self.runs_in_last_hour(now_ms) < s.hourly_cap as usize
    }

    fn is_dirty(&self, id: &BlockId, st: &BlockState) -> bool {
        let hash = content_hash(&st.text);
        // Text already read under another id (a split-off half whose words
        // never changed) is not read again: one model call per distinct
        // paragraph text, not per block id. A real edit hashes differently
        // and reads as before; a manual Check me bypasses this entirely.
        if self.reviewed_hashes.contains(&hash) {
            return false;
        }
        if self.gate_skipped.get(id).is_some_and(|(h, _)| *h == hash) {
            return false;
        }
        // No word minimum: any paragraph with a letter or number that is new
        // or whose words changed is eligible. Unchanged, empty, symbol-only
        // and spacing-only changes never are (the reviewed hash and the
        // word comparison below cover the last two).
        if !st.pending || !has_alphanumeric(&st.text) {
            return false;
        }
        match &st.baseline {
            None => true,
            Some(prev) => words_changed(prev, &st.text),
        }
    }

    /// Content hashes of the blocks an automatic run still owes, sorted:
    /// what the host persists so a paragraph finished inside the gap is
    /// read after the app reopens instead of being forgotten.
    pub fn pending_hashes(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .blocks
            .iter()
            .filter(|(id, st)| self.is_dirty(id, st))
            .map(|(_, st)| content_hash(&st.text))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Automatic run starts inside the last hour before `now_ms`, oldest
    /// first: the host persists these with [`ReaderEngine::pending_hashes`]
    /// so the gap and the hourly cap survive a restart.
    pub fn recent_run_starts(&self, now_ms: u64) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .run_starts
            .iter()
            .copied()
            .filter(|&t| now_ms.saturating_sub(t) < HOUR_MS)
            .collect();
        v.sort_unstable();
        v
    }

    /// Restores run starts persisted by an earlier session (see
    /// [`ReaderEngine::recent_run_starts`]). Replaces, never merges: the
    /// caller restores once, when the reopened session first syncs the note.
    pub fn restore_run_starts(&mut self, starts: Vec<u64>) {
        self.run_starts = starts;
    }

    fn settled(&self, now_ms: u64) -> Vec<BlockId> {
        self.collect(|id, st| {
            self.is_dirty(id, st)
                && (st.cursor_left || now_ms.saturating_sub(st.last_edit_ms) >= SETTLE_MS)
        })
    }

    /// Every block that passes `keep`, oldest edit first, uncapped (the gate runs before the cap).
    fn collect(&self, keep: impl Fn(&BlockId, &BlockState) -> bool) -> Vec<BlockId> {
        let mut v: Vec<(&BlockId, &BlockState)> =
            self.blocks.iter().filter(|(id, st)| keep(id, st)).collect();
        v.sort_by_key(|(_, st)| st.last_edit_ms);
        v.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// Asks the gate about each candidate, in order, until a run's worth of blocks passed.
    /// Skipped blocks are remembered until their text changes.
    fn apply_gate(&mut self, candidates: Vec<BlockId>) -> (Vec<BlockId>, Vec<Kind>) {
        let mut ids = Vec::new();
        let mut wanted: Vec<Kind> = Vec::new();
        for id in candidates {
            if ids.len() >= MAX_BLOCKS_PER_RUN {
                break;
            }
            let Some(st) = self.blocks.get(&id) else {
                continue;
            };
            let hash = content_hash(&st.text);
            let remote = self
                .remote
                .get(&id)
                .filter(|(h, _)| *h == hash)
                .map(|(_, s)| s);
            let mut decision = self.gate.decide(&GateInput {
                note_id: &self.note_id,
                block_id: &id,
                text: &st.text,
                reviewed_hash: st.baseline.as_ref().map(|t| content_hash(t)),
                enabled_kinds: &self.settings.enabled_kinds,
                muted_kinds: &self.muted_kinds,
                remote,
            });
            // The decision model cannot see earlier notes: a strongly related one asks for
            // contradiction whatever it said (not for a trivial, unchanged or muted block).
            if self.related.get(&id).is_some_and(|(h, s)| *s && *h == hash) {
                decision = with_related_contradiction(
                    decision,
                    &self.settings.enabled_kinds,
                    &self.muted_kinds,
                );
            }
            // Steelman is for Check me and Argue back, never an automatic run (owner decision,
            // 4 Dec 2026). A gate that asks only for it has nothing to run.
            let kinds = automatic_kinds(&decision.kinds);
            if decision.run && !kinds.is_empty() {
                for k in kinds {
                    if self.settings.enabled_kinds.contains(&k) && !wanted.contains(&k) {
                        wanted.push(k);
                    }
                }
                ids.push(id);
            } else {
                self.gate_skipped.insert(id, (hash, decision.reason));
            }
        }
        // Keep the user's kind order.
        let kinds = self
            .settings
            .enabled_kinds
            .iter()
            .copied()
            .filter(|k| wanted.contains(k))
            .collect();
        (ids, kinds)
    }

    /// Advances the machine. Returns a plan when an automatic run should start now.
    pub fn tick(&mut self, now_ms: u64, env: EnvState) -> Option<RunPlan> {
        if self.in_flight.is_some() || !self.gates_open(now_ms, env) {
            return None;
        }
        let ids = match self.settings.mode {
            Mode::AfterParagraph => self.settled(now_ms),
            Mode::Every5Min => {
                let anchor = *self.sweep_anchor.get_or_insert(now_ms);
                if now_ms.saturating_sub(anchor) < SWEEP_MS {
                    return None;
                }
                self.collect(|id, st| self.is_dirty(id, st))
            }
            Mode::Manual => return None,
        };
        // Gate verdicts are not reader runs: they use neither the cooldown nor the hourly cap.
        let (ids, kinds) = self.apply_gate(ids);
        if ids.is_empty() {
            return None;
        }
        self.run_starts
            .retain(|&t| now_ms.saturating_sub(t) < HOUR_MS);
        self.run_starts.push(now_ms);
        self.sweep_anchor = Some(now_ms);
        Some(self.start(&ids, now_ms, false, kinds))
    }

    /// An explicit save landed (BRIEF §5.2 "On manual save", default off): read every dirty block
    /// now, settled or not. Additive to the mode — it fires in `Manual` mode too, because
    /// the user turned this trigger on itself — under the same automatic gates (focus,
    /// battery, low power, cooldown, hourly cap) and the same dirty threshold as a settled
    /// run. The host calls this from its save path only; an autosave is not a save here.
    ///
    /// ```
    /// use delu_ai::{BlockId, EnvState, NoteId, ReaderEngine, ReaderSettings};
    /// let env = EnvState { focused: true, on_battery: false, low_power: false };
    /// let mut settings = ReaderSettings::default();
    /// let mut e = ReaderEngine::new(NoteId::new("n"), settings.clone());
    /// let b = BlockId::new("b");
    /// e.on_block_edited(&b, &"word ".repeat(30), 1_000);
    /// assert!(e.on_save_request(2_000, env).is_none(), "off by default");
    /// settings.on_save = true;
    /// e.set_settings(settings);
    /// assert!(e.on_save_request(2_000, env).is_some(), "the save reads the dirty block");
    /// ```
    pub fn on_save_request(&mut self, now_ms: u64, env: EnvState) -> Option<RunPlan> {
        if !self.settings.on_save
            || self.in_flight.is_some()
            || !self.gates_open_inner(now_ms, env, false)
        {
            return None;
        }
        let (ids, kinds) = self.apply_gate(self.collect(|id, st| self.is_dirty(id, st)));
        if ids.is_empty() {
            return None;
        }
        self.run_starts
            .retain(|&t| now_ms.saturating_sub(t) < HOUR_MS);
        self.run_starts.push(now_ms);
        self.sweep_anchor = Some(now_ms);
        Some(self.start(&ids, now_ms, false, kinds))
    }

    /// The earliest time (ms) at which [`ReaderEngine::tick`] could start an automatic run if
    /// nothing else changed, or `None` when no run is pending (manual mode, nothing dirty, or a
    /// run in flight). It looks at the paragraph settling, the sweep timer, the 90 s cooldown and
    /// the hourly cap, never at the environment: focus, power and the daily dollar cap are
    /// events the host reacts to by ticking again. The host sleeps until this time, then ticks;
    /// that replaces a fixed poll.
    ///
    /// ```
    /// use delu_ai::{BlockId, NoteId, ReaderEngine, ReaderSettings};
    /// let mut e = ReaderEngine::new(NoteId::new("n"), ReaderSettings::default());
    /// let b = BlockId::new("b");
    /// assert_eq!(e.next_wake(0), None, "nothing to read yet");
    /// e.on_block_edited(&b, &"word ".repeat(30), 1_000);
    /// assert_eq!(e.next_wake(1_000), Some(21_000), "settles after 20 s of calm");
    /// e.on_cursor_left_block(&b, 2_000);
    /// assert_eq!(e.next_wake(2_000), Some(2_000), "the caret left: due now");
    /// ```
    pub fn next_wake(&self, now_ms: u64) -> Option<u64> {
        if self.in_flight.is_some() {
            return None;
        }
        // A stop decides first: nothing wakes before it ends (its end is
        // always known), on top of the usual due time.
        let stop_end = self.active_stop(now_ms).map(|s| s.end_from(now_ms));
        let due = match self.settings.mode {
            Mode::Manual => return None,
            Mode::AfterParagraph => self
                .blocks
                .iter()
                .filter(|(id, st)| self.is_dirty(id, st))
                .map(|(_, st)| {
                    if st.cursor_left {
                        0
                    } else {
                        st.last_edit_ms.saturating_add(SETTLE_MS)
                    }
                })
                .min()?,
            Mode::Every5Min => {
                if !self.blocks.iter().any(|(id, st)| self.is_dirty(id, st)) {
                    return None;
                }
                self.sweep_anchor.map_or(0, |a| a.saturating_add(SWEEP_MS))
            }
        };
        let mut at = due.max(now_ms);
        if let Some(end) = stop_end {
            at = at.max(end);
        }
        if let Some(&last) = self.run_starts.last() {
            at = at.max(last.saturating_add(self.settings.cooldown_ms));
        }
        let mut recent: Vec<u64> = self
            .run_starts
            .iter()
            .copied()
            .filter(|&t| now_ms.saturating_sub(t) < HOUR_MS)
            .collect();
        recent.sort_unstable();
        let cap = self.settings.hourly_cap as usize;
        if recent.len() >= cap {
            // The cap reopens when enough old runs have aged out of the hour.
            let idx = recent.len() - cap;
            at = at.max(recent.get(idx).map_or(0, |t| t.saturating_add(HOUR_MS)));
        }
        Some(at)
    }

    /// The author asked ("Check me" or a selection). Bypasses every gate except
    /// the single in-flight run, and does not count against the hourly cap.
    ///
    /// # Errors
    /// [`EngineError::Busy`] while another run is in flight,
    /// [`EngineError::UnknownBlock`] for an untracked id, and
    /// [`EngineError::NothingToReview`] when every block is empty, and
    /// [`EngineError::NoKinds`] when every kind is switched off (the same
    /// refusal automatic runs get in [`ReaderEngine::settled`], so no
    /// caller can send a note nothing can land from).
    pub fn manual_request(
        &mut self,
        blocks: &[BlockId],
        now_ms: u64,
    ) -> Result<RunPlan, EngineError> {
        if self.in_flight.is_some() {
            return Err(EngineError::Busy);
        }
        let mut ids = Vec::new();
        for b in blocks {
            let st = self
                .blocks
                .get(b)
                .ok_or_else(|| EngineError::UnknownBlock(b.clone()))?;
            // Check me follows the same rule as every other path: no word
            // minimum, but a letter or number must be there to read.
            if has_alphanumeric(&st.text) && !ids.contains(b) {
                ids.push(b.clone());
            }
        }
        if ids.is_empty() {
            return Err(EngineError::NothingToReview);
        }
        let kinds = self.settings.enabled_kinds.clone();
        if kinds.is_empty() {
            return Err(EngineError::NoKinds);
        }
        Ok(self.start(&ids, now_ms, true, kinds))
    }

    /// A voice note was filed (voice-capture spec §9, "Trigger::Filed"): reads the inserted blocks
    /// as an automatic run. It is the writer's own action, so it may run **on battery** (like Check
    /// me), but it counts toward the **hourly cap**, keeps the **90 s spacing** (the error says when
    /// it ends, so the host sleeps once instead of polling), and waits for focus and for low-power
    /// mode to end. "Only when I ask" mode never reads on its own, so it refuses too.
    ///
    /// # Errors
    /// [`EngineError::Busy`], [`EngineError::NotNow`], [`EngineError::WaitUntil`] and
    /// [`EngineError::NothingToReview`].
    ///
    /// ```
    /// use delu_ai::{BlockId, EnvState, NoteId, ReaderEngine, ReaderSettings};
    /// let mut e = ReaderEngine::new(NoteId::new("n"), ReaderSettings::default());
    /// let b = BlockId::new("b");
    /// e.on_block_edited(&b, "Spoken words about parking minimums and who pays for them.", 0);
    /// let on_battery = EnvState { focused: true, on_battery: true, low_power: false };
    /// assert!(e.filed_request(&[b], 1_000, on_battery).is_ok());
    /// ```
    pub fn filed_request(
        &mut self,
        blocks: &[BlockId],
        now_ms: u64,
        env: EnvState,
    ) -> Result<RunPlan, EngineError> {
        if self.in_flight.is_some() {
            return Err(EngineError::Busy);
        }
        if self.settings.mode == Mode::Manual {
            return Err(EngineError::NotNow("reads only when asked"));
        }
        if env.low_power {
            return Err(EngineError::NotNow("low-power mode"));
        }
        if !env.focused {
            return Err(EngineError::NotNow("window not focused"));
        }
        self.run_starts
            .retain(|&t| now_ms.saturating_sub(t) < HOUR_MS);
        if let Some(&last) = self.run_starts.last()
            && now_ms.saturating_sub(last) < self.settings.cooldown_ms
        {
            return Err(EngineError::WaitUntil(
                last.saturating_add(self.settings.cooldown_ms),
            ));
        }
        if self.run_starts.len() >= self.settings.hourly_cap as usize {
            return Err(EngineError::NotNow("hourly limit reached"));
        }
        let ids: Vec<BlockId> = blocks
            .iter()
            .filter(|b| {
                self.blocks
                    .get(*b)
                    .is_some_and(|st| has_alphanumeric(&st.text))
            })
            .cloned()
            .collect();
        let kinds = automatic_kinds(&self.settings.enabled_kinds);
        if ids.is_empty() || kinds.is_empty() {
            return Err(EngineError::NothingToReview);
        }
        self.run_starts.push(now_ms);
        self.sweep_anchor = Some(now_ms);
        Ok(self.start(&ids, now_ms, false, kinds))
    }

    fn start(&mut self, ids: &[BlockId], now_ms: u64, manual: bool, kinds: Vec<Kind>) -> RunPlan {
        let blocks = ids
            .iter()
            .filter_map(|id| {
                self.blocks.get(id).map(|st| BlockText {
                    block_id: id.clone(),
                    text: st.text.clone(),
                    heading: false,
                })
            })
            .collect();
        let plan = RunPlan {
            run_id: self.next_run_id,
            note_id: self.note_id.clone(),
            blocks,
            manual,
            kinds,
            local_limit: false,
            allowed: Vec::new(),
            max_per_run: self.settings.max_per_run,
            max_per_block: self.settings.max_per_block,
            min_confidence_auto: self.settings.min_confidence_auto,
            min_severity_auto: Severity::Minor,
            started_at_ms: now_ms,
        };
        self.next_run_id += 1;
        self.in_flight = Some(plan.clone());
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: EnvState = EnvState {
        focused: true,
        on_battery: false,
        low_power: false,
    };

    fn words(n: usize, tag: &str) -> String {
        (0..n)
            .map(|i| format!("{tag}{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn engine() -> ReaderEngine {
        ReaderEngine::new(NoteId::new("n"), ReaderSettings::default())
    }

    fn b(s: &str) -> BlockId {
        BlockId::new(s)
    }

    /// A gate that counts its decisions and always passes.
    struct CountingGate(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl crate::gate::Gate for CountingGate {
        fn decide(&self, input: &crate::gate::GateInput<'_>) -> crate::gate::GateDecision {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            crate::gate::GateDecision::run(crate::gate::allowed_kinds(input))
        }
    }

    fn counting_engine() -> (ReaderEngine, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut e = engine();
        e.set_gate(Arc::new(CountingGate(Arc::clone(&calls))));
        (e, calls)
    }

    fn gate_calls(c: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> usize {
        c.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn sp(old: &str, start: usize, end: usize, new_start: usize, new_end: usize) -> BlockSpan {
        BlockSpan {
            block_id: b(old),
            start,
            end,
            new_start,
            new_end,
        }
    }

    fn upd(id: &str, text: &str, from: Vec<BlockSpan>, edited: bool) -> BlockUpdate {
        BlockUpdate {
            block_id: b(id),
            text: text.to_owned(),
            from,
            edited,
        }
    }

    fn nchars(s: &str) -> usize {
        s.chars().count()
    }

    /// Reads `text` under `id` by a manual request (no gate call), completed.
    fn read_manual(e: &mut ReaderEngine, id: &str, text: &str) {
        e.on_block_edited(&b(id), text, 0);
        let plan = e.manual_request(&[b(id)], 0).unwrap();
        assert!(e.run_completed(plan.run_id));
    }

    /// A pure 1-to-2 split update pair for `text = first + " " + second`.
    fn split_updates(first: &str, second: &str, parent: &str) -> Vec<BlockUpdate> {
        let fl = nchars(first);
        vec![
            upd("a", first, vec![sp("a", 0, fl, 0, fl)], false),
            upd(
                "b",
                second,
                vec![sp("a", fl + 1, nchars(parent), 0, nchars(second))],
                false,
            ),
        ]
    }

    #[test]
    fn a_filed_read_runs_on_battery_counts_in_the_cap_and_keeps_the_gap() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        let battery = EnvState {
            on_battery: true,
            ..ENV
        };
        let plan = e
            .filed_request(&[b("a")], 1_000, battery)
            .expect("battery is allowed");
        assert!(!plan.manual && plan.blocks.len() == 1);
        assert_eq!(
            e.runs_in_last_hour(1_000),
            1,
            "it counts toward the hourly cap"
        );
        e.run_completed(plan.run_id);
        let again = e.filed_request(&[b("a")], 50_000, ENV);
        assert_eq!(
            again,
            Err(EngineError::WaitUntil(91_000)),
            "the 90 s spacing holds"
        );
        assert!(e.filed_request(&[b("a")], 91_000, ENV).is_ok());
    }

    #[test]
    fn a_filed_read_waits_for_focus_and_low_power_and_the_cap() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        let blur = EnvState {
            focused: false,
            ..ENV
        };
        let low = EnvState {
            low_power: true,
            ..ENV
        };
        assert!(matches!(
            e.filed_request(&[b("a")], 1, blur),
            Err(EngineError::NotNow(_))
        ));
        assert!(matches!(
            e.filed_request(&[b("a")], 1, low),
            Err(EngineError::NotNow(_))
        ));
        let mut capped = ReaderEngine::new(
            NoteId::new("n"),
            ReaderSettings {
                hourly_cap: 1,
                cooldown_ms: 0,
                ..ReaderSettings::default()
            },
        );
        capped.on_block_edited(&b("a"), &words(30, "w"), 0);
        let p = capped.filed_request(&[b("a")], 1, ENV).expect("first");
        capped.run_completed(p.run_id);
        assert_eq!(
            capped.filed_request(&[b("a")], 2, ENV),
            Err(EngineError::NotNow("hourly limit reached"))
        );
        assert_eq!(
            e.filed_request(&[b("zz")], 1, ENV),
            Err(EngineError::NothingToReview)
        );
    }

    #[test]
    fn next_wake_follows_settling_cooldown_and_hourly_cap() {
        let mut e = engine();
        assert_eq!(e.next_wake(0), None);
        e.on_block_edited(&b("a"), &words(30, "w"), 1_000);
        assert_eq!(e.next_wake(5_000), Some(21_000));
        e.on_cursor_left_block(&b("a"), 5_000);
        assert_eq!(e.next_wake(5_000), Some(5_000));
        let p = e.tick(5_000, ENV).unwrap();
        assert_eq!(e.next_wake(6_000), None, "a run is in flight");
        e.run_completed(p.run_id);
        // a second block settles at once, but the 90 s gap holds it back
        e.on_block_edited(&b("b"), &words(30, "v"), 10_000);
        e.on_cursor_left_block(&b("b"), 10_000);
        assert_eq!(e.next_wake(10_000), Some(95_000));
        assert!(e.tick(94_999, ENV).is_none());
        assert!(e.tick(95_000, ENV).is_some());
    }

    #[test]
    fn next_wake_waits_for_the_hourly_cap_to_reopen() {
        let mut e = ReaderEngine::new(
            NoteId::new("n"),
            ReaderSettings {
                hourly_cap: 2,
                cooldown_ms: 0,
                ..ReaderSettings::default()
            },
        );
        for (i, t) in [0u64, 1_000].into_iter().enumerate() {
            let id = b(&format!("x{i}"));
            // Distinct texts: identical words under a second id are already
            // read (content hash) and would not spend the second run.
            e.on_block_edited(&id, &words(30, if i == 0 { "w" } else { "v" }), t);
            e.on_cursor_left_block(&id, t);
            let p = e.tick(t, ENV).unwrap();
            e.run_completed(p.run_id);
        }
        e.on_block_edited(&b("y"), &words(30, "z"), 2_000);
        e.on_cursor_left_block(&b("y"), 2_000);
        assert!(e.tick(2_000, ENV).is_none(), "two runs this hour");
        // the oldest run ages out at 3 600 000 ms
        assert_eq!(e.next_wake(2_000), Some(HOUR_MS));
        assert!(e.tick(HOUR_MS, ENV).is_some());
    }

    #[test]
    fn manual_mode_and_sweep_wake_times() {
        let mut m = ReaderEngine::new(
            NoteId::new("n"),
            ReaderSettings {
                mode: Mode::Manual,
                ..ReaderSettings::default()
            },
        );
        m.on_block_edited(&b("a"), &words(30, "w"), 0);
        assert_eq!(m.next_wake(0), None);
        let mut s = ReaderEngine::new(
            NoteId::new("n"),
            ReaderSettings {
                mode: Mode::Every5Min,
                ..ReaderSettings::default()
            },
        );
        s.on_block_edited(&b("a"), &words(30, "w"), 0);
        assert_eq!(
            s.next_wake(10),
            Some(10),
            "the first tick starts the sweep timer"
        );
        assert!(s.tick(10, ENV).is_none());
        assert_eq!(s.next_wake(10), Some(10 + SWEEP_MS));
    }

    #[test]
    fn settles_when_cursor_leaves() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        assert!(
            e.tick(5_000, ENV).is_none(),
            "cursor still inside, only 5 s"
        );
        e.on_cursor_left_block(&b("a"), 5_000);
        let plan = e.tick(5_000, ENV).unwrap();
        assert_eq!(plan.blocks[0].block_id, b("a"));
        assert!(!plan.manual);
    }

    #[test]
    fn settles_after_twenty_seconds_idle() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 1_000);
        assert!(e.tick(20_999, ENV).is_none());
        assert!(e.tick(21_000, ENV).is_some());
    }

    #[test]
    fn editing_resets_the_idle_timer_and_cursor_flag() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 1);
        e.on_block_edited(&b("a"), &words(31, "w"), 15_000);
        assert!(e.tick(30_000, ENV).is_none());
        assert!(e.tick(35_000, ENV).is_some());
    }

    #[test]
    fn short_blocks_trigger_and_symbol_blocks_do_not() {
        // No word minimum: even a one-word block with a letter reads; a
        // symbol-only block never does.
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(1, "w"), 0);
        e.on_cursor_left_block(&b("a"), 1);
        assert!(e.tick(100_000, ENV).is_some());
        let mut e = engine();
        e.on_block_edited(&b("a"), "!!! ??? ...", 0);
        e.on_cursor_left_block(&b("a"), 1);
        assert!(e.tick(100_000, ENV).is_none());
    }

    #[test]
    fn a_six_word_paragraph_reads_when_the_caret_leaves() {
        // Owner repro (beta.2): four paragraphs under 25 words, Enter between them.
        let (mut e, calls) = counting_engine();
        let six = "Parking minimums are a land tax dressed as safety.";
        e.on_block_edited(&b("a"), six, 0);
        e.on_cursor_left_block(&b("a"), 1);
        let plan = e.tick(1_000, ENV).expect("six words is a paragraph");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(gate_calls(&calls), 1, "the gate was asked once");
    }

    #[test]
    fn one_word_changed_in_a_read_paragraph_reads_again() {
        // No changed-share minimum: a single changed word makes it eligible.
        let mut e = engine();
        let base = words(30, "w");
        read_manual(&mut e, "a", &base);
        e.on_block_edited(&b("a"), &format!("{base} extra"), 200_000);
        e.on_cursor_left_block(&b("a"), 200_000);
        assert!(
            e.tick(300_000, ENV).is_some(),
            "one new word in a read paragraph reads"
        );
    }

    #[test]
    fn spacing_only_and_symbol_only_changes_never_read() {
        let (mut e, calls) = counting_engine();
        let base = "Everyone always agrees that this plan must work for every single street.";
        read_manual(&mut e, "a", base);
        let spaced = base.replace(' ', "  ");
        e.on_block_edited(&b("a"), &spaced, 200_000);
        e.on_cursor_left_block(&b("a"), 200_000);
        assert!(e.tick(300_000, ENV).is_none(), "spacing only");
        assert_eq!(gate_calls(&calls), 0, "spacing only asks no gate");
        e.on_block_edited(&b("p"), "!!! ??? ...", 400_000);
        e.on_cursor_left_block(&b("p"), 400_000);
        assert!(e.tick(500_000, ENV).is_none(), "no letter or number");
        assert_eq!(gate_calls(&calls), 0);
        // Punctuation-only edits to read prose never read again.
        e.on_block_edited(&b("a"), &format!("{base}!!!"), 600_000);
        e.on_cursor_left_block(&b("a"), 600_000);
        assert!(e.tick(700_000, ENV).is_none(), "punctuation only");
        assert_eq!(gate_calls(&calls), 0);
        // A spaceless script: inserting a space is spacing only.
        let zh = "\u{4f60}\u{597d}\u{4e16}\u{754c}\u{5929}\u{6c14}\u{5f88}\u{597d}";
        read_manual(&mut e, "z", zh);
        e.on_block_edited(
            &b("z"),
            "\u{4f60}\u{597d} \u{4e16}\u{754c} \u{5929}\u{6c14}\u{5f88}\u{597d}",
            800_000,
        );
        e.on_cursor_left_block(&b("z"), 800_000);
        assert!(e.tick(900_000, ENV).is_none(), "spaceless spacing only");
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn check_me_reads_six_words_but_never_an_empty_or_symbol_block() {
        // Check me follows the same rule: no word minimum, but a letter or
        // number must be there to read.
        let mut e = engine();
        e.track_block(&b("a"), "Parking minimums are a land tax.");
        assert!(e.manual_request(&[b("a")], 0).is_ok());
        e.run_failed(e.in_flight().expect("in flight").run_id);
        e.track_block(&b("p"), "!!! ???");
        assert_eq!(
            e.manual_request(&[b("p")], 0),
            Err(EngineError::NothingToReview)
        );
        e.track_block(&b("n"), "42");
        assert!(e.manual_request(&[b("n")], 0).is_ok(), "a number counts");
    }

    #[test]
    fn paragraphs_finishing_inside_the_gap_coalesce_into_one_run() {
        let mut e = engine();
        e.on_block_edited(
            &b("a"),
            "Everyone hates parking minimums and nobody shows otherwise.",
            0,
        );
        e.on_cursor_left_block(&b("a"), 0);
        let p = e.tick(0, ENV).expect("the first paragraph reads");
        assert!(e.run_completed(p.run_id));
        // Two more short paragraphs finish inside the 90 s gap: they wait.
        e.on_block_edited(&b("b"), "The council voted last winter in secret.", 10_000);
        e.on_cursor_left_block(&b("b"), 10_000);
        e.on_block_edited(&b("c"), "Shoppers circle the block before coffee.", 20_000);
        e.on_cursor_left_block(&b("c"), 20_000);
        assert!(e.tick(89_999, ENV).is_none(), "inside the gap");
        assert_eq!(e.next_wake(20_000), Some(90_000), "wake when the gap ends");
        let plan = e
            .tick(90_000, ENV)
            .expect("the waiting paragraphs read together");
        assert_eq!(plan.blocks.len(), 2, "one call for both, not one each");
    }

    #[test]
    fn a_few_changed_words_after_review_retrigger() {
        // No changed-share minimum: one added word is a word change.
        let mut e = engine();
        let base = words(40, "w");
        e.on_block_edited(&b("a"), &base, 0);
        e.on_cursor_left_block(&b("a"), 0);
        let plan = e.tick(0, ENV).unwrap();
        assert!(e.run_completed(plan.run_id));
        e.on_block_edited(&b("a"), &format!("{base} extra"), 200_000);
        e.on_cursor_left_block(&b("a"), 200_000);
        assert!(e.tick(300_000, ENV).is_some(), "one new word");
        // Many new words retrigger too, even when the share is small.
        let long = format!("{} {}", words(400, "w"), "x");
        let mut e2 = engine();
        e2.on_block_edited(&b("a"), &words(400, "w"), 0);
        e2.on_cursor_left_block(&b("a"), 0);
        let p = e2.tick(0, ENV).unwrap();
        e2.run_completed(p.run_id);
        e2.on_block_edited(&b("a"), &format!("{long} {}", words(20, "n")), 200_000);
        e2.on_cursor_left_block(&b("a"), 200_000);
        assert!(e2.tick(200_001, ENV).is_some());
    }

    #[test]
    fn a_split_half_with_already_read_text_is_not_read_again() {
        // Merge, type into the merged paragraph, split: the untouched half
        // returns under a new block id with its old words. Reading it again
        // would spend a model call on text already read (beta.2 QA 6).
        let mut e = engine();
        let text = words(40, "w");
        e.on_block_edited(&b("a"), &text, 0);
        e.on_cursor_left_block(&b("a"), 0);
        let plan = e.tick(0, ENV).unwrap();
        assert!(e.run_completed(plan.run_id));
        e.remove_block(&b("a"));
        e.on_block_edited(&b("split"), &text, 200_000);
        e.on_cursor_left_block(&b("split"), 200_000);
        assert!(
            e.tick(300_000, ENV).is_none(),
            "the same words under a new id are not read again"
        );
        // A real edit to those words still reads.
        e.on_block_edited(&b("split"), &format!("{text} {}", words(25, "n")), 400_000);
        e.on_cursor_left_block(&b("split"), 400_000);
        assert!(
            e.tick(500_000, ENV).is_some(),
            "edited words read as before"
        );
    }

    #[test]
    fn pure_split_of_a_read_paragraph_makes_no_work() {
        // Beta.2 QA F1: Enter alone in a read paragraph is structural through
        // lineage: pending stays false, no wake, no gate, no read.
        let (mut e, calls) = counting_engine();
        let first = words(30, "w");
        let second = words(30, "v");
        let text = format!("{first} {second}");
        read_manual(&mut e, "a", &text);
        e.apply_sync(&split_updates(&first, &second, &text), &[], 200_000);
        assert_eq!(e.reviewed_text(&b("a")), Some(first.as_str()));
        assert_eq!(e.reviewed_text(&b("b")), Some(second.as_str()));
        e.on_cursor_left_block(&b("a"), 200_000);
        e.on_cursor_left_block(&b("b"), 200_000);
        assert_eq!(e.next_wake(200_000), None, "a pure split schedules no read");
        assert!(e.blocks_for_remote(300_000).is_empty());
        assert!(e.blocks_for_related(300_000).is_empty());
        assert!(e.tick(300_000, ENV).is_none(), "neither half is read");
        assert_eq!(gate_calls(&calls), 0, "the gate never ran");
        // Typed words in the second half read as usual (one gate, one run).
        e.on_block_edited(&b("b"), &format!("{second} {}", words(25, "n")), 400_000);
        e.on_cursor_left_block(&b("b"), 400_000);
        let plan = e.tick(500_000, ENV).expect("typed words read");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.blocks[0].block_id, b("b"));
        assert_eq!(gate_calls(&calls), 1);
    }

    #[test]
    fn pure_split_of_an_unread_paragraph_makes_no_work() {
        // Never read, no engine state at all (QA D/E): the split alone is not
        // a word change, so nothing is pending and nothing runs.
        let (mut e, calls) = counting_engine();
        let first = words(30, "w");
        let second = words(30, "v");
        let text = format!("{first} {second}");
        e.apply_sync(&split_updates(&first, &second, &text), &[], 100_000);
        assert_eq!(e.reviewed_text(&b("a")), None);
        assert_eq!(e.reviewed_text(&b("b")), None);
        e.on_cursor_left_block(&b("a"), 100_000);
        e.on_cursor_left_block(&b("b"), 100_000);
        assert_eq!(e.next_wake(100_000), None);
        assert!(e.blocks_for_remote(200_000).is_empty());
        assert!(e.tick(200_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn split_inside_a_word_makes_no_work() {
        let (mut e, calls) = counting_engine();
        let head = words(20, "w");
        let tail = words(20, "v");
        let text = format!("{head} mandates {tail}");
        read_manual(&mut e, "a", &text);
        let first = format!("{head} man");
        let second = format!("dates {tail}");
        let fl = nchars(&first);
        e.apply_sync(
            &[
                upd("a", &first, vec![sp("a", 0, fl, 0, fl)], false),
                upd(
                    "b",
                    &second,
                    vec![sp("a", fl, nchars(&text), 0, nchars(&second))],
                    false,
                ),
            ],
            &[],
            200_000,
        );
        assert_eq!(e.reviewed_text(&b("a")), Some(first.as_str()));
        assert_eq!(e.reviewed_text(&b("b")), Some(second.as_str()));
        assert_eq!(e.next_wake(200_000), None);
        assert!(e.tick(300_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn split_then_type_reads_only_the_typed_half() {
        // (a) Split, then type in one half.
        let (mut e, calls) = counting_engine();
        let first = words(30, "w");
        let second = words(30, "v");
        let text = format!("{first} {second}");
        read_manual(&mut e, "a", &text);
        e.apply_sync(&split_updates(&first, &second, &text), &[], 200_000);
        let typed = format!("{second} {}", words(25, "n"));
        e.on_block_edited(&b("b"), &typed, 300_000);
        e.on_cursor_left_block(&b("b"), 300_000);
        let plan = e.tick(400_000, ENV).expect("the typed half reads");
        assert_eq!(plan.blocks.len(), 1, "only the typed half is reviewed");
        assert_eq!(plan.blocks[0].block_id, b("b"));
        assert_eq!(gate_calls(&calls), 1);
        assert!(e.run_completed(plan.run_id));

        // (b) Enter and typing in a single sync.
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &text);
        let fl = nchars(&first);
        let sl = nchars(&second);
        e.apply_sync(
            &[
                upd("a", &first, vec![sp("a", 0, fl, 0, fl)], false),
                upd(
                    "b",
                    &typed,
                    vec![sp("a", fl + 1, nchars(&text), 0, sl)],
                    true,
                ),
            ],
            &[],
            200_000,
        );
        e.on_cursor_left_block(&b("b"), 200_000);
        let plan = e.tick(300_000, ENV).expect("the typed half reads");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.blocks[0].block_id, b("b"));
        assert_eq!(gate_calls(&calls), 1);

        // (c) Two typed words in the untouched half read at once: there is
        // no minimum of new words or changed share.
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &text);
        e.apply_sync(&split_updates(&first, &second, &text), &[], 200_000);
        e.on_block_edited(&b("a"), &format!("{first} two"), 300_000);
        e.on_cursor_left_block(&b("a"), 300_000);
        let plan = e.tick(400_000, ENV).expect("two typed words read");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.blocks[0].block_id, b("a"));
        assert_eq!(gate_calls(&calls), 1);
    }

    /// Review finding 1 (engine mirror): the shrunk half reads, the untouched
    /// id-carrying half does not.
    #[test]
    fn split_then_delete_reads_only_the_shrunk_half() {
        let (mut e, calls) = counting_engine();
        let first = words(50, "w");
        let second_full = words(50, "v");
        let second_shrunk = words(30, "v");
        let text = format!("{first} {second_full}");
        read_manual(&mut e, "a", &text);
        let fl = nchars(&first);
        e.apply_sync(
            &[
                upd("a", &first, vec![sp("a", 0, fl, 0, fl)], false),
                upd(
                    "b",
                    &second_shrunk,
                    vec![sp("a", fl + 1, nchars(&text), 0, nchars(&second_shrunk))],
                    true,
                ),
            ],
            &[],
            200_000,
        );
        assert_eq!(
            e.reviewed_text(&b("b")),
            Some(second_full.as_str()),
            "the shrunk half's baseline still counts the deleted words"
        );
        assert_eq!(e.reviewed_text(&b("a")), Some(first.as_str()));
        e.on_cursor_left_block(&b("a"), 200_000);
        e.on_cursor_left_block(&b("b"), 200_000);
        let plan = e.tick(300_000, ENV).expect("the shrunk half reads");
        assert_eq!(plan.blocks.len(), 1, "only the shrunk half is reviewed");
        assert_eq!(plan.blocks[0].block_id, b("b"));
        assert_eq!(gate_calls(&calls), 1);
    }

    /// Review finding 2: a pure split of a held (pending) paragraph keeps the
    /// hold on both halves; an edit in a half lifts it for that half only.
    #[test]
    fn split_of_a_held_paragraph_stays_held() {
        let (mut e, calls) = counting_engine();
        let first = words(30, "w");
        let second = words(30, "v");
        let text = format!("{first} {second}");
        e.on_block_edited(&b("a"), &text, 0);
        e.hold_unread();
        e.apply_sync(&split_updates(&first, &second, &text), &[], 100_000);
        e.on_cursor_left_block(&b("a"), 100_000);
        e.on_cursor_left_block(&b("b"), 100_000);
        assert_eq!(
            e.next_wake(100_000),
            None,
            "the held split schedules nothing"
        );
        assert!(
            e.tick(200_000, ENV).is_none(),
            "the held split reads nothing"
        );
        assert_eq!(gate_calls(&calls), 0);
        // Typing in one half lifts its hold; the other half stays held.
        e.on_block_edited(&b("b"), &format!("{second} {}", words(25, "n")), 300_000);
        e.on_cursor_left_block(&b("b"), 300_000);
        let plan = e.tick(400_000, ENV).expect("the edited half reads");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.blocks[0].block_id, b("b"));
        assert_eq!(gate_calls(&calls), 1);
    }

    #[test]
    fn merge_of_read_paragraphs_makes_no_work() {
        let pa = words(30, "w");
        let pb = words(30, "v");
        let merged = format!("{pa} {pb}");
        let merge_update = |edited: bool| {
            vec![upd(
                "a",
                &merged,
                vec![
                    sp("a", 0, nchars(&pa), 0, nchars(&pa)),
                    sp("b", 0, nchars(&pb), nchars(&pa) + 1, nchars(&merged)),
                ],
                edited,
            )]
        };
        // Read + read.
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &pa);
        e.on_block_edited(&b("b"), &pb, 0);
        let plan = e.manual_request(&[b("b")], 1).unwrap();
        assert!(e.run_completed(plan.run_id));
        e.apply_sync(&merge_update(false), &[b("b")], 200_000);
        assert_eq!(
            e.reviewed_text(&b("a")),
            Some(merged.as_str()),
            "the merged baseline spans both parents"
        );
        assert_eq!(e.next_wake(200_000), None);
        assert!(e.tick(300_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
        // Unread + unread: no engine state, still no work.
        let (mut e, calls) = counting_engine();
        e.apply_sync(&merge_update(false), &[b("b")], 100_000);
        assert_eq!(e.next_wake(100_000), None);
        assert!(e.tick(200_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
        // Read + unread (tracked, never read): partial baseline, pending false.
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &pa);
        e.track_block(&b("b"), &pb);
        e.apply_sync(&merge_update(false), &[b("b")], 200_000);
        assert_eq!(e.reviewed_text(&b("a")), Some(pa.as_str()));
        assert!(e.tick(300_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn merge_then_split_makes_no_work() {
        let pa = words(30, "w");
        let pb = words(30, "v");
        let merged = format!("{pa} {pb}");
        let merge = vec![upd(
            "a",
            &merged,
            vec![
                sp("a", 0, nchars(&pa), 0, nchars(&pa)),
                sp("b", 0, nchars(&pb), nchars(&pa) + 1, nchars(&merged)),
            ],
            false,
        )];
        // Merge, then split at a new boundary (inside the first parent).
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &pa);
        e.on_block_edited(&b("b"), &pb, 0);
        let plan = e.manual_request(&[b("b")], 1).unwrap();
        assert!(e.run_completed(plan.run_id));
        e.apply_sync(&merge, &[b("b")], 200_000);
        let head = words(10, "w");
        let rest = merged[head.len() + 1..].to_owned();
        let hl = nchars(&head);
        e.apply_sync(
            &[
                upd("a", &head, vec![sp("a", 0, hl, 0, hl)], false),
                upd(
                    "c",
                    &rest,
                    vec![sp("a", hl + 1, nchars(&merged), 0, nchars(&rest))],
                    false,
                ),
            ],
            &[],
            300_000,
        );
        assert_eq!(e.reviewed_text(&b("a")), Some(head.as_str()));
        assert_eq!(e.reviewed_text(&b("c")), Some(rest.as_str()));
        assert_eq!(e.next_wake(300_000), None);
        assert!(e.tick(400_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
        // Merge, then split back at the original boundary.
        let (mut e, calls) = counting_engine();
        read_manual(&mut e, "a", &pa);
        e.on_block_edited(&b("b"), &pb, 0);
        let plan = e.manual_request(&[b("b")], 1).unwrap();
        assert!(e.run_completed(plan.run_id));
        e.apply_sync(&merge, &[b("b")], 200_000);
        e.apply_sync(&split_updates(&pa, &pb, &merged), &[], 300_000);
        assert_eq!(e.next_wake(300_000), None);
        assert!(e.tick(400_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn undo_redo_of_split_makes_no_work() {
        let (mut e, calls) = counting_engine();
        let first = words(30, "w");
        let second = words(30, "v");
        let text = format!("{first} {second}");
        read_manual(&mut e, "a", &text);
        e.apply_sync(&split_updates(&first, &second, &text), &[], 200_000);
        // Undo the split (a merge), then redo it (the split again).
        let merge = vec![upd(
            "a",
            &text,
            vec![
                sp("a", 0, nchars(&first), 0, nchars(&first)),
                sp("b", 0, nchars(&second), nchars(&first) + 1, nchars(&text)),
            ],
            false,
        )];
        e.apply_sync(&merge, &[b("b")], 300_000);
        assert_eq!(e.next_wake(300_000), None);
        assert!(e.tick(400_000, ENV).is_none());
        e.apply_sync(&split_updates(&first, &second, &text), &[], 500_000);
        assert_eq!(e.next_wake(500_000), None);
        assert!(e.tick(600_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn undo_of_typed_edit_before_read_makes_no_work() {
        let (mut e, calls) = counting_engine();
        let base = words(40, "w");
        read_manual(&mut e, "a", &base);
        let edited = format!("{base} {}", words(25, "n"));
        e.on_block_edited(&b("a"), &edited, 200_000);
        // Undo before any read: an edited sync back to the reviewed text.
        e.apply_sync(
            &[upd(
                "a",
                &base,
                vec![sp("a", 0, nchars(&edited), 0, nchars(&base))],
                true,
            )],
            &[],
            300_000,
        );
        e.on_cursor_left_block(&b("a"), 300_000);
        assert_eq!(
            e.next_wake(300_000),
            None,
            "undo restored the reviewed text"
        );
        assert!(e.tick(400_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
        // Redo restores the changed words: one gate, one read.
        e.apply_sync(
            &[upd(
                "a",
                &edited,
                vec![sp("a", 0, nchars(&base), 0, nchars(&edited))],
                true,
            )],
            &[],
            500_000,
        );
        e.on_cursor_left_block(&b("a"), 500_000);
        let plan = e.tick(600_000, ENV).expect("redo reads once");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(gate_calls(&calls), 1);
    }

    #[test]
    fn ime_commit_reads_once() {
        let (mut e, calls) = counting_engine();
        let base = words(40, "w");
        read_manual(&mut e, "a", &base);
        // Composition updates grow the phrase; none settles, none gates.
        for (i, extra) in ["h", "ho", "hou", "hold"].into_iter().enumerate() {
            let at = 200_000 + (i as u64) * 1_000;
            e.on_block_edited(&b("a"), &format!("{base} {extra}"), at);
            assert!(e.tick(at, ENV).is_none(), "composition step {i}");
        }
        assert_eq!(gate_calls(&calls), 0);
        let committed = format!("{base} {}", words(25, "n"));
        e.on_block_edited(&b("a"), &committed, 210_000);
        e.on_cursor_left_block(&b("a"), 210_000);
        let plan = e.tick(220_000, ENV).expect("the commit reads once");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.blocks[0].text, committed);
        assert_eq!(gate_calls(&calls), 1);
    }

    #[test]
    fn ime_unchanged_makes_no_work() {
        let (mut e, calls) = counting_engine();
        let base = words(40, "w");
        read_manual(&mut e, "a", &base);
        // A commit whose text equals what is already there is a no-op.
        e.on_block_edited(&b("a"), &base, 200_000);
        e.on_cursor_left_block(&b("a"), 200_000);
        assert_eq!(e.next_wake(200_000), None);
        assert!(e.tick(300_000, ENV).is_none());
        // Whitespace-only difference through a sync: no word change, no work.
        let spaced = format!("{base} ");
        e.apply_sync(
            &[upd(
                "a",
                &spaced,
                vec![sp("a", 0, nchars(&base), 0, nchars(&spaced))],
                false,
            )],
            &[],
            400_000,
        );
        assert!(e.tick(500_000, ENV).is_none());
        assert_eq!(gate_calls(&calls), 0);
    }

    #[test]
    fn paste_twenty_words_reads_once() {
        // Into a read paragraph.
        let (mut e, calls) = counting_engine();
        let base = words(30, "w");
        read_manual(&mut e, "a", &base);
        let pasted = format!("{base} {}", words(25, "n"));
        e.apply_sync(
            &[upd(
                "a",
                &pasted,
                vec![sp("a", 0, nchars(&base), 0, nchars(&base))],
                true,
            )],
            &[],
            200_000,
        );
        e.on_cursor_left_block(&b("a"), 200_000);
        let plan = e.tick(300_000, ENV).expect("the paste reads");
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(gate_calls(&calls), 1);
        assert!(e.run_completed(plan.run_id));
        // A fresh block (a multi-paragraph paste's new blocks): one gate per
        // dirty block, still one run.
        let (mut e, calls) = counting_engine();
        e.apply_sync(
            &[
                upd("x", &words(30, "p"), vec![], true),
                upd("y", &words(30, "q"), vec![], true),
            ],
            &[],
            100_000,
        );
        e.on_cursor_left_block(&b("x"), 100_000);
        e.on_cursor_left_block(&b("y"), 100_000);
        let plan = e.tick(200_000, ENV).expect("the pasted blocks read");
        assert_eq!(plan.blocks.len(), 2, "one run for the batch");
        assert_eq!(gate_calls(&calls), 2, "one gate per dirty block");
    }

    #[test]
    fn changed_words_retrigger() {
        let mut e = engine();
        let base = words(40, "w");
        e.on_block_edited(&b("a"), &base, 0);
        e.on_cursor_left_block(&b("a"), 0);
        let p = e.tick(0, ENV).unwrap();
        e.run_completed(p.run_id);
        let edited = base.replacen(
            "w1 w2 w3 w4 w5 w6 w7 w8",
            "q q q q q q q q q q q q q q q q q q",
            1,
        );
        e.on_block_edited(&b("a"), &edited, 200_000);
        e.on_cursor_left_block(&b("a"), 200_000);
        assert!(e.tick(200_000, ENV).is_some());
    }

    #[test]
    fn gates_focus_power_battery() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let unfocused = EnvState {
            focused: false,
            ..ENV
        };
        let low = EnvState {
            low_power: true,
            ..ENV
        };
        let batt = EnvState {
            on_battery: true,
            ..ENV
        };
        assert!(e.tick(1, unfocused).is_none());
        assert!(e.tick(1, low).is_none());
        assert!(e.tick(1, batt).is_none());
        let mut s = e.settings().clone();
        s.on_battery_manual_only = false;
        e.set_settings(s);
        assert!(e.tick(1, batt).is_some());
    }

    #[test]
    fn manual_mode_never_auto_runs() {
        let mut e = engine();
        let mut s = e.settings().clone();
        s.mode = Mode::Manual;
        e.set_settings(s);
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        assert!(e.tick(1_000_000, ENV).is_none());
    }

    #[test]
    fn on_save_reads_dirty_blocks_under_the_automatic_gates() {
        // Off by default, and in manual mode tick never fires but on-save does.
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        assert!(e.on_save_request(1_000, ENV).is_none(), "off by default");
        let mut s = e.settings().clone();
        s.on_save = true;
        s.mode = Mode::Manual;
        e.set_settings(s);
        assert!(
            e.on_save_request(1_000, ENV).is_some(),
            "additive: manual mode does not block an explicit save"
        );
        // Battery blocks it like a settled run.
        let mut e = engine();
        let mut s = e.settings().clone();
        s.on_save = true;
        e.set_settings(s);
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        let batt = EnvState {
            focused: true,
            on_battery: true,
            low_power: false,
        };
        assert!(e.on_save_request(1_000, batt).is_none(), "on battery");
        // The eligibility rule applies on save too: a short prose block
        // reads, a symbol-only block does not.
        let mut e = engine();
        let mut s = e.settings().clone();
        s.on_save = true;
        e.set_settings(s);
        e.on_block_edited(&b("a"), &words(10, "w"), 0);
        assert!(
            e.on_save_request(1_000, ENV).is_some(),
            "ten words read on save"
        );
        let mut e = engine();
        let mut s = e.settings().clone();
        s.on_save = true;
        e.set_settings(s);
        e.on_block_edited(&b("a"), "!!! ???", 0);
        assert!(
            e.on_save_request(1_000, ENV).is_none(),
            "symbol-only never reads"
        );
        // And the 90 s spacing: a save right after a run waits.
        let mut e = engine();
        let mut s = e.settings().clone();
        s.on_save = true;
        e.set_settings(s);
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_block_edited(&b("b"), &words(30, "v"), 0);
        let p = e.on_save_request(1_000, ENV).unwrap();
        e.run_completed(p.run_id);
        e.on_block_edited(&b("c"), &words(30, "u"), 1_500);
        assert!(
            e.on_save_request(2_000, ENV).is_none(),
            "inside the cooldown"
        );
    }

    #[test]
    fn held_blocks_wait_for_an_edit_but_check_me_still_reads() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        e.hold_unread();
        assert!(
            e.tick(100_000, ENV).is_none(),
            "a provider switch starts no read"
        );
        assert_eq!(e.next_wake(100_000), None, "and no wake-up is scheduled");
        assert!(
            e.manual_request(&[b("a")], 100_000).is_ok(),
            "Check me still reads"
        );
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        e.hold_unread();
        e.on_block_edited(&b("a"), &words(40, "v"), 1_000);
        e.on_cursor_left_block(&b("a"), 1_000);
        assert!(e.tick(2_000, ENV).is_some(), "an edit lifts the hold");
    }

    #[test]
    fn cooldown_between_runs() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let p = e.tick(0, ENV).unwrap();
        e.run_completed(p.run_id);
        e.on_block_edited(&b("c"), &words(30, "z"), 10);
        e.on_cursor_left_block(&b("c"), 10);
        assert!(e.tick(89_999, ENV).is_none());
        assert!(e.tick(90_000, ENV).is_some());
    }

    #[test]
    fn hourly_cap() {
        let mut e = engine();
        let mut s = e.settings().clone();
        s.cooldown_ms = 0;
        s.hourly_cap = 2;
        e.set_settings(s);
        for (i, t) in [0_u64, 1_000, 2_000].into_iter().enumerate() {
            e.on_block_edited(&b("a"), &words(30 + i * 40, "w"), t);
            e.on_cursor_left_block(&b("a"), t);
            if i < 2 {
                let p = e.tick(t, ENV).unwrap();
                e.run_completed(p.run_id);
            } else {
                assert!(e.tick(t, ENV).is_none());
                assert_eq!(e.runs_in_last_hour(t), 2);
            }
        }
        assert!(e.tick(HOUR_MS + 1, ENV).is_some(), "window rolls");
    }

    #[test]
    fn one_in_flight_and_cancel_on_edit() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let p = e.tick(0, ENV).unwrap();
        assert!(e.in_flight().is_some());
        e.on_block_edited(&b("c"), &words(30, "z"), 1);
        e.on_cursor_left_block(&b("c"), 1);
        assert!(e.tick(500_000, ENV).is_none(), "one at a time");
        assert!(
            !e.on_block_edited(&b("c"), &words(31, "z"), 2),
            "other block"
        );
        assert!(!e.on_block_edited(&b("a"), &words(30, "w"), 3), "same text");
        assert!(e.on_block_edited(&b("a"), &words(31, "w"), 4));
        assert!(e.in_flight().is_none());
        assert!(!e.run_completed(p.run_id), "stale");
        assert!(!e.cancel_if_edited(&b("a")));
    }

    #[test]
    fn failed_run_leaves_blocks_unreviewed() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let p = e.tick(0, ENV).unwrap();
        assert!(e.run_failed(p.run_id));
        assert!(!e.run_failed(p.run_id));
        assert!(e.tick(90_000, ENV).is_some());
    }

    #[test]
    fn sweep_every_five_minutes() {
        let mut e = engine();
        let mut s = e.settings().clone();
        s.mode = Mode::Every5Min;
        e.set_settings(s);
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        assert!(e.tick(0, ENV).is_none(), "anchor set");
        assert!(e.tick(299_999, ENV).is_none());
        let p = e.tick(300_000, ENV).unwrap();
        e.run_completed(p.run_id);
        assert!(e.tick(700_000, ENV).is_none(), "nothing changed");
    }

    #[test]
    fn manual_request_paths() {
        let mut e = engine();
        e.on_block_edited(&b("a"), "short", 0);
        e.on_block_edited(&b("e"), "  ", 0);
        let unfocused = EnvState {
            focused: false,
            on_battery: true,
            low_power: true,
        };
        assert!(e.tick(0, unfocused).is_none());
        assert_eq!(
            e.manual_request(&[b("zz")], 0),
            Err(EngineError::UnknownBlock(b("zz")))
        );
        assert_eq!(
            e.manual_request(&[b("e")], 0),
            Err(EngineError::NothingToReview)
        );
        let p = e.manual_request(&[b("a"), b("a")], 5).unwrap();
        assert!(p.manual);
        assert_eq!(p.blocks.len(), 1);
        assert_eq!(e.manual_request(&[b("a")], 6), Err(EngineError::Busy));
        assert_eq!(e.runs_in_last_hour(6), 0);
        assert!(e.run_completed(p.run_id));
    }

    #[test]
    fn manual_request_refuses_when_every_kind_is_off() {
        let settings = ReaderSettings {
            enabled_kinds: Vec::new(),
            ..ReaderSettings::default()
        };
        let mut e = ReaderEngine::new(NoteId::new("n"), settings);
        e.on_block_edited(&b("a"), "short", 0);
        assert_eq!(
            e.manual_request(&[b("a")], 0),
            Err(EngineError::NoKinds),
            "a cloud press with every switch off sends nothing"
        );
        // Nothing was started: asking again meets the same refusal, not Busy.
        assert_eq!(e.manual_request(&[b("a")], 1), Err(EngineError::NoKinds));
    }

    #[test]
    fn removed_blocks_are_forgotten() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        e.remove_block(&b("a"));
        e.on_cursor_left_block(&b("a"), 0);
        assert!(e.tick(100_000, ENV).is_none());
    }

    #[test]
    fn run_ids_increase_and_plan_carries_settings() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &words(30, "w"), 0);
        let p1 = e.manual_request(&[b("a")], 0).unwrap();
        e.run_failed(p1.run_id);
        let p2 = e.manual_request(&[b("a")], 0).unwrap();
        assert!(p2.run_id > p1.run_id);
        assert_eq!(p2.max_per_run, 3);
        assert_eq!(p2.min_confidence_auto, Confidence::Medium);
        assert_eq!(p2.note_id, NoteId::new("n"));
    }

    // ---- gate wiring -------------------------------------------------------------------

    use crate::gate::{GateDecision, RemoteSignals};
    use crate::jev::JevGate;

    fn prose(tag: &str) -> String {
        format!(
            "Everyone always agrees that {tag} is obviously the best plan we could ever pick today, so nothing more needs saying about it here at all."
        )
    }

    #[test]
    fn plan_carries_kinds_and_manual_bypasses_the_gate() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let plan = e.tick(1_000, ENV).unwrap();
        let no_steelman: Vec<Kind> = Kind::ALL
            .iter()
            .copied()
            .filter(|k| *k != Kind::Steelman)
            .collect();
        assert_eq!(
            plan.kinds, no_steelman,
            "automatic runs never ask for steelman"
        );
        assert_eq!(plan.min_severity_auto, Severity::Minor);
        e.run_failed(plan.run_id);
        // Trivial text is skipped automatically but a manual request still runs.
        let code = format!("```\n{}\n```", words(30, "c"));
        e.on_block_edited(&b("code"), &code, 0);
        e.on_cursor_left_block(&b("code"), 0);
        e.remove_block(&b("a"));
        assert!(e.tick(200_000, ENV).is_none(), "gate skips the code block");
        assert_eq!(e.gate_skips().count(), 1);
        let manual = e.manual_request(&[b("code")], 200_000).unwrap();
        assert!(manual.manual);
        assert_eq!(manual.kinds, Kind::ALL.to_vec());
    }

    #[test]
    fn skips_do_not_use_the_cooldown_or_the_hourly_cap() {
        let mut e = engine();
        let code = format!("```\n{}\n```", words(30, "c"));
        for i in 0..30 {
            e.on_block_edited(&b(&format!("c{i}")), &code, 0);
            e.on_cursor_left_block(&b(&format!("c{i}")), 0);
        }
        assert!(e.tick(1_000, ENV).is_none());
        assert_eq!(e.runs_in_last_hour(1_000), 0);
        e.on_block_edited(&b("real"), &prose("real"), 2_000);
        e.on_cursor_left_block(&b("real"), 2_000);
        assert!(
            e.tick(2_000, ENV).is_some(),
            "no cooldown was consumed by the skips"
        );
    }

    #[test]
    fn a_skip_lasts_until_the_text_changes() {
        let mut e = engine();
        let code = format!("```\n{}\n```", words(30, "c"));
        e.on_block_edited(&b("a"), &code, 0);
        e.on_cursor_left_block(&b("a"), 0);
        assert!(e.tick(1_000, ENV).is_none());
        assert_eq!(
            e.gate_skips().next().map(|(_, r)| r),
            Some(GateReason::Trivial)
        );
        e.on_block_edited(&b("a"), &prose("now prose"), 2_000);
        e.on_cursor_left_block(&b("a"), 2_000);
        assert!(e.tick(2_000, ENV).is_some());
    }

    #[test]
    fn the_cap_of_eight_applies_after_the_gate() {
        let mut e = engine();
        let code = format!("```\n{}\n```", words(30, "c"));
        for i in 0..10 {
            e.on_block_edited(&b(&format!("c{i}")), &code, i);
            e.on_cursor_left_block(&b(&format!("c{i}")), i);
        }
        for i in 0..9 {
            e.on_block_edited(&b(&format!("p{i}")), &prose(&format!("p{i}")), 100 + i);
            e.on_cursor_left_block(&b(&format!("p{i}")), 100 + i);
        }
        let plan = e.tick(1_000, ENV).unwrap();
        assert_eq!(plan.blocks.len(), MAX_BLOCKS_PER_RUN);
        assert!(
            plan.blocks
                .iter()
                .all(|b| b.block_id.as_str().starts_with('p'))
        );
    }

    #[test]
    fn muted_kinds_narrow_the_plan_and_all_muted_skips() {
        let mut e = engine();
        e.set_muted_kinds(vec![Kind::Fallacy, Kind::Question]);
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let plan = e.tick(1_000, ENV).unwrap();
        assert!(!plan.kinds.contains(&Kind::Fallacy) && !plan.kinds.contains(&Kind::Question));
        e.run_failed(plan.run_id);
        e.set_muted_kinds(Kind::ALL.to_vec());
        assert!(e.tick(500_000, ENV).is_none());
        assert_eq!(
            e.gate_skips().next().map(|(_, r)| r),
            Some(GateReason::Muted)
        );
        e.set_muted_kinds(vec![]);
        assert_eq!(e.gate_skips().count(), 0, "unmuting forgets the skips");
        assert!(e.tick(500_000, ENV).is_some());
    }

    #[test]
    fn remote_signals_choose_kinds_and_stale_ones_are_ignored() {
        let mut e = engine();
        e.set_gate(Arc::new(JevGate::default()));
        let text = prose("a");
        e.on_block_edited(&b("a"), &text, 0);
        e.on_cursor_left_block(&b("a"), 0);
        let pending = e.blocks_for_remote(1_000);
        assert_eq!(pending.len(), 1);
        let h = content_hash(&pending[0].text);
        let s = RemoteSignals {
            claim: 0.9,
            overgeneralisation: 0.9,
            ..RemoteSignals::default()
        };
        e.record_remote(&b("a"), h ^ 1, s);
        assert!(
            e.blocks_for_remote(1_000).len() == 1,
            "a hash mismatch is ignored"
        );
        e.record_remote(&b("a"), h, s);
        assert!(e.blocks_for_remote(1_000).is_empty());
        let plan = e.tick(1_000, ENV).unwrap();
        assert_eq!(
            plan.kinds,
            vec![Kind::Counterpoint, Kind::Fallacy, Kind::Question]
        );
    }

    #[test]
    fn a_gate_that_asks_only_for_steelman_runs_nothing() {
        struct OnlySteelman;
        impl Gate for OnlySteelman {
            fn decide(&self, _: &GateInput<'_>) -> GateDecision {
                GateDecision::run(vec![Kind::Steelman])
            }
        }
        let mut e = engine();
        e.set_gate(Arc::new(OnlySteelman));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        assert!(e.tick(1_000, ENV).is_none());
        // Check me still asks for it.
        assert!(
            e.manual_request(&[b("a")], 2_000)
                .unwrap()
                .kinds
                .contains(&Kind::Steelman)
        );
    }

    #[test]
    fn contradiction_is_requested_when_an_earlier_note_was_found() {
        let mut e = engine();
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let mut plan = e.tick(1_000, ENV).unwrap();
        plan.kinds = vec![Kind::Fallacy];
        let enabled = Kind::ALL;
        let mut none_found = plan.clone();
        none_found.request_contradiction(enabled, false);
        assert_eq!(none_found.kinds, vec![Kind::Fallacy]);
        let mut off = plan.clone();
        off.request_contradiction(&[Kind::Fallacy], true);
        assert_eq!(off.kinds, vec![Kind::Fallacy], "not enabled");
        plan.request_contradiction(enabled, true);
        assert_eq!(plan.kinds, vec![Kind::Fallacy, Kind::Contradiction]);
        plan.request_contradiction(enabled, true);
        assert_eq!(plan.kinds.len(), 2, "asked once");
    }

    #[test]
    fn a_remote_skip_is_sticky_but_fails_open_without_signals() {
        let mut e = engine();
        e.set_gate(Arc::new(JevGate::default()));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let h = content_hash(&prose("a"));
        e.record_remote(&b("a"), h, RemoteSignals::default());
        assert!(e.tick(1_000, ENV).is_none());
        assert_eq!(
            e.gate_skips().next().map(|(_, r)| r),
            Some(GateReason::RemoteSkip)
        );
        // Same text, still skipped, and it stays out of the remote queue.
        assert!(e.tick(400_000, ENV).is_none());
        // A second block with no signals is let through.
        e.on_block_edited(&b("n"), &prose("n"), 2_000);
        e.on_cursor_left_block(&b("n"), 2_000);
        assert!(e.tick(401_000, ENV).is_some());
    }

    #[test]
    fn a_strongly_related_earlier_note_asks_for_contradiction_past_a_skip() {
        let mut e = engine();
        e.set_gate(Arc::new(JevGate::default()));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        let h = content_hash(&prose("a"));
        assert_eq!(e.blocks_for_related(1_000).len(), 1, "asked once per text");
        e.record_related(&b("a"), h, true);
        assert!(e.blocks_for_related(1_000).is_empty());
        e.record_remote(&b("a"), h, RemoteSignals::default());
        let plan = e.tick(1_000, ENV).expect("the related note brings it back");
        assert_eq!(plan.kinds, vec![Kind::Contradiction]);

        // A skip stored before the answer arrived is lifted by it.
        let mut e = engine();
        e.set_gate(Arc::new(JevGate::default()));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        e.record_remote(&b("a"), h, RemoteSignals::default());
        assert!(e.tick(1_000, ENV).is_none());
        e.record_related(&b("a"), h, true);
        assert!(e.tick(2_000, ENV).is_some());

        // Not strongly related, a stale hash, or contradiction muted: the skip stands.
        let mut e = engine();
        e.set_gate(Arc::new(JevGate::default()));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        e.record_related(&b("a"), h, false);
        e.record_remote(&b("a"), h, RemoteSignals::default());
        assert!(e.tick(1_000, ENV).is_none());
        e.record_related(&b("a"), h ^ 1, true);
        assert!(e.tick(2_000, ENV).is_none(), "a stale answer is ignored");
        e.set_muted_kinds(vec![Kind::Contradiction]);
        e.record_related(&b("a"), h, true);
        assert!(e.tick(3_000, ENV).is_none(), "muted");
    }

    #[test]
    fn a_custom_gate_can_veto_everything() {
        struct Never;
        impl Gate for Never {
            fn decide(&self, _: &GateInput<'_>) -> GateDecision {
                GateDecision::skip(GateReason::Muted)
            }
        }
        let mut e = engine();
        e.set_gate(Arc::new(Never));
        e.on_block_edited(&b("a"), &prose("a"), 0);
        e.on_cursor_left_block(&b("a"), 0);
        assert!(e.tick(1_000, ENV).is_none());
        assert!(e.manual_request(&[b("a")], 1_000).is_ok());
        assert!(format!("{e:?}").contains("gate_skipped"));
    }
}
