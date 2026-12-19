//! The second-reader session.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use delu_ai::{
    AiTask, BlockText, CompletionResponse, EnvState, Feedback, FeedbackAction, Kind,
    LOCAL_TIER_KINDS, LlmClient, LlmError, ModelRef, NoteId, PromptInput, ReaderEngine,
    ReaderSettings, Thinking, TierSettings, build_prompt, try_process_response,
};
use delu_annot::{Annotation, AnnotationId, ReplyId};
use delu_core::{Author, State, Workspace};
use delu_embed::{Embedder, STRONG_SIMILARITY};
use delu_ports::{Clock, IdGen, Vault, VaultPath};

use crate::blocks::{BlockRef, BlockTracker, reviewable};
use crate::error::ReaderError;
use crate::locate::locate_quote;
use crate::reply::{accept_reply, build_reply_request};
use crate::retrieve::{Earlier, KeywordIndex, MAX_EARLIER};
use crate::run::{PartRead, PendingRun, RunOutcome, from_kind, to_kind, to_new_annotation};
use crate::semantic::{QuoteMemory, SemanticIndex};

/// The pointer a [`ReaderSession`] shares its model client through. `Arc` natively, where a run
/// waits on a worker thread. `Rc` in the browser: the page has one thread, so a client there need not
/// be `Send` or `Sync`, and `Arc` would claim a thread safety it does not need.
#[cfg(not(target_family = "wasm"))]
pub type SharedLlm<L> = Arc<L>;
/// The pointer a [`ReaderSession`] shares its model client through (single-threaded in the browser).
#[cfg(target_family = "wasm")]
pub type SharedLlm<L> = std::rc::Rc<L>;

/// Output budget for one critique.
const MAX_TOKENS: u32 = 1024;

/// Output budget for one critique on this computer. It costs time, not money: 1024 cut a
/// four-card reply in the middle of its last item (922 tokens for three short cards in one
/// capture).
const LOCAL_MAX_TOKENS: u32 = 2048;

/// The least a local critique is given, however small the window: the prompt asks for three
/// short cards at most, and this is over a third more than the capture above.
const LOCAL_MIN_TOKENS: u32 = 1280;

/// What the note is fitted against. A small known `window` counts a third of itself for
/// the answer and leaves the note the rest: at LM Studio's default 4,096 the full budget
/// left only about 600 tokens of note beside the prompt, a third leaves about 1,300.
/// [`answer_room`] then gives the answer what the chosen prompt did not use.
fn output_tokens(local: bool, window: Option<u32>, thinking: delu_ai::Thinking) -> u32 {
    let answer = if local {
        window.map_or(LOCAL_MAX_TOKENS, |w| {
            (w / 3).clamp(LOCAL_MIN_TOKENS, LOCAL_MAX_TOKENS)
        })
    } else {
        MAX_TOKENS
    };
    answer + delu_ai::thinking_headroom(thinking)
}

/// The output budget of a local request once its prompt is chosen: the room the prompt
/// leaves in the window, up to the full budget and never under the window's own share.
fn answer_room(cap: u32, request: &delu_ai::CompletionRequest, thinking: delu_ai::Thinking) -> u32 {
    let prompt = u32::try_from(delu_ai::estimate_prompt_tokens(request)).unwrap_or(u32::MAX);
    cap.saturating_sub(prompt)
        .min(output_tokens(true, None, thinking))
        .max(output_tokens(true, Some(cap), thinking))
}

/// Where reading has reached in the synced note text: the block holding the
/// frontier and a char offset in its text. Display only; never read state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFrontier {
    /// Current text of the block holding the frontier.
    pub block_text: String,
    /// Char offset of the frontier in that text.
    pub offset: usize,
}

#[derive(Debug)]
struct NoteState {
    /// The key this note's feedback is filed under. See [`note_key`].
    key: NoteId,
    engine: ReaderEngine,
    tracker: BlockTracker,
    /// Read frontier as (session block id, char offset in its text). Starts
    /// empty; advances only when a run completes. Mapped through every sync
    /// by text identity, never a paragraph count.
    frontier: Option<(delu_ai::BlockId, usize)>,
    /// The cards shown while this note's run streams: its run id, the cards shown and the cards
    /// per paragraph. One run per note; cleared by its `finish`. Two notes read at once each keep
    /// their own count.
    streaming: Option<(u64, usize, BTreeMap<delu_ai::BlockId, usize>)>,
    /// A pending read restored from the sidecar still waits to be sent:
    /// restored reads start one at a time, 90 s apart, across notes.
    restored_pending: bool,
    /// Blocks (by id + text hash) whose local reply already came back
    /// unreadable once: they earn one automatic retry, then settle (see
    /// `finish`). An edit changes the hash, so edited text retries afresh.
    weak_retried: std::collections::BTreeSet<(delu_ai::BlockId, u64)>,
}

/// Char ranges of each annotation's quote in the whole note, `None` if it cannot be placed.
/// The named paragraph is tried first; failing that, the whole note: a
/// unique match anywhere lands the card (the text may have moved, or the
/// model's paragraph may not be the quote's), an ambiguous one drops. A free
/// function so `finish` can call it while the note state is borrowed mutably.
fn locate_validated<V: Vault, C: Clock, I: IdGen>(
    ws: &Workspace<V, C, I>,
    tracker: Option<&BlockTracker>,
    path: &VaultPath,
    validated: &[delu_ai::ValidatedAnnotation],
    allowed: &std::collections::BTreeSet<delu_ai::BlockId>,
) -> Vec<Option<(delu_ai::BlockId, (usize, usize))>> {
    let text = ws.text(path).unwrap_or_default();
    let doc = delu_md::parse(text);
    let ids = tracker.map(BlockTracker::ids_in_order);
    // Only paragraphs this check was asked about (or where one of those has
    // moved to, same id) may receive a card: never text that was not sent
    // for review, never a heading, code block or table (not in `allowed`).
    let blocks: Vec<(delu_ai::BlockId, std::ops::Range<usize>)> = doc
        .blocks()
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let id = ids.as_ref()?.get(i)?;
            allowed.contains(id).then(|| (id.clone(), b.range.clone()))
        })
        .collect();
    validated
        .iter()
        .map(|va| {
            if allowed.contains(&va.block_id)
                && let Some(idx) = tracker.and_then(|t| t.index_of(&va.block_id))
                && let Some(block) = doc.block(idx)
                && let Some(found) = locate_quote(text, block.range.clone(), &va.quote)
            {
                return Some((va.block_id.clone(), found));
            }
            let mut hits = blocks.iter().filter_map(|(id, r)| {
                locate_quote(text, r.clone(), &va.quote).map(|f| (id.clone(), f))
            });
            let first = hits.next()?;
            if hits.next().is_some() {
                return None;
            }
            Some(first)
        })
        .collect()
}

/// Merges two drop-count lists by reason key, sorted for a stable log line.
fn merge_drop_counts(
    mut base: delu_ai::DropCounts,
    extra: &std::collections::BTreeMap<&'static str, usize>,
) -> delu_ai::DropCounts {
    for (key, n) in extra {
        match base.iter_mut().find(|(k, _)| k == key) {
            Some((_, c)) => *c += n,
            None => base.push((key, *n)),
        }
    }
    base.sort_by_key(|(k, _)| *k);
    base
}

/// How a request came to fit a local model's window.
#[derive(Default)]
struct Fit {
    /// No paragraph under review fits, so nothing is sent.
    too_long: bool,
    /// The reviewed blocks left out.
    unsent: Vec<BlockText>,
    /// Unread paragraphs of `unsent` that do not fit even alone.
    oversize: Vec<delu_ai::BlockId>,
    /// Every paragraph that fits had been read, so this one starts over: the read marks
    /// to drop, so the next presses move through the note again.
    reread: Vec<delu_ai::BlockId>,
}

/// Over the window, the request is rebuilt around as many paragraphs under review as fit,
/// with the headings for sense: unread or changed ones first, the newest edit first, then
/// the note's order. They are sent in the note's order and the rest stays unread. `cap`
/// is `None` for a cloud model or an unknown window; `state` says whether a block was
/// read and when it was last edited.
fn fit_window(
    cap: Option<u32>,
    snapshot: &[BlockText],
    review: &mut Vec<BlockText>,
    request: &mut delu_ai::CompletionRequest,
    state: impl Fn(&delu_ai::BlockId) -> (bool, u64),
    build: impl Fn(&[BlockText], &[BlockText]) -> delu_ai::CompletionRequest,
) -> Fit {
    let mut fit = Fit::default();
    let Some(cap) = cap.map(|c| usize::try_from(c).unwrap_or(usize::MAX)) else {
        return fit;
    };
    if delu_ai::estimate_request_tokens(request) <= cap {
        return fit;
    }
    if review.is_empty() {
        fit.too_long = true;
        return fit;
    }
    let part = |chosen: &[BlockText]| -> Vec<BlockText> {
        snapshot
            .iter()
            .filter(|b| b.heading || chosen.iter().any(|c| c.block_id == b.block_id))
            .cloned()
            .collect()
    };
    let size =
        |chosen: &[BlockText]| delu_ai::estimate_request_tokens(&build(&part(chosen), chosen));
    let base = size(&[]);
    let heading = |id: &delu_ai::BlockId| snapshot.iter().any(|b| b.heading && &b.block_id == id);
    let position = |id: &delu_ai::BlockId| snapshot.iter().position(|b| &b.block_id == id);
    // Headings go along as context anyway; they are reviewed only when nothing else is.
    let prose = review.iter().any(|b| !heading(&b.block_id));
    // Each paragraph's own cost, and whether it was read.
    let mut fitting: Vec<(&BlockText, usize, bool, u64)> = Vec::new();
    for b in review.iter().filter(|b| !prose || !heading(&b.block_id)) {
        let cost = size(std::slice::from_ref(b)).saturating_sub(base);
        let (read, edited) = state(&b.block_id);
        if base + cost <= cap {
            fitting.push((b, cost, read, edited));
        } else if !read {
            fit.oversize.push(b.block_id.clone());
        }
    }
    if fitting.iter().all(|&(_, _, read, _)| read) {
        fit.reread = fitting.iter().map(|f| f.0.block_id.clone()).collect();
    } else {
        fitting.retain(|&(_, _, read, _)| !read);
    }
    fitting.sort_by_key(|&(b, _, _, edited)| (std::cmp::Reverse(edited), position(&b.block_id)));
    let mut total = base;
    let mut chosen: Vec<BlockText> = fitting
        .iter()
        .take_while(|&&(_, cost, _, _)| {
            total += cost;
            total <= cap
        })
        .map(|f| f.0.clone())
        .collect();
    // The costs are each rounded down on their own: build the whole request and check it.
    loop {
        let mut in_order = chosen.clone();
        in_order.sort_by_key(|b| position(&b.block_id));
        *request = build(&part(&in_order), &in_order);
        if delu_ai::estimate_request_tokens(request) <= cap || chosen.len() <= 1 {
            break;
        }
        chosen.pop();
    }
    chosen.sort_by_key(|b| position(&b.block_id));
    fit.too_long = chosen.is_empty() || delu_ai::estimate_request_tokens(request) > cap;
    if fit.too_long {
        chosen.clear();
    }
    fit.unsent = review
        .iter()
        .filter(|b| !chosen.iter().any(|c| c.block_id == b.block_id))
        .cloned()
        .collect();
    *review = chosen;
    fit
}

/// Whether a local server's own count says it did not read the whole prompt: a count at
/// or near the window it had (within a thirty-second of it), or under half of what was
/// sent. The count includes tokens it took from its cache.
fn prompt_was_cut(
    usage: delu_ai::Usage,
    request: &delu_ai::CompletionRequest,
    context_cap: Option<u32>,
) -> bool {
    let counted =
        u64::from(usage.input) + u64::from(usage.cache_read) + u64::from(usage.cache_write);
    if counted == 0 {
        return false;
    }
    // Ollama's window is the one asked for with the request; elsewhere it is what the
    // server reported for the model.
    let window = if request.model.provider == delu_ai::ProviderKind::Ollama {
        let asked = delu_ai::ollama_num_ctx(request);
        Some(context_cap.map_or(asked, |cap| cap.min(asked)))
    } else {
        context_cap
    };
    let near_window = window.is_some_and(|w| counted >= u64::from(w - w / 32));
    let sent = delu_ai::estimate_prompt_tokens(request) as u64;
    let cut = near_window || (sent >= 64 && counted * 2 < sent);
    if cut {
        log::warn!(
            "local server cut the prompt: sent ~{sent} tokens, it counted {counted} (window {window:?})"
        );
    }
    cut
}

/// (settled until the text changes); fresh blocks fail the run (left
/// unchecked for one automatic retry) and are remembered.
fn settle_weak_local(st: &mut NoteState, run: &PendingRun, run_id: u64) {
    use std::hash::{Hash, Hasher};
    let key = |b: &delu_ai::BlockText| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        b.text.hash(&mut h);
        (b.block_id.clone(), h.finish())
    };
    if run
        .plan
        .blocks
        .iter()
        .all(|b| st.weak_retried.contains(&key(b)))
    {
        st.engine.run_completed(run_id);
    } else {
        for b in &run.plan.blocks {
            st.weak_retried.insert(key(b));
        }
        st.engine.run_failed(run_id);
    }
}

/// Starts of automatic runs across the whole library inside the last hour
/// are capped together; this is the window they age out of.
const LIBRARY_HOUR_MS: u64 = 3_600_000;

#[derive(Debug, Clone)]
struct AnnotationMeta {
    kind: Kind,
    fingerprint: String,
    /// The run that made it.
    run_id: u64,
}

/// The key a note's feedback is filed under: its frontmatter id once it has one, else its
/// path. The id survives renames, so the feedback does too.
/// The index of the block whose bytes hold char offset `pos` of `text`.
fn block_at(text: &str, blocks: &[std::ops::Range<usize>], pos: usize) -> Option<usize> {
    let byte = text.char_indices().nth(pos).map_or(text.len(), |(b, _)| b);
    blocks.iter().position(|r| r.contains(&byte))
}

#[cfg(test)]
mod block_tests {
    use super::block_at;

    #[test]
    fn a_char_offset_finds_its_block_even_after_wide_chars() {
        let text = "é one\n\ntwo two\n";
        let blocks = [0..6, 8..15];
        assert_eq!(block_at(text, &blocks, 0), Some(0));
        assert_eq!(block_at(text, &blocks, 7), Some(1));
        assert_eq!(block_at(text, &blocks, 3), Some(0));
        assert_eq!(block_at(text, &blocks, 99), None);
    }
}

/// Maps a frontier (block id, char offset) through one sync's lineage by text
/// identity: a span holding the offset carries it to the new block; a deleted
/// span clamps to the nearest preceding surviving position (or the first
/// surviving span); a vanished block clamps to the end of the nearest
/// preceding surviving block, else `None`.
fn map_frontier(
    before: Option<(delu_ai::BlockId, usize)>,
    updates: &[delu_ai::BlockUpdate],
    removed: &[delu_ai::BlockId],
    old_order: &[delu_ai::BlockId],
    tracker: &BlockTracker,
) -> Option<(delu_ai::BlockId, usize)> {
    let (fid, off) = before?;
    let spans: Vec<(&delu_ai::BlockId, usize, usize, usize, usize)> = updates
        .iter()
        .flat_map(|u| {
            u.from
                .iter()
                .filter(|s| s.block_id == fid)
                .map(move |s| (&u.block_id, s.start, s.end, s.new_start, s.new_end))
        })
        .collect();
    if !spans.is_empty() {
        for &(new_id, start, end, new_start, _) in &spans {
            if start <= off && off < end {
                return Some((new_id.clone(), new_start + (off - start)));
            }
        }
        if let Some(&(new_id, _, _, _, new_end)) = spans.iter().rev().find(|s| s.2 <= off) {
            return Some((new_id.clone(), new_end));
        }
        let &(new_id, _, _, new_start, _) = spans.first()?;
        return Some((new_id.clone(), new_start));
    }
    if removed.contains(&fid) {
        let pos = old_order.iter().position(|id| id == &fid)?;
        for oid in old_order[..pos].iter().rev() {
            if let Some(text) = tracker.text_of(oid) {
                return Some((oid.clone(), text.chars().count()));
            }
        }
        return None;
    }
    tracker
        .text_of(&fid)
        .map(|text| (fid.clone(), off.min(text.chars().count())))
}

/// True when `path` is one of `folders` or inside one.
fn in_skipped(folders: &[String], path: &VaultPath) -> bool {
    let path = path.as_str();
    folders.iter().any(|f| {
        let f = f.trim_matches('/');
        !f.is_empty()
            && path
                .strip_prefix(f)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

fn note_key<V: Vault, C: Clock, I: IdGen>(ws: &Workspace<V, C, I>, path: &VaultPath) -> NoteId {
    match ws.note(path).and_then(|n| n.id.as_ref()) {
        Some(id) => NoteId::new(id.as_str()),
        None => NoteId::new(path.as_str()),
    }
}

/// What happened when the author argued back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyOutcome {
    /// The author's reply, stored on the annotation.
    pub user_reply: ReplyId,
    /// The reader's answer, if the model call worked.
    pub ai_reply: Option<ReplyId>,
    /// Why there is no answer, if the model call failed. The author's reply is kept anyway.
    pub ai_error: Option<LlmError>,
    /// The model that answered (or was asked) and what the call used, for the spend ledger.
    pub call: Option<(String, delu_ai::Usage)>,
}

/// The second reader for a vault: one engine per open note, one feedback ledger, one model.
///
/// UI-free and single-threaded. Time comes in as `now` (Unix milliseconds) and ids from the
/// [`Workspace`]'s own [`IdGen`]. The workspace is passed to each call, not owned, so the
/// editor keeps using it for edits.
///
/// ```
/// use std::sync::Arc;
/// use delu_ai::{EnvState, MockLlm, ModelRef, ProviderKind, ReaderSettings};
/// use delu_core::Workspace;
/// use delu_ports::{FixedClock, MemoryVault, SeqUlidGen, VaultPath};
/// use delu_reader::{BlockRef, ReaderSession};
/// use futures::executor::block_on;
///
/// let vault = MemoryVault::new();
/// vault.put("essay.md", "# Essay\n\nDraft.\n")?;
/// let mut ws = block_on(Workspace::open(vault, FixedClock::new(0), SeqUlidGen::new()))?;
/// let path = VaultPath::new("essay.md")?;
/// let model = ModelRef { provider: ProviderKind::Ollama, model: "mock".into() };
/// let mut reader = ReaderSession::new(Arc::new(MockLlm::new()), model, ReaderSettings::default());
/// block_on(async {
///     reader.open_note(&ws, &path)?;
///     // The editor splices the author's new paragraph in, then tells the reader.
///     let text = "Everyone always agrees that parking mandates are essential for every city \
///                 and nobody has ever shown otherwise in any town, so the matter is settled.";
///     ws.apply_block_edit(&path, 1, text).await?;
///     reader.block_edited(&ws, &path, &BlockRef::Index(1), 0)?;
///     reader.cursor_left_block(&path, &BlockRef::Index(1), 1_000)?;
///     let env = EnvState { focused: true, on_battery: false, low_power: false };
///     for run in reader.tick(&ws, 1_000, env) {
///         let outcome = reader.run(&mut ws, run, 1_000).await?;
///         let note = outcome.created().first().expect("one margin note");
///         assert!(text.contains(&note.anchor.exact));
///     }
///     Ok::<(), Box<dyn std::error::Error>>(())
/// })?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct ReaderSession<L> {
    llm: SharedLlm<L>,
    model: ModelRef,
    /// Which tier each task runs on (only providers with a tier map use it).
    tiers: TierSettings,
    /// The gate every note's engine uses (`None`: the heuristics).
    gate: Option<Arc<dyn delu_ai::Gate>>,
    /// The known context cap, in tokens, of a local model, when the server reports one
    /// (or the host fixes the one it sets per request, as with Ollama). `None` means
    /// unknown: local runs then go ahead unchecked. Only local runs consult it.
    local_context_cap: Option<u32>,
    settings: ReaderSettings,
    /// A non-reversible fingerprint of the key or sign-in in use (never
    /// the key): part of what a stop is matched against.
    key: String,
    /// What a call would use now (provider, model, key fingerprint),
    /// pushed into every open note's engine so its gate can match stops.
    subject: delu_ai::StopSubject,
    feedback: Feedback,
    /// Folders the person told Delu to skip (see [`ReaderSession::set_skipped_folders`]).
    skipped: Vec<String>,
    notes: BTreeMap<VaultPath, NoteState>,
    meta: BTreeMap<AnnotationId, AnnotationMeta>,
    /// Embeddings for earlier-note retrieval; `None` means keyword overlap.
    embedder: Option<Arc<dyn Embedder>>,
    /// Built on the first retrieval that uses `embedder`.
    semantic: Mutex<Option<SemanticIndex>>,
    /// Keywords per note for retrieval without embeddings, re-read only when a note changes.
    keywords: Mutex<KeywordIndex>,
    /// Automatic run starts across every open note (the hourly cap counts
    /// the library together, not note by note).
    library_runs: Vec<u64>,
    /// When the last restored pending read started: the next one waits the
    /// 90 s gap after it, across notes.
    restored_last_start: Option<u64>,
}

impl<L> std::fmt::Debug for ReaderSession<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderSession")
            .field("model", &self.model)
            .field("open_notes", &self.notes.len())
            .finish_non_exhaustive()
    }
}

impl<L: LlmClient> ReaderSession<L> {
    /// A session with no open notes and an empty feedback ledger.
    pub fn new(llm: SharedLlm<L>, model: ModelRef, settings: ReaderSettings) -> Self {
        let subject = delu_ai::StopSubject {
            provider: Some(model.provider.clone()),
            model: model.model.clone(),
            key: String::new(),
        };
        Self {
            llm,
            model,
            tiers: TierSettings::default(),
            gate: None,
            local_context_cap: None,
            settings,
            key: String::new(),
            subject,
            feedback: Feedback::default(),
            skipped: Vec::new(),
            notes: BTreeMap::new(),
            meta: BTreeMap::new(),
            embedder: None,
            semantic: Mutex::new(None),
            keywords: Mutex::new(KeywordIndex::default()),
            library_runs: Vec::new(),
            restored_last_start: None,
        }
    }

    /// Automatic run starts across the library inside the last hour, oldest first.
    pub fn library_run_starts(&self, now: u64) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .library_runs
            .iter()
            .copied()
            .filter(|&t| now.saturating_sub(t) < LIBRARY_HOUR_MS)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn library_recent(&mut self, now: u64) -> Vec<u64> {
        self.library_runs
            .retain(|&t| now.saturating_sub(t) < LIBRARY_HOUR_MS);
        self.library_run_starts(now)
    }

    /// Records one automatic start in the library ledger (and the restored
    /// pacing when `restored` held the note).
    fn record_library_run(&mut self, now: u64, restored: bool) {
        self.library_runs
            .retain(|&t| now.saturating_sub(t) < LIBRARY_HOUR_MS);
        self.library_runs.push(now);
        if restored {
            self.restored_last_start = Some(now);
        }
    }

    /// The folders Delu skips, as paths from the library root (`Journal`, `Work/Private`; a
    /// single note's path works too). A note in one is never read or sent by itself: no
    /// automatic read starts for it, and no passage of it goes with a read of another note.
    /// A check the person asks for on the note itself still reads it.
    pub fn set_skipped_folders(&mut self, folders: Vec<String>) {
        self.skipped = folders;
    }

    /// True when `path` is in a folder Delu skips.
    #[must_use]
    pub fn skips(&self, path: &VaultPath) -> bool {
        in_skipped(&self.skipped, path)
    }

    /// Turns meaning-based retrieval of earlier notes on (`Some`) or off (`None`).
    ///
    /// With an embedder, related blocks are the nearest neighbours by meaning. Without one, or
    /// while the embedder is not [`available`](Embedder::available) (its model failed to load),
    /// they are the blocks that share the most keywords. A lazy embedder is not asked to load its
    /// model until the first run that needs related notes, so pass `None` whenever contradiction
    /// search is off.
    pub fn set_embedder(&mut self, embedder: Option<Arc<dyn Embedder>>) {
        self.embedder = embedder;
        *self.semantic.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// True if a run would use embeddings (one is set and it loaded). Loads a lazy model.
    pub fn uses_embeddings(&self) -> bool {
        self.embedder.as_ref().is_some_and(|e| e.available())
    }

    /// True when a block of another note is strongly related to `text`
    /// ([`STRONG_SIMILARITY`]). Only with embeddings: shared keywords are too coarse to call a
    /// block strongly related, and this runs for each settled paragraph.
    fn strongly_related<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        text: &str,
    ) -> bool {
        let Some(e) = self.embedder.as_ref().filter(|e| e.available()) else {
            return false;
        };
        let mut slot = self.semantic.lock().unwrap_or_else(PoisonError::into_inner);
        let index = slot.get_or_insert_with(|| SemanticIndex::new(Arc::clone(e)));
        let out = |p: &VaultPath| p == path || self.skips(p);
        index.strongest(ws, &out, text) >= STRONG_SIMILARITY
    }

    /// True when a run of a note may carry passages of other notes: `contradiction` is enabled
    /// and not muted in the note. Off, no earlier note is searched or sent (C09-01).
    fn wants_earlier(&self, enabled: &[Kind], key: &NoteId, now: u64) -> bool {
        enabled.contains(&Kind::Contradiction)
            && !self.feedback.is_muted(key, Kind::Contradiction, now)
    }

    fn related<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        blocks: &[delu_ai::BlockText],
    ) -> Vec<Earlier> {
        // Never the note itself, and never a note in a skipped folder.
        let out = |p: &VaultPath| p == path || self.skips(p);
        if let Some(e) = self.embedder.as_ref().filter(|e| e.available()) {
            let mut slot = self.semantic.lock().unwrap_or_else(PoisonError::into_inner);
            let index = slot.get_or_insert_with(|| SemanticIndex::new(Arc::clone(e)));
            return index.retrieve(ws, &out, blocks, MAX_EARLIER);
        }
        self.keywords
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retrieve(ws, &out, blocks, MAX_EARLIER)
    }

    /// Starts from a saved feedback ledger. Feedback filed under a note's path (from before
    /// the note had an id) moves to the id when the note is next opened or annotated.
    #[must_use]
    pub fn with_feedback(mut self, feedback: Feedback) -> Self {
        self.feedback = feedback;
        self
    }

    /// The model client, shareable so a run can be sent while the session is used for edits.
    pub fn client(&self) -> SharedLlm<L> {
        SharedLlm::clone(&self.llm)
    }

    /// Switches the model client and the model every later run asks (the provider changed in
    /// settings). A run already sent still finishes with the reply it gets.
    pub fn set_llm(&mut self, llm: SharedLlm<L>, model: ModelRef) {
        self.llm = llm;
        self.model = model;
        self.sync_engines();
    }

    /// Sets the non-reversible fingerprint of the key or sign-in in use
    /// (never the key). A changed fingerprint ends the stops raised under
    /// the old one by itself.
    pub fn set_key_stamp(&mut self, key: String) {
        if self.key != key {
            self.key = key;
            self.sync_engines();
        }
    }

    /// What a call for `task` would use now: the effective model of the
    /// choice (tiers included) and the credential fingerprint.
    fn subject_for(&self, task: AiTask) -> delu_ai::StopSubject {
        let (model, _) = self.model_for(task);
        delu_ai::StopSubject {
            provider: Some(model.provider),
            model: model.model,
            key: self.key.clone(),
        }
    }

    /// Pushes the current subject and stops into every open note's engine,
    /// so each gate matches against what a call would use now: nothing has
    /// to be lowered when the choice changes.
    fn sync_engines(&mut self) {
        self.subject = self.subject_for(AiTask::Critique);
        let subject = &self.subject;
        let stops = &self.settings.stops;
        for st in self.notes.values_mut() {
            st.engine.set_subject(subject);
            st.engine.set_stops(stops);
        }
    }

    /// Holds a stop the clock pushed further off than its own length to one
    /// length from `now`: done here, where the clock is, so a clock set back
    /// cannot stretch a wait (the engines get the repaired list in
    /// [`Self::sync_engines`]).
    fn repair_stops(&mut self, now: u64) {
        for s in &mut self.settings.stops {
            s.repair(now);
        }
    }

    /// Drops every stop that is no longer true for a successful call on
    /// `model` with the key in use: the key and model just worked.
    fn clear_stops_for(&mut self, model: &ModelRef, now: u64) {
        let subject = delu_ai::StopSubject {
            provider: Some(model.provider.clone()),
            model: model.model.clone(),
            key: self.key.clone(),
        };
        self.settings.stops.retain(|s| !s.holds(now, &subject));
        let stops = &self.settings.stops;
        for st in self.notes.values_mut() {
            st.engine.set_stops(stops);
        }
    }

    /// Raises the stop `e` calls for on `model` (if it calls for one): the one place a
    /// failed run becomes a hold on automatic calls. The stop is kept once per subject and
    /// reason, and every open note's engine sees it.
    fn raise_failure_stop(&mut self, e: &delu_ai::LlmError, model: &ModelRef, now: u64) -> bool {
        let Some(stop) = crate::error::stop_for_failure(e, model, &self.key, now) else {
            return false;
        };
        self.settings.stops.retain(|s| {
            !(s.provider == stop.provider
                && s.model == stop.model
                && s.key == stop.key
                && s.reason == stop.reason)
        });
        self.settings.stops.push(stop);
        let stops = &self.settings.stops;
        for st in self.notes.values_mut() {
            st.engine.set_stops(stops);
        }
        true
    }

    /// The provider's own answer to "which models do I offer", for what the
    /// next call would use: a model-gone stop for a model it names again is
    /// no longer true (the provider offers it again), so it ends here.
    /// `models` empty is no answer and ends nothing. Returns whether one
    /// ended (the host then saves the shorter list).
    pub fn set_listed_models(
        &mut self,
        provider: &delu_ai::ProviderKind,
        models: &[String],
    ) -> bool {
        if models.is_empty() {
            return false;
        }
        let before = self.settings.stops.len();
        self.settings.stops.retain(|s| {
            !(s.reason.is_model()
                && &s.provider == provider
                && models.iter().any(|m| m == &s.model))
        });
        let ended = self.settings.stops.len() != before;
        if ended {
            let stops = &self.settings.stops;
            for st in self.notes.values_mut() {
                st.engine.set_stops(stops);
            }
        }
        ended
    }

    /// The person pressed Check me on what the next call would use: a
    /// model-gone stop for exactly that provider and model no longer
    /// refuses it, since they asked for it again by name. A model that is
    /// still gone fails again and raises a fresh stop.
    fn end_gone_stop_for_press(&mut self, task: AiTask) {
        let subject = self.subject_for(task);
        let Some(provider) = subject.provider else {
            return;
        };
        let before = self.settings.stops.len();
        self.settings.stops.retain(|s| {
            !(s.reason.is_model() && s.provider == provider && s.model == subject.model)
        });
        if self.settings.stops.len() != before {
            let stops = &self.settings.stops;
            for st in self.notes.values_mut() {
                st.engine.set_stops(stops);
            }
        }
    }

    /// The model every run asks.
    pub fn model(&self) -> &ModelRef {
        &self.model
    }

    /// Holds every open note's blocks as they are: nothing is read on its own until its text
    /// changes (see [`delu_ai::ReaderEngine::hold_unread`]).
    pub fn hold_unread(&mut self) {
        for st in self.notes.values_mut() {
            st.engine.hold_unread();
        }
    }

    /// Uses `gate` in front of every note's runs from now on (a decision model's gate, see
    /// `delu_ai::JevGate`). Notes already open switch at once; skips remembered so far are forgotten.
    pub fn set_gate(&mut self, gate: Option<Arc<dyn delu_ai::Gate>>) {
        for st in self.notes.values_mut() {
            st.engine.set_gate(
                gate.clone()
                    .unwrap_or_else(|| Arc::new(delu_ai::HeuristicGate)),
            );
        }
        self.gate = gate;
    }

    /// Sets the known context cap (tokens) of the local model, or `None` when the server
    /// does not report one. With a cap, `prepare` first shrinks an over-long local request
    /// (no earlier passages, as many paragraphs under review as fit) and only declines to
    /// send it when none fits; without one, local runs go ahead. Cloud runs never consult it.
    pub fn set_local_context_cap(&mut self, cap: Option<u32>) {
        self.local_context_cap = cap;
    }

    /// Settled blocks of `path` that the decision model has not been asked about yet.
    pub fn blocks_for_remote(&self, path: &VaultPath, now: u64) -> Vec<BlockText> {
        if self.skips(path) {
            return Vec::new();
        }
        self.notes
            .get(path)
            .map_or_else(Vec::new, |st| st.engine.blocks_for_remote(now))
    }

    /// Records the decision model's answer for a block (ignored if the block's text changed).
    pub fn record_remote(
        &mut self,
        path: &VaultPath,
        block: &delu_ai::BlockId,
        content_hash: u64,
        signals: delu_ai::RemoteSignals,
    ) {
        if let Some(st) = self.notes.get_mut(path) {
            st.engine.record_remote(block, content_hash, signals);
        }
    }

    /// The model and effort for `task`: the tier's model where the provider has a tier map,
    /// else the one chosen model with thinking off. A chat task set to the decision tier (which
    /// writes no text) runs on the light tier.
    pub fn model_for(&self, task: AiTask) -> (ModelRef, Thinking) {
        let mut tier = self.tiers.tier(task);
        if tier == delu_ai::ModelTier::Decision {
            tier = delu_ai::ModelTier::Light;
        }
        match self.model.provider.tier_model_for(tier, &self.model.model) {
            Some(m) => (
                ModelRef {
                    provider: self.model.provider.clone(),
                    model: m.model.clone(),
                },
                m.thinking,
            ),
            None => (self.model.clone(), Thinking::Off),
        }
    }

    /// The lowest severity shown from an automatic run of `task`: the cut-off of the tier's model
    /// (see [`delu_ai::TierModel::min_severity_auto`]); everything when the provider has no tier map.
    pub fn min_severity_for(&self, task: AiTask) -> delu_ai::Severity {
        let mut tier = self.tiers.tier(task);
        if tier == delu_ai::ModelTier::Decision {
            tier = delu_ai::ModelTier::Light;
        }
        self.model
            .provider
            .tier_model_for(tier, &self.model.model)
            .map_or(delu_ai::Severity::Minor, |m| m.min_severity_auto)
    }

    /// The current reader settings.
    pub fn settings(&self) -> &ReaderSettings {
        &self.settings
    }

    /// Every note the session holds open (the host saves what each still
    /// owes after a look).
    pub fn open_paths(&self) -> Vec<VaultPath> {
        self.notes.keys().cloned().collect()
    }

    /// What the next automatic call would use, for matching stops: the
    /// effective critique model and the credential fingerprint (never the
    /// key).
    pub fn stop_subject(&self) -> delu_ai::StopSubject {
        self.subject_for(AiTask::Critique)
    }

    /// The stop that holds for what the next automatic call would use now.
    pub fn active_stop(&self, now: u64) -> Option<&delu_ai::Stop> {
        let subject = self.stop_subject();
        self.settings.stops.iter().find(|s| s.holds(now, &subject))
    }

    /// Changes the settings for every open note and every note opened later.
    pub fn set_settings(&mut self, settings: ReaderSettings) {
        for st in self.notes.values_mut() {
            st.engine.set_settings(settings.clone());
        }
        self.settings = settings;
    }

    /// What the author has done with annotations. Save it to keep "fewer like this" and mutes.
    pub fn feedback(&self) -> &Feedback {
        &self.feedback
    }

    /// True once `kind` has been dismissed twice: offer "fewer like this".
    pub fn suggest_fewer(&self, kind: Kind) -> bool {
        self.feedback.suggest_fewer(kind)
    }

    /// True while `kind` is muted in the note (three dismissals in a row, for 7 days).
    pub fn is_muted<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        kind: Kind,
        now: u64,
    ) -> bool {
        self.feedback.is_muted(&note_key(ws, path), kind, now)
    }

    /// The session id of the block at `index` in the latest parse of an open note.
    pub fn block_id(&self, path: &VaultPath, index: usize) -> Option<&delu_ai::BlockId> {
        self.notes.get(path)?.tracker.id_at(index)
    }

    /// Where reading has reached in `path` (see [`ReadFrontier`]), or `None`
    /// before any run of this session completed. Display state only: no read
    /// or gate decision consults it.
    pub fn read_frontier(&self, path: &VaultPath) -> Option<ReadFrontier> {
        let st = self.notes.get(path)?;
        let (id, off) = st.frontier.as_ref()?;
        let text = st.tracker.text_of(id)?;
        Some(ReadFrontier {
            block_text: text.to_owned(),
            offset: (*off).min(text.chars().count()),
        })
    }

    /// Starts tracking a note. Nothing is reviewed until the author edits it or asks.
    ///
    /// # Errors
    /// [`ReaderError::Core`] if the workspace does not know the note.
    pub fn open_note<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
    ) -> Result<(), ReaderError> {
        if self.notes.contains_key(path) {
            return Ok(());
        }
        let text = ws
            .text(path)
            .ok_or_else(|| delu_core::Error::NoSuchNote(path.to_string()))?;
        let mut tracker = BlockTracker::default();
        tracker.sync(delu_md::parse(text).blocks(), None);
        let key = note_key(ws, path);
        // A rename the caller never announced (the file watcher saw the new
        // path first): the tracked state — tracker, engine, a run in flight
        // — moves to the new path instead of starting over or stranding the
        // old entry. Only a file-carried id can match another path; a
        // path-keyed note's key is its own path. Two files sharing one id
        // (a copy not yet repaired) take turns holding the state; repair at
        // library open removes that state.
        if key.as_str() != path.as_str()
            && let Some(old) = self
                .notes
                .iter()
                .find(|(p, st)| *p != path && st.key == key)
                .map(|(p, _)| p.clone())
            && let Some(st) = self.notes.remove(&old)
        {
            self.notes.insert(path.clone(), st);
            return Ok(());
        }
        let mut engine = ReaderEngine::new(key.clone(), self.settings.clone());
        engine.set_subject(&self.subject);
        if let Some(g) = &self.gate {
            engine.set_gate(Arc::clone(g));
        }
        self.notes.insert(
            path.clone(),
            NoteState {
                key,
                engine,
                tracker,
                frontier: None,
                streaming: None,
                restored_pending: false,
                weak_retried: std::collections::BTreeSet::new(),
            },
        );
        Ok(())
    }

    /// Files the note's feedback under its current key. When the key has changed (the note
    /// gained its frontmatter id), the note's feedback moves to the new key. Returns the key.
    fn sync_key<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
    ) -> Result<NoteId, ReaderError> {
        let key = note_key(ws, path);
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        if st.key != key {
            self.feedback.rekey_note(&st.key, &key);
            st.key = key.clone();
        }
        Ok(key)
    }

    /// Stops tracking a note. A run still in flight for it is discarded when it finishes.
    pub fn close_note(&mut self, path: &VaultPath) {
        self.notes.remove(path);
    }

    /// The note at `from` is now at `to` (its title was typed, or it moved):
    /// its tracker, engine and any run in flight move with it, so a check
    /// started under the old path lands on the renamed note. The note's key
    /// is unchanged when it has a file-carried id; a path-keyed note is
    /// rekeyed to the new path (its feedback moves with it).
    pub fn rename_note(&mut self, from: &VaultPath, to: &VaultPath) {
        if from == to {
            return;
        }
        let Some(mut st) = self.notes.remove(from) else {
            return;
        };
        if st.key.as_str() == from.as_str() {
            let new_key = NoteId::new(to.as_str());
            self.feedback.rekey_note(&st.key, &new_key);
            st.key = new_key;
        }
        self.notes.insert(to.clone(), st);
    }

    /// Matches the note's current text against what the session knows and tells the engine
    /// about every block that changed or vanished. An in-flight run that covers one is
    /// cancelled.
    fn sync<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        hint: Option<usize>,
        now: u64,
    ) -> Result<(), ReaderError> {
        let text = ws
            .text(path)
            .ok_or_else(|| delu_core::Error::NoSuchNote(path.to_string()))?;
        let doc = delu_md::parse(text);
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        let old_order = st.tracker.ids_in_order();
        let frontier_before = st.frontier.clone();
        let report = st.tracker.sync(doc.blocks(), hint);
        let mapped = map_frontier(
            frontier_before,
            &report.updates,
            &report.removed,
            &old_order,
            &st.tracker,
        );
        st.frontier = mapped;
        // Structural syncs carry baselines and pending through the lineage;
        // only real word edits originate pending (spec I1).
        st.engine.apply_sync(&report.updates, &report.removed, now);
        Ok(())
    }

    /// The editor changed a block (after splicing it through the workspace). The block is
    /// matched to its session id, the engine is told, and a run in flight over it is
    /// cancelled.
    ///
    /// Returns true if this cancelled the run in flight.
    ///
    /// # Errors
    /// [`ReaderError::UnknownBlock`] if `block` is not a block of the note;
    /// [`ReaderError::Core`] if the workspace does not know the note.
    pub fn block_edited<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        block: &BlockRef,
        now: u64,
    ) -> Result<bool, ReaderError> {
        self.open_note(ws, path)?;
        let hint = match block {
            BlockRef::Index(i) => Some(*i),
            BlockRef::Id(id) => self.notes.get(path).and_then(|st| st.tracker.index_of(id)),
        };
        let hint = hint.ok_or_else(|| ReaderError::UnknownBlock(format!("{block:?}")))?;
        let before = self.in_flight_id(path);
        self.sync(ws, path, Some(hint), now)?;
        // The named block counts as edited even if its text looks unchanged to the tracker.
        let text = ws.text(path).unwrap_or_default();
        let doc = delu_md::parse(text);
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        let target = doc
            .block(hint)
            .filter(|b| reviewable(b))
            .zip(st.tracker.id_at(hint).cloned());
        match target {
            Some((b, id)) => {
                st.engine.on_block_edited(&id, &b.text, now);
            }
            None if doc.block(hint).is_none() => {
                return Err(ReaderError::UnknownBlock(format!("{block:?}")));
            }
            None => {}
        }
        Ok(before.is_some() && st.engine.in_flight().is_none())
    }

    fn in_flight_id(&self, path: &VaultPath) -> Option<u64> {
        self.notes.get(path)?.engine.in_flight().map(|p| p.run_id)
    }

    /// Re-reads a note after a change the editor did not report block by block (a file
    /// watcher, a paste that touched many blocks).
    ///
    /// # Errors
    /// [`ReaderError::Core`] if the workspace does not know the note.
    pub fn note_changed<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        now: u64,
    ) -> Result<(), ReaderError> {
        self.open_note(ws, path)?;
        self.sync(ws, path, None, now)
    }

    /// The cursor moved out of a block: it may now count as settled.
    ///
    /// # Errors
    /// [`ReaderError::NoteNotOpen`] or [`ReaderError::UnknownBlock`].
    pub fn cursor_left_block(
        &mut self,
        path: &VaultPath,
        block: &BlockRef,
        now: u64,
    ) -> Result<(), ReaderError> {
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        let id = st
            .tracker
            .resolve(block)
            .map(|(_, id)| id.clone())
            .ok_or_else(|| ReaderError::UnknownBlock(format!("{block:?}")))?;
        st.engine.on_cursor_left_block(&id, now);
        Ok(())
    }

    /// "Check me" (⌘↵): reads the given blocks now. Ignores focus, battery, cooldown and the
    /// hourly cap, and also shows low-confidence notes.
    ///
    /// # Errors
    /// [`ReaderError::UnknownBlock`] for a block that is not in the note;
    /// [`ReaderError::Engine`] if a run is already in flight or every block is empty.
    pub fn check_me<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        blocks: &[BlockRef],
        now: u64,
    ) -> Result<PendingRun, ReaderError> {
        self.check_blocks(ws, path, blocks, now, &[])
    }

    /// "Check selection" / "Check from here": reads only the given blocks now, and keeps
    /// only margin notes whose quote overlaps each block's `inside` text (the whole block
    /// when `inside` is `None`, or when the inside text is no longer found in it).
    ///
    /// # Errors
    /// As [`ReaderSession::check_me`].
    pub fn check_scoped<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        windows: &[ScopeWindow],
        now: u64,
    ) -> Result<PendingRun, ReaderError> {
        let refs: Vec<BlockRef> = windows.iter().map(|w| w.block.clone()).collect();
        self.check_blocks(ws, path, &refs, now, windows)
    }

    /// The refusal for a model the provider no longer offers: nothing is
    /// sent to it, automatic or manual, until another model is picked. Read
    /// from the stops that still hold for what `task` would use now, so
    /// picking another model (or going back to a still-gone one) needs no
    /// stored switch.
    fn gone_refusal(&self, task: AiTask, now: u64) -> Option<ReaderError> {
        let subject = self.subject_for(task);
        let stop = self
            .settings
            .stops
            .iter()
            .find(|s| s.reason.is_model() && s.holds(now, &subject))?;
        Some(ReaderError::from(delu_ai::LlmError::ModelGone {
            model: stop.model.clone(),
            provider: stop.provider.display_name().to_owned(),
        }))
    }

    fn check_blocks<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        blocks: &[BlockRef],
        now: u64,
        windows: &[ScopeWindow],
    ) -> Result<PendingRun, ReaderError> {
        // Their own press is a probe: a gone stop for this exact model does
        // not refuse it (the model may have come back).
        self.end_gone_stop_for_press(AiTask::CheckMe);
        if let Some(refused) = self.gone_refusal(AiTask::CheckMe, now) {
            return Err(refused);
        }
        self.open_note(ws, path)?;
        self.sync(ws, path, None, now)?;
        let doc = delu_md::parse(ws.text(path).unwrap_or_default());
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        let mut ids = Vec::new();
        let mut windows_by_id = Vec::new();
        for r in blocks {
            let Some((i, id)) = st.tracker.resolve(r) else {
                // A block that exists but carries no text (an empty paragraph the editor
                // keeps, an id line) has nothing to read: skip it. Only a block that is not
                // in the note at all is an error.
                if matches!(r, BlockRef::Index(i) if doc.block(*i).is_some()) {
                    continue;
                }
                return Err(ReaderError::UnknownBlock(format!("{r:?}")));
            };
            if let Some(b) = doc.block(i).filter(|b| reviewable(b)) {
                // Registration only: a manual run sets the baseline on
                // completion, so a failed Check me leaves nothing dirty.
                st.engine.track_block(id, &b.text);
                ids.push(id.clone());
                windows_by_id.push((
                    id.clone(),
                    windows
                        .iter()
                        .find(|w| &w.block == r)
                        .and_then(|w| w.inside.clone()),
                ));
            }
        }
        let plan = st.engine.manual_request(&ids, now)?;
        // A manual read of this note settles its restored pending read.
        st.restored_pending = false;
        let mut run = self.prepare(ws, path, plan);
        if !windows.is_empty() {
            let allowed: Vec<(delu_ai::BlockId, std::ops::Range<usize>)> = run
                .plan
                .blocks
                .iter()
                .map(|b| {
                    let text = run
                        .snapshot
                        .iter()
                        .find(|s| s.block_id == b.block_id)
                        .map_or("", |s| s.text.as_str());
                    let inside = windows_by_id
                        .iter()
                        .find(|(id, _)| id == &b.block_id)
                        .and_then(|(_, s)| s.as_deref());
                    let range = inside
                        .and_then(|s| byte_range_of(text, s))
                        .unwrap_or(0..text.len());
                    (b.block_id.clone(), range)
                })
                .collect();
            run.plan.allowed.clone_from(&allowed);
            run.allowed = allowed;
        }
        Ok(run)
    }

    /// A voice note was filed: reads the inserted blocks as an automatic run (voice-capture spec §9).
    /// Allowed on battery, counted in the hourly cap, spaced 90 s from the last run.
    ///
    /// # Errors
    /// [`ReaderError::UnknownBlock`] for a block not in the note, [`ReaderError::Engine`] when a gate
    /// holds the read ([`delu_ai::EngineError::WaitUntil`] says when it may run).
    pub fn filed<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        blocks: &[BlockRef],
        now: u64,
        env: EnvState,
    ) -> Result<PendingRun, ReaderError> {
        if self.skips(path) {
            return Err(ReaderError::Skipped);
        }
        self.open_note(ws, path)?;
        self.sync(ws, path, None, now)?;
        let doc = delu_md::parse(ws.text(path).unwrap_or_default());
        let st = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?;
        let mut ids = Vec::new();
        for r in blocks {
            let Some((i, id)) = st.tracker.resolve(r) else {
                // A block that exists but carries no text (an empty paragraph the editor
                // keeps, an id line) has nothing to read: skip it. Only a block that is not
                // in the note at all is an error.
                if matches!(r, BlockRef::Index(i) if doc.block(*i).is_some()) {
                    continue;
                }
                return Err(ReaderError::UnknownBlock(format!("{r:?}")));
            };
            if let Some(b) = doc.block(i).filter(|b| reviewable(b)) {
                st.engine.on_block_edited(id, &b.text, now);
                ids.push(id.clone());
            }
        }
        let plan = st.engine.filed_request(&ids, now, env)?;
        let restored = st.restored_pending;
        if restored {
            st.restored_pending = false;
        }
        self.record_library_run(now, restored);
        Ok(self.prepare(ws, path, plan))
    }

    /// An explicit save of `path` landed and "Also check on manual saves" is on: reads every
    /// dirty block of the note now, under the automatic gates (see
    /// [`delu_ai::ReaderEngine::on_save_request`]). `None` when the trigger is off, a gate
    /// holds it, or nothing is dirty.
    ///
    /// # Errors
    /// [`ReaderError::NoteNotOpen`] is impossible after `open_note`; the error type is the
    /// session's, for the sync.
    pub fn on_save<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        now: u64,
        env: EnvState,
    ) -> Result<Option<PendingRun>, ReaderError> {
        self.repair_stops(now);
        self.sync_engines();
        if self.skips(path) || self.gone_refusal(AiTask::Critique, now).is_some() {
            return Ok(None);
        }
        self.open_note(ws, path)?;
        self.sync(ws, path, None, now)?;
        // The library hourly cap counts on-save reads too.
        let cap = self
            .notes
            .get(path)
            .map_or(0, |st| st.engine.settings().hourly_cap as usize);
        if cap > 0 && self.library_recent(now).len() >= cap {
            return Ok(None);
        }
        let restored = self.notes.get(path).is_some_and(|st| st.restored_pending);
        let plan = self
            .notes
            .get_mut(path)
            .ok_or_else(|| ReaderError::NoteNotOpen(path.to_string()))?
            .engine
            .on_save_request(now, env);
        if plan.is_some() {
            self.record_library_run(now, restored);
            if restored && let Some(st) = self.notes.get_mut(path) {
                st.restored_pending = false;
            }
        }
        Ok(plan.map(|plan| self.prepare(ws, path, plan)))
    }

    /// Advances every open note's engine. Returns the runs that should start now: none
    /// unless the window is focused, power allows, the cooldown and hourly cap are clear and
    /// a paragraph has settled.
    pub fn tick<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        now: u64,
        env: EnvState,
    ) -> Vec<PendingRun> {
        self.repair_stops(now);
        self.sync_engines();
        if self.gone_refusal(AiTask::Critique, now).is_some() {
            return Vec::new();
        }
        // Local retrieval runs before the gate: a paragraph the decision model would skip still
        // asks for contradiction when an earlier note is strongly related (it cannot see them).
        // Once per text of a block; embeddings only, so no model call and no tokens.
        let this: &Self = self;
        let looked: Vec<(VaultPath, delu_ai::BlockId, u64, bool)> = this
            .notes
            .iter()
            .filter(|(p, _)| !this.skips(p))
            .flat_map(|(p, st)| {
                // With contradiction off or muted no other note is searched at all.
                let wanted = this.wants_earlier(&st.engine.settings().enabled_kinds, &st.key, now);
                st.engine.blocks_for_related(now).into_iter().map(move |b| {
                    let strong = wanted && this.strongly_related(ws, p, &b.text);
                    (
                        p.clone(),
                        b.block_id,
                        delu_ai::content_hash(&b.text),
                        strong,
                    )
                })
            })
            .collect();
        for (p, id, hash, strong) in looked {
            if let Some(st) = self.notes.get_mut(&p) {
                st.engine.record_related(&id, hash, strong);
            }
        }
        // Due notes in wake order (path breaks ties): the hourly cap counts
        // the library together, and restored reads start one at a time,
        // the 90 s gap apart, across notes. The per-note gap still applies
        // inside each engine.
        let mut order: Vec<VaultPath> = self
            .notes
            .keys()
            .filter(|p| !self.skips(p))
            .cloned()
            .collect();
        order.sort_by_key(|p| {
            (
                self.notes
                    .get(p)
                    .and_then(|st| st.engine.next_wake(now))
                    .unwrap_or(u64::MAX),
                p.to_string(),
            )
        });
        let mut plans: Vec<(VaultPath, delu_ai::RunPlan)> = Vec::new();
        for p in order {
            let (cap, cooldown, restored) = match self.notes.get(&p) {
                Some(st) => (
                    st.engine.settings().hourly_cap as usize,
                    st.engine.settings().cooldown_ms,
                    st.restored_pending,
                ),
                None => continue,
            };
            if cap > 0 && self.library_recent(now).len() >= cap {
                continue;
            }
            if restored
                && self
                    .restored_last_start
                    .is_some_and(|t| now.saturating_sub(t) < cooldown)
            {
                continue;
            }
            let plan = self
                .notes
                .get_mut(&p)
                .and_then(|st| st.engine.tick(now, env));
            if let Some(plan) = plan {
                self.record_library_run(now, restored);
                if restored && let Some(st) = self.notes.get_mut(&p) {
                    st.restored_pending = false;
                }
                plans.push((p, plan));
            }
        }
        plans
            .into_iter()
            .map(|(p, plan)| self.prepare(ws, &p, plan))
            .collect()
    }

    /// The earliest time (ms) any open note could start an automatic run, or `None`. See
    /// [`delu_ai::ReaderEngine::next_wake`]: the host sleeps until then instead of polling.
    /// The library cap reopening and the restored-reads spacing count here too.
    pub fn next_wake(&self, now: u64) -> Option<u64> {
        let recent = self.library_run_starts(now);
        let mut best: Option<u64> = None;
        for (path, st) in &self.notes {
            if self.skips(path) {
                continue;
            }
            let Some(mut w) = st.engine.next_wake(now) else {
                continue;
            };
            let cap = st.engine.settings().hourly_cap as usize;
            if cap > 0 && recent.len() >= cap {
                let idx = recent.len() - cap;
                if let Some(t) = recent.get(idx) {
                    w = w.max(t.saturating_add(LIBRARY_HOUR_MS));
                }
            }
            if st.restored_pending
                && let Some(t) = self.restored_last_start
            {
                w = w.max(t.saturating_add(st.engine.settings().cooldown_ms));
            }
            best = Some(best.map_or(w, |b| b.min(w)));
        }
        best
    }

    /// What `path` still owes an automatic read (content hashes of its dirty
    /// blocks) and its recent run starts: the host persists both so a
    /// paragraph finished inside the gap is read after a restart, at the
    /// gap's end, together with any others waiting.
    pub fn pending_reads(&self, path: &VaultPath, now: u64) -> (Vec<u64>, Vec<u64>) {
        match self.notes.get(path) {
            Some(st) => (st.engine.pending_hashes(), st.engine.recent_run_starts(now)),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// Restores a pending read persisted by an earlier session (see
    /// [`ReaderSession::pending_reads`]): each block whose text still hashes
    /// to a persisted hash is pending and left, so it reads at the restored
    /// gap's end. Blocks whose text moved on simply do not match. The host
    /// calls this once, when the reopened session first syncs the note.
    ///
    /// # Errors
    /// As [`ReaderSession::note_changed`].
    pub fn restore_pending<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        hashes: &[u64],
        run_starts: &[u64],
        now: u64,
    ) -> Result<(), ReaderError> {
        if hashes.is_empty() && run_starts.is_empty() {
            return Ok(());
        }
        self.note_changed(ws, path, now)?;
        // The restored starts count toward the library hourly cap too.
        for t in run_starts {
            if !self.library_runs.contains(t) {
                self.library_runs.push(*t);
            }
        }
        let Some(st) = self.notes.get_mut(path) else {
            return Ok(());
        };
        st.engine.restore_run_starts(run_starts.to_vec());
        if hashes.is_empty() {
            return Ok(());
        }
        let wanted: std::collections::BTreeSet<u64> = hashes.iter().copied().collect();
        let blocks: Vec<(delu_ai::BlockId, String)> = st
            .tracker
            .ids_in_order()
            .into_iter()
            .filter_map(|id| {
                let text = st.tracker.text_of(&id)?;
                wanted
                    .contains(&delu_ai::content_hash(text))
                    .then(|| (id, text.to_owned()))
            })
            .collect();
        for (id, text) in &blocks {
            st.engine.on_block_edited(id, text, now);
            st.engine.on_cursor_left_block(id, now);
        }
        st.restored_pending = !blocks.is_empty();
        Ok(())
    }

    /// Holds restored pending blocks whose waiting conditions no longer
    /// hold (the fingerprint moved): they read again only when their text
    /// changes, exactly like an in-session provider switch.
    ///
    /// # Errors
    /// As [`ReaderSession::note_changed`].
    pub fn hold_pending_hashes<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        hashes: &[u64],
        now: u64,
    ) -> Result<(), ReaderError> {
        self.note_changed(ws, path, now)?;
        if let Some(st) = self.notes.get_mut(path) {
            st.engine.hold_hashes(hashes);
            st.restored_pending = false;
        }
        Ok(())
    }

    /// Why the gate is currently skipping blocks of `path` (for the status
    /// line: read, with nothing to ask). Empty when nothing is skipped.
    pub fn gate_skips(&self, path: &VaultPath) -> Vec<delu_ai::GateReason> {
        match self.notes.get(path) {
            Some(st) => st.engine.gate_skips().map(|(_, r)| r).collect(),
            None => Vec::new(),
        }
    }

    /// Whether any kind switch is on, from the engine settings.
    fn any_switch_on(&self, path: &VaultPath) -> bool {
        self.notes
            .get(path)
            .is_some_and(|st| !st.engine.settings().enabled_kinds.is_empty())
    }

    /// The kinds turned off with a switch, from the engine settings.
    fn disabled_kinds(&self, path: &VaultPath) -> Vec<delu_ai::Kind> {
        self.notes
            .get(path)
            .map_or_else(Vec::new, |st| st.engine.settings().disabled_kinds.clone())
    }

    /// The kinds a local run asks for: nothing when every switch is off,
    /// else the local tier minus what the person has really turned off.
    /// Only a kind with a switch can be off (`disabled_kinds` comes from
    /// the switches); the tier kinds without a switch (question, evidence
    /// gap, ambiguity) are on whenever any switch is on. Cloud runs carry
    /// them in `enabled_kinds` the same way (the settings layer adds them
    /// when any switch is on), so a cloud reply naming one is no longer
    /// dropped for its kind.
    fn local_kinds(disabled: &[delu_ai::Kind], any_switch_on: bool) -> Vec<delu_ai::Kind> {
        if !any_switch_on {
            return Vec::new();
        }
        LOCAL_TIER_KINDS
            .iter()
            .filter(|k| !disabled.contains(k))
            .copied()
            .collect()
    }

    /// The note's blocks in document order (the prompt context) and the
    /// title block's id (the first level-1 heading), if tracked.
    fn snapshot_and_title<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
    ) -> (Vec<BlockText>, Option<delu_ai::BlockId>) {
        let mut snapshot = Vec::new();
        let mut title_block: Option<delu_ai::BlockId> = None;
        if let (Some(text), Some(st)) = (ws.text(path), self.notes.get(path)) {
            for (i, b) in delu_md::parse(text).blocks().iter().enumerate() {
                if title_block.is_none()
                    && matches!(b.kind, delu_md::BlockKind::Heading { level: 1, .. })
                {
                    title_block = st.tracker.id_at(i).cloned();
                }
                if let Some(id) = st.tracker.id_at(i) {
                    let heading = matches!(b.kind, delu_md::BlockKind::Heading { .. });
                    snapshot.push(BlockText::new(id.clone(), b.text.clone()).with_heading(heading));
                }
            }
        }
        (snapshot, title_block)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one run's request, built in wire order"
    )]
    fn prepare<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        mut plan: delu_ai::RunPlan,
    ) -> PendingRun {
        // The engine was made before the note may have had an id: file the run under the
        // note's current key, which the post-processing checks against — in
        // the stored in-flight plan too, so finish-time resolution by run
        // identity sees the same key.
        plan.note_id = note_key(ws, path);
        if let Some(st) = self.notes.get_mut(path) {
            st.engine.set_in_flight_note_id(plan.note_id.clone());
        }
        let (snapshot, title_block) = self.snapshot_and_title(ws, path);
        let st = self.notes.get(path);
        // A local model never asks for contradictions (see below), so earlier passages
        // would only spend its context: none are retrieved for one. This is also the
        // first shrink a too-long local request gets (see the cap check at the build).
        let local_model = self.model.provider.is_local();
        // Passages of other notes are sent only to ground contradictions: none when the kind is
        // off or muted in this note (C09-01).
        let earlier = if !local_model
            && st.is_some_and(|st| {
                self.wants_earlier(
                    &st.engine.settings().enabled_kinds,
                    &plan.note_id,
                    plan.started_at_ms,
                )
            }) {
            self.related(ws, path, &plan.blocks)
        } else {
            Vec::new()
        };
        // The text each block had when it was last read, for the word diff of an edited block
        // is worked out per build below, so a shrunk rebuild diffs only what it reviews.
        // The gate cannot see earlier notes, so it never asks for contradictions: ask for them
        // here, whenever retrieval put an earlier block in the prompt.
        if let Some(st) = st {
            plan.request_contradiction(&st.engine.settings().enabled_kinds, !earlier.is_empty());
        }
        let task = if plan.manual {
            AiTask::CheckMe
        } else {
            AiTask::Critique
        };
        // A local model asks questions only (BRIEF §5.6 tier 1): narrow the run's kinds and
        // flag the plan, so post-processing drops anything else the reply names. Done after
        // `request_contradiction`, which could otherwise put contradiction back.
        let (model, thinking) = self.model_for(task);
        // Models rate severity differently: an automatic run keeps what its own model's cut-off allows.
        plan.min_severity_auto = self.min_severity_for(task);
        if model.provider.is_local() {
            plan.local_limit = true;
            // Tier kinds minus switched-off kinds; see `local_kinds`. The title
            // stays snapshot context, never under review (see the title test).
            plan.kinds = Self::local_kinds(&self.disabled_kinds(path), self.any_switch_on(path));
            if let Some(title) = &title_block {
                plan.blocks.retain(|b| &b.block_id != title);
            }
        }
        // A local request over the model's known context is shrunk to as many paragraphs
        // under review as fit (earlier passages are already gone for a local model), and
        // only when none fits is it not sent.
        let kinds = plan.kinds.clone();
        let max_per_block = plan.max_per_block;
        let max_per_run = plan.max_per_run;
        // A different model per tier has its own cache prefix, so the TTL follows the provider.
        let cache_ttl = if self.model.provider.capabilities().one_hour_cache {
            delu_ai::CacheTtl::OneHour
        } else {
            delu_ai::CacheTtl::FiveMinutes
        };
        let session_key = delu_ai::SessionKey::derive(&[plan.note_id.as_str()]);
        let cap = self.local_context_cap.filter(|_| model.provider.is_local());
        let earlier_blocks: Vec<delu_ai::EarlierBlock> =
            earlier.iter().map(|e| e.block.clone()).collect();
        let build = |note: &[BlockText], review: &[BlockText]| {
            let previous: Vec<BlockText> = st.map_or_else(Vec::new, |st| {
                review
                    .iter()
                    .filter_map(|b| {
                        st.engine
                            .reviewed_text(&b.block_id)
                            .map(|t| BlockText::new(b.block_id.clone(), t))
                    })
                    .collect()
            });
            build_prompt(&PromptInput {
                model: model.clone(),
                // The run's kinds go in the volatile tail, so they never change the cached prefix.
                enabled_kinds: kinds.clone(),
                language: None,
                max_per_block,
                max_per_run,
                max_tokens: output_tokens(model.provider.is_local(), cap, thinking),
                note: note.to_vec(),
                earlier: earlier_blocks.clone(),
                review: review.to_vec(),
                previous,
                cache_ttl,
                session_key: Some(session_key.clone()),
                thinking,
            })
        };
        let mut request = build(&snapshot, &plan.blocks);
        let asked: Vec<delu_ai::BlockId> = plan.blocks.iter().map(|b| b.block_id.clone()).collect();
        let Fit {
            too_long,
            unsent,
            oversize,
            reread,
        } = fit_window(
            cap,
            &snapshot,
            &mut plan.blocks,
            &mut request,
            |id| {
                st.map_or((false, 0), |st| {
                    (st.engine.is_read(id), st.engine.last_edit_ms(id))
                })
            },
            build,
        );
        // The window's share only decides what is sent: the answer then gets all the room
        // that prompt leaves, so a note that fits is never cut for the window's sake.
        if let Some(cap) = cap {
            request.max_output_tokens = Some(answer_room(cap, &request, thinking));
        }
        let part = self.settle_left_out(ws, path, &plan, &asked, &unsent, &oversize, &reread);
        // A manual Check me whose reply truncates at the tier cap retries once
        // with the cap raised toward the task ceiling (both attempts counted);
        // an automatic run never raises (Article 3 budget decision, tiers).
        if plan.manual {
            request.truncated_retry_ceiling = Some(delu_ai::CHECK_ME_TRUNCATED_CEILING);
        }
        // Empty kinds refuse before anything is sent, for cloud and local
        // alike (the engine refuses manual requests the same way; this
        // covers any plan that reached prepare by another path).
        let no_kinds = plan.kinds.is_empty();
        PendingRun {
            path: path.clone(),
            plan,
            request,
            snapshot,
            earlier,
            allowed: Vec::new(),
            too_long,
            part,
            no_kinds,
        }
    }

    /// Records what a shrunk run left out, and says how much of the note that leaves read
    /// once this run lands: of the paragraphs asked about for a manual run, of the whole
    /// note's for an automatic one.
    #[allow(
        clippy::too_many_arguments,
        reason = "the parts of one fit, read against one plan"
    )]
    fn settle_left_out<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        plan: &delu_ai::RunPlan,
        asked: &[delu_ai::BlockId],
        unsent: &[BlockText],
        oversize: &[delu_ai::BlockId],
        reread: &[delu_ai::BlockId],
    ) -> Option<PartRead> {
        if unsent.is_empty() {
            return None;
        }
        let st = self.notes.get_mut(path)?;
        // Out of the run now, not when it lands: typing in a paragraph that was never
        // sent leaves the run alone, and nothing unsent is ever marked read.
        st.engine.leave_unread(plan.run_id, unsent);
        st.engine.forget_read(reread);
        st.engine.set_aside(plan.run_id, oversize);
        let doc = delu_md::parse(ws.text(path).unwrap_or_default());
        let paragraphs: Vec<delu_ai::BlockId> = doc
            .blocks()
            .iter()
            .enumerate()
            .filter(|(_, b)| reviewable(b) && b.text.chars().any(char::is_alphanumeric))
            .filter_map(|(i, _)| st.tracker.id_at(i).cloned())
            .filter(|id| !plan.manual || asked.contains(id))
            .collect();
        let sent = |id: &delu_ai::BlockId| plan.blocks.iter().any(|b| &b.block_id == id);
        let read = paragraphs
            .iter()
            .filter(|id| sent(id) || st.engine.is_read(id))
            .count();
        let too_long = paragraphs.iter().filter(|id| oversize.contains(id)).count();
        (paragraphs.len() > 1).then_some(PartRead {
            read,
            of: paragraphs.len(),
            too_long,
        })
    }

    /// Sends a run to the model and applies the reply. Nothing else can touch the session
    /// while this waits; to keep editing during the call, use [`PendingRun::call`] and
    /// [`ReaderSession::finish`] instead.
    ///
    /// # Errors
    /// See [`ReaderSession::finish`].
    pub async fn run<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &mut Workspace<V, C, I>,
        run: PendingRun,
        now: u64,
    ) -> Result<RunOutcome, ReaderError> {
        let client = self.client();
        let result = run.call(&*client).await;
        self.finish(ws, run, result, now).await
    }

    /// Where a run's note is now. Identity first, path last: the entry
    /// still holding this run in flight (it travels with the note through
    /// a rename, followed or not), then the entry keyed by the run's note
    /// id, then the path carrying that id. The run's starting path counts
    /// only when the entry there is that note (key matches the plan) — a
    /// new note created at the freed path must never receive the card,
    /// whatever its text. `None` when the note is gone.
    fn resolve_run_path<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        run: &PendingRun,
    ) -> Option<VaultPath> {
        // Run ids are per-engine counters: two notes can have run 1 in
        // flight at once. The in-flight plan's own note id (filed at send
        // time, unchanged by a rename) tells them apart.
        let live = |st: &NoteState| -> bool {
            st.engine
                .in_flight()
                .is_some_and(|p| p.run_id == run.plan.run_id && p.note_id == run.plan.note_id)
        };
        if let Some((p, _)) = self
            .notes
            .iter()
            .find(|(_, st)| live(st))
            .filter(|(p, _)| ws.text(p).is_some())
        {
            return Some(p.clone());
        }
        let plan_id = delu_annot::NoteId::new(run.plan.note_id.as_str());
        if let Some((p, _)) = self
            .notes
            .iter()
            .find(|(_, st)| st.key.as_str() == plan_id.as_str())
            .filter(|(p, _)| ws.text(p).is_some())
        {
            return Some(p.clone());
        }
        if let Some(n) = ws.note_by_id(&plan_id).filter(|n| {
            self.notes
                .get(&n.path)
                .is_some_and(|st| st.key.as_str() == plan_id.as_str())
        }) {
            return Some(n.path.clone());
        }
        None
    }

    /// True when a local run's failure is a weak answer (broken JSON, a reply cut off at
    /// the cap) rather than a call that never landed: such a run settles as nothing new
    /// instead of failing. Network and auth failures stay failures on every provider.
    fn weak_local_rejectable(run: &PendingRun, e: &ReaderError) -> bool {
        run.request.model.provider.is_local()
            && matches!(
                e,
                ReaderError::Response(_)
                    | ReaderError::Llm(
                        delu_ai::LlmError::InvalidResponse(_) | delu_ai::LlmError::Truncated
                    )
            )
    }

    /// Applies a model reply. If a reviewed block changed since the run started, the reply is
    /// dropped and nothing is stored. Otherwise each validated annotation is anchored at its
    /// quote, stored through the workspace as an AI annotation, and returned.
    ///
    /// # Errors
    /// [`ReaderError::Llm`] if the call failed and [`ReaderError::Response`] if the reply was
    /// unreadable (the blocks stay unreviewed); [`ReaderError::Core`] if storing failed.
    #[allow(
        clippy::too_many_lines,
        reason = "one reply's whole story in wire order: validate, settle, store, frontier"
    )]
    pub async fn finish<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &mut Workspace<V, C, I>,
        mut run: PendingRun,
        result: Result<CompletionResponse, LlmError>,
        now: u64,
    ) -> Result<RunOutcome, ReaderError> {
        // The note may have been renamed while the call was out (its title
        // was typed): the run lands on the renamed note, found by its id or
        // by the in-flight run itself. Gone for good: discarded, and
        // nothing is written anywhere.
        let Some(path) = self.resolve_run_path(ws, &run) else {
            self.notes.remove(&run.path);
            return Ok(RunOutcome::Discarded);
        };
        // Edits the editor never reported still cancel the run here.
        self.sync(ws, &path, None, now)?;
        // The reply is checked against the feedback as filed under the note's current key.
        run.plan.note_id = self.sync_key(ws, &path)?;
        let run_id = run.plan.run_id;
        let local_context_cap = self.local_context_cap;
        let Some(st) = self.notes.get_mut(&path) else {
            return Ok(RunOutcome::Discarded);
        };
        if st.engine.in_flight().is_none_or(|p| p.run_id != run_id) {
            // This run's streamed cards, if any, belong to nothing now.
            if st
                .streaming
                .as_ref()
                .is_some_and(|(id, _, _)| *id == run_id)
            {
                st.streaming = None;
            }
            return Ok(RunOutcome::Discarded);
        }
        // The model that actually answered (a fallback retry names it on the reply);
        // annotations from this run are stored under it, so the card meta line shows
        // the model that ran, never the one that was refused.
        let served = result.as_ref().map_or_else(
            |_| run.request.model.model.clone(),
            |r| r.served_model(&run.request.model.model).to_owned(),
        );
        // A run prepare declined to send (over the local model's known context) settles
        // here without a call ever happening: its blocks count as read, so the same
        // note is not replanned at it until its text changes.
        if run.no_kinds {
            // Declined before sending: settle the run as failed so its
            // blocks stay pending (turning a kind back on re-reads them)
            // and no later press meets a phantom in-flight run.
            st.engine.run_failed(run_id);
            st.streaming = None;
            return Err(ReaderError::NoKinds);
        }
        if run.too_long_for_model() {
            st.engine.run_completed(run_id);
            st.streaming = None;
            return Ok(RunOutcome::TooLong);
        }
        let call_ok = result.is_ok();
        // A local server that refused the prompt as too long (its window was
        // unknown here, so prepare sent it): settle exactly like the
        // declined run above, never as a failure of the model or the note.
        if run.request.model.provider.is_local()
            && matches!(&result, Err(delu_ai::LlmError::InvalidResponse(m)) if m == delu_ai::PROMPT_TOO_LONG)
        {
            st.engine.run_completed(run_id);
            st.streaming = None;
            return Ok(RunOutcome::TooLong);
        }
        // A server that cut the prompt answered about part of the note only, so the
        // reply is not read-and-empty, whatever it says: it settles as too long for
        // the model, with the counts in the log.
        if run.request.model.provider.is_local()
            && let Ok(reply) = &result
            && prompt_was_cut(reply.usage, &run.request, local_context_cap)
        {
            st.engine.run_completed(run_id);
            st.streaming = None;
            // The server did answer: whatever stop named this model is over.
            self.clear_stops_for(&run.request.model, now);
            return Ok(RunOutcome::TooLong);
        }
        let mut validate_drops: delu_ai::DropCounts = Vec::new();
        let validated = match result.map_err(ReaderError::from).and_then(|r| {
            let (processed, counts) = delu_ai::try_process_response_counted(
                &run.plan,
                &r.text,
                &run.snapshot,
                &run.earlier_blocks(),
                &self.feedback,
                now,
            );
            validate_drops = counts;
            processed.map_err(ReaderError::from)
        }) {
            Ok(v) => {
                let before = v.len();
                let mut kept: Vec<delu_ai::ValidatedAnnotation> = Vec::new();
                for a in v {
                    if run.within_scope(&a) {
                        kept.push(a);
                    } else {
                        log::warn!(
                            "delu-drops unplaced: block_id_given={} quote_found=outside_scope quote_len={}",
                            a.block_id.as_str(),
                            a.quote.chars().count()
                        );
                    }
                }
                if kept.len() < before {
                    let extra = std::collections::BTreeMap::from([(
                        delu_ai::DropReason::OutsideScope.as_str(),
                        before - kept.len(),
                    )]);
                    validate_drops = merge_drop_counts(validate_drops, &extra);
                }
                kept
            }
            Err(e) => {
                // A local model whose answer cannot be read (broken JSON, a reply cut
                // off at the cap) is not read-and-empty: the blocks stay unchecked
                // for one automatic retry and settle only after the second
                // unreadable answer (an edit re-arms them: the key includes the
                // text hash). A manual press replans regardless. A call that never
                // produced a reply (network, auth) still fails.
                let weak_local = Self::weak_local_rejectable(&run, &e);
                if weak_local {
                    settle_weak_local(st, &run, run_id);
                    st.streaming = None;
                    return Ok(RunOutcome::NothingUsable {
                        unlocated: 0,
                        drops: validate_drops,
                    });
                }
                st.engine.run_failed(run_id);
                st.streaming = None;
                // A failure that says something about what was asked raises
                // a stop: it holds only while the same provider, model and key
                // would be used, so changing any of them ends it by itself.
                if let ReaderError::Llm(l) = &e {
                    let model = run.request.model.clone();
                    self.raise_failure_stop(l, &model, now);
                }
                return Err(e);
            }
        };
        // Every validated card unlocatable in the note: the model found
        // things but Delu cannot place any of them. That is unreadable,
        // never read-and-empty: same retry-once settle as a broken reply.
        if !validated.is_empty()
            && locate_validated(
                ws,
                Some(&st.tracker),
                &path,
                &validated,
                &run.plan.blocks.iter().map(|b| b.block_id.clone()).collect(),
            )
            .iter()
            .all(Option::is_none)
        {
            let unlocated = validated.len();
            settle_weak_local(st, &run, run_id);
            st.streaming = None;
            return Ok(RunOutcome::NothingUsable {
                unlocated,
                drops: validate_drops.clone(),
            });
        }
        let completed = st.engine.run_completed(run_id);
        run.request.model.model.clone_from(&served);
        // The frontier advances to the furthest reviewed block's end (block
        // text chars, frontmatter-independent); applied after the store.
        let frontier_to_set = completed
            .then(|| {
                run.plan
                    .blocks
                    .iter()
                    .filter_map(|blk| {
                        st.tracker
                            .index_of(&blk.block_id)
                            .map(|i| (i, blk.block_id.clone(), blk.text.chars().count()))
                    })
                    .max_by_key(|(i, _, _)| *i)
                    .map(|(_, id, n)| (id, n))
            })
            .flatten();
        // Cards already shown while the reply streamed count against the run's cap, and against
        // each paragraph's cap (C09-05).
        let (shown, per_block) = st
            .streaming
            .take()
            .filter(|(id, _, _)| *id == run_id)
            .map_or((0, BTreeMap::new()), |(_, n, b)| (n, b));
        let budget = if shown == 0 {
            usize::MAX
        } else {
            run.plan.max_per_run.saturating_sub(shown)
        };
        let outcome = self
            .store(
                ws,
                &path,
                &run,
                &validated,
                budget,
                per_block,
                validate_drops.clone(),
            )
            .await;
        if let Some(candidate) = frontier_to_set
            && let Some(st) = self.notes.get_mut(&path)
        {
            st.frontier = Some(candidate);
        }
        if call_ok {
            // The provider answered for this model and key: whatever a stop
            // said about the same pair is no longer true.
            self.clear_stops_for(&run.request.model, now);
        }
        outcome
    }

    /// Shows one card of a reply that is still arriving (see [`delu_ai::CardStream`]): `card` is the
    /// JSON of one `annotations` item. It goes through the same validation as a whole reply, so
    /// its quote is checked word for word, and the run's caps hold across cards (per run and per
    /// paragraph). A card that does not pass is dropped without a word. Nothing is completed: the
    /// run still ends in [`ReaderSession::finish`], which adds what streaming did not show.
    ///
    /// # Errors
    /// [`ReaderError::Core`] if storing failed.
    pub async fn finish_card<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &mut Workspace<V, C, I>,
        run: &PendingRun,
        card: &str,
        now: u64,
    ) -> Result<Vec<Annotation>, ReaderError> {
        let Some(path) = self.resolve_run_path(ws, run) else {
            return Ok(Vec::new());
        };
        self.sync(ws, &path, None, now)?;
        let mut plan = run.plan.clone();
        plan.note_id = self.sync_key(ws, &path)?;
        let run_id = plan.run_id;
        let Some(st) = self.notes.get(&path) else {
            return Ok(Vec::new());
        };
        if st.engine.in_flight().is_none_or(|p| p.run_id != run_id) {
            return Ok(Vec::new());
        }
        let (shown, per_block) = st
            .streaming
            .as_ref()
            .filter(|(id, _, _)| *id == run_id)
            .map_or((0, BTreeMap::new()), |(_, n, b)| (*n, b.clone()));
        if shown >= plan.max_per_run {
            return Ok(Vec::new());
        }
        let Ok(validated) = try_process_response(
            &plan,
            &delu_ai::wrap_card(card),
            &run.snapshot,
            &run.earlier_blocks(),
            &self.feedback,
            now,
        ) else {
            return Ok(Vec::new());
        };
        let validated: Vec<_> = validated
            .into_iter()
            .filter(|v| per_block.get(&v.block_id).copied().unwrap_or(0) < plan.max_per_block)
            .filter(|v| run.within_scope(v))
            .collect();
        if validated.is_empty() {
            return Ok(Vec::new());
        }
        let made = match self
            .store(ws, &path, run, &validated, 1, per_block.clone(), Vec::new())
            .await?
        {
            RunOutcome::Created { cards: v, .. } => v,
            _ => Vec::new(),
        };
        if let Some(v) = validated.first().filter(|_| !made.is_empty())
            && let Some(st) = self.notes.get_mut(&path)
        {
            // A new run of the same note never counts its cards under the last run's record.
            if st
                .streaming
                .as_ref()
                .is_some_and(|(id, _, _)| *id != run_id)
            {
                st.streaming = None;
            }
            let (_, n, blocks) = st
                .streaming
                .get_or_insert_with(|| (run_id, 0, BTreeMap::new()));
            *n += 1;
            *blocks.entry(v.block_id.clone()).or_insert(0) += 1;
        }
        Ok(made)
    }

    /// Anchors and stores validated annotations, at most `budget` of them, and never more than
    /// the run's `max_per_block` on one paragraph counting `per_block` (cards this run already
    /// showed while it streamed).
    #[allow(
        clippy::too_many_arguments,
        reason = "the store's inputs are the run's own facts; a counts struct would hide them"
    )]
    #[allow(
        clippy::too_many_lines,
        reason = "locate, dedupe, budget and write in one pass, in wire order"
    )]
    async fn store<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &mut Workspace<V, C, I>,
        path: &VaultPath,
        run: &PendingRun,
        validated: &[delu_ai::ValidatedAnnotation],
        budget: usize,
        mut per_block: BTreeMap<delu_ai::BlockId, usize>,
        drops: delu_ai::DropCounts,
    ) -> Result<RunOutcome, ReaderError> {
        let allowed: std::collections::BTreeSet<delu_ai::BlockId> =
            run.plan.blocks.iter().map(|b| b.block_id.clone()).collect();
        let located = self.locate_all(ws, path, validated, &allowed);
        // A card that landed on another checked paragraph carries that
        // paragraph's id from here on (feedback, caps, fingerprint alike).
        let validated: Vec<delu_ai::ValidatedAnnotation> = validated
            .iter()
            .zip(&located)
            .map(|(va, loc)| {
                let mut va = va.clone();
                if let Some((id, _)) = loc
                    && va.block_id != *id
                {
                    va.block_id = id.clone();
                    va.refingerprint();
                }
                va
            })
            .collect();
        let located: Vec<Option<(usize, usize)>> =
            located.into_iter().map(|l| l.map(|(_, r)| r)).collect();
        if located.iter().all(Option::is_none) {
            return Ok(RunOutcome::Empty {
                validated: validated.len(),
                unlocated: validated.len(),
                drops,
            });
        }
        // Minting the note id rewrites the frontmatter, which moves every offset: do it once,
        // then locate again.
        ws.ensure_note_id(path).await?;
        // The note has its id now: its feedback moves from the path to the id.
        self.sync_key(ws, path)?;
        let located: Vec<Option<(usize, usize)>> = self
            .locate_all(ws, path, &validated, &allowed)
            .into_iter()
            .map(|l| l.map(|(_, r)| r))
            .collect();
        let mut made: Vec<AnnotationId> = Vec::new();
        // No two notes on the same quote: a second read of the same text adds nothing.
        let mut all = ws.annotations(path).await?;
        self.retire_stale_mock(ws, path, run, &validated, &located, &mut all)
            .await?;
        let existing: Vec<String> = all
            .iter()
            .filter(|a| a.kind.is_ai())
            .map(|a| a.anchor.exact.trim().to_owned())
            .collect();
        // One note per paragraph and kind: a second read of a paragraph adds a kind it lacks,
        // never a second counterpoint beside the first (design: one note per paragraph).
        let text = ws.text(path).unwrap_or_default().to_owned();
        let blocks: Vec<std::ops::Range<usize>> = delu_md::parse(&text)
            .blocks()
            .iter()
            .map(|b| b.range.clone())
            .collect();
        let mut held: Vec<(delu_annot::Kind, usize)> = all
            .iter()
            .filter(|a| {
                a.kind.is_ai()
                    && matches!(
                        a.state,
                        State::Open | State::Uncertain | State::Accepted | State::Pinned
                    )
            })
            .filter_map(|a| Some((a.kind, block_at(&text, &blocks, a.anchor.start)?)))
            .collect();
        // With embeddings on, a note whose quote means the same as one already there (similarity
        // above 0.9) is dropped as well.
        let embedder = self.embedder.clone().filter(|e| e.available());
        let mut meanings = embedder.as_deref().map(QuoteMemory::new);
        if let Some(m) = meanings.as_mut() {
            for q in &existing {
                m.is_repeat(q);
            }
        }
        let mut quoted: std::collections::BTreeSet<String> = existing.into_iter().collect();
        let unlocated = located.iter().filter(|r| r.is_none()).count();
        let mut extra: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        let located_count = located.len();
        for (idx, (va, range)) in validated.iter().zip(located).enumerate() {
            if made.len() >= budget {
                *extra.entry("cap").or_insert(0) += located_count - idx;
                break;
            }
            let Some(range) = range else { continue };
            if per_block.get(&va.block_id).copied().unwrap_or(0) >= run.plan.max_per_block {
                *extra.entry("cap").or_insert(0) += 1;
                continue;
            }
            if !quoted.insert(va.quote.trim().to_owned()) {
                *extra.entry("duplicate").or_insert(0) += 1;
                continue;
            }
            let slot = block_at(&text, &blocks, range.0).map(|b| (to_kind(va.kind), b));
            if slot.is_some_and(|s| held.contains(&s)) {
                *extra.entry("duplicate").or_insert(0) += 1;
                continue;
            }
            if meanings.as_mut().is_some_and(|m| m.is_repeat(&va.quote)) {
                *extra.entry("duplicate").or_insert(0) += 1;
                continue;
            }
            held.extend(slot);
            *per_block.entry(va.block_id.clone()).or_insert(0) += 1;
            let new = to_new_annotation(va, &run.request.model, range);
            let id = ws.add_annotation(path, new).await?;
            self.meta.insert(
                id.clone(),
                AnnotationMeta {
                    kind: va.kind,
                    fingerprint: va.fingerprint.clone(),
                    run_id: run.plan.run_id,
                },
            );
            made.push(id);
        }
        // Read back from the log, so the caller gets exactly what was stored.
        let stored = ws.annotations(path).await?;
        let created: Vec<Annotation> = made
            .iter()
            .filter_map(|id| stored.iter().find(|a| &a.id == id).cloned())
            .collect();
        let drops = merge_drop_counts(drops, &extra);
        if created.is_empty() {
            return Ok(RunOutcome::Empty {
                validated: validated.len(),
                unlocated,
                drops,
            });
        }
        Ok(RunOutcome::Created {
            cards: created,
            drops,
        })
    }

    /// The mock's own stale notes go first: one made by an earlier version of the mock, still open and
    /// untouched, whose quote is not what the mock says about that paragraph now. Without this the stale
    /// note would hold its paragraph's place for good. Only the mock's open notes: never a note of yours,
    /// a reply, or one you answered; a real model's notes are not replaced.
    async fn retire_stale_mock<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &mut Workspace<V, C, I>,
        path: &VaultPath,
        run: &PendingRun,
        validated: &[delu_ai::ValidatedAnnotation],
        located: &[Option<(usize, usize)>],
        all: &mut Vec<Annotation>,
    ) -> Result<(), ReaderError> {
        if run.request.model.model != "mock" {
            return Ok(());
        }
        let text = ws.text(path).unwrap_or_default().to_owned();
        let blocks: Vec<std::ops::Range<usize>> = delu_md::parse(&text)
            .blocks()
            .iter()
            .map(|b| b.range.clone())
            .collect();
        let fresh: Vec<(delu_annot::Kind, usize, String)> = validated
            .iter()
            .zip(located)
            .filter_map(|(va, r)| {
                let b = block_at(&text, &blocks, r.as_ref()?.0)?;
                Some((to_kind(va.kind), b, va.quote.trim().to_owned()))
            })
            .collect();
        let mut stale = Vec::new();
        for a in all.iter() {
            let mock = matches!(&a.author, Author::Ai { model } if model.ends_with("/mock"));
            let own_run = self
                .meta
                .get(&a.id)
                .is_some_and(|m| m.run_id == run.plan.run_id);
            if !mock || own_run || a.state != State::Open {
                continue;
            }
            let Some(b) = block_at(&text, &blocks, a.anchor.start) else {
                continue;
            };
            let exact = a.anchor.exact.trim();
            if fresh
                .iter()
                .any(|(k, fb, q)| *k == a.kind && *fb == b && q != exact)
            {
                stale.push(a.id.clone());
            }
        }
        for id in &stale {
            ws.delete_annotation(path, id).await?;
            self.meta.remove(id);
        }
        all.retain(|a| !stale.contains(&a.id));
        Ok(())
    }

    /// Char ranges of each annotation's quote in the whole note (see `locate_validated`).
    /// The named paragraph is tried first; failing that, the whole note: a
    /// unique match anywhere lands the card (the text may have moved, or the
    /// model's paragraph may not be the quote's), an ambiguous one drops.
    fn locate_all<V: Vault, C: Clock, I: IdGen>(
        &self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        validated: &[delu_ai::ValidatedAnnotation],
        allowed: &std::collections::BTreeSet<delu_ai::BlockId>,
    ) -> Vec<Option<(delu_ai::BlockId, (usize, usize))>> {
        let tracker = self.notes.get(path).map(|st| &st.tracker);
        locate_validated(ws, tracker, path, validated, allowed)
    }

    /// Finds an AI annotation of the note and the key its feedback is filed under.
    async fn find_ai<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
    ) -> Result<(Annotation, Kind, String, NoteId), ReaderError> {
        let found = ws
            .annotations(path)
            .await?
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| ReaderError::NoSuchAnnotation(id.to_string()))?;
        let kind = from_kind(found.kind)
            .filter(|_| matches!(found.author, Author::Ai { .. }))
            .ok_or_else(|| ReaderError::NotAiAnnotation(id.to_string()))?;
        let fingerprint = self.meta.get(id).map_or_else(
            // Made in an earlier session: the model-side fingerprint is gone, so use a local
            // one. It still counts toward "fewer like this" and mutes.
            || format!("{kind}|{}", found.anchor.exact.trim().to_lowercase()),
            |m| m.fingerprint.clone(),
        );
        let kind = self.meta.get(id).map_or(kind, |m| m.kind);
        self.open_note(ws, path)?;
        let key = self.sync_key(ws, path)?;
        Ok((found, kind, fingerprint, key))
    }

    async fn act<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        state: State,
        action: FeedbackAction,
        now: u64,
    ) -> Result<(), ReaderError> {
        let (_, kind, fp, key) = self.find_ai(ws, path, id).await?;
        ws.set_state(path, id, state).await?;
        self.feedback.record(&key, kind, &fp, action, now);
        Ok(())
    }

    /// "Fair point": marks the annotation accepted and records it.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`], [`ReaderError::NotAiAnnotation`] or a workspace error.
    pub async fn accept<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        now: u64,
    ) -> Result<(), ReaderError> {
        self.act(ws, path, id, State::Accepted, FeedbackAction::Accept, now)
            .await
    }

    /// Dismisses the annotation and records it. The same note never comes back unless its
    /// text changed; the third dismissal in a row mutes the kind in this note for 7 days.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`], [`ReaderError::NotAiAnnotation`] or a workspace error.
    pub async fn dismiss<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        now: u64,
    ) -> Result<(), ReaderError> {
        self.act(ws, path, id, State::Dismissed, FeedbackAction::Dismiss, now)
            .await
    }

    /// Pins the annotation (kept across runs and in focus mode) and records it.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`], [`ReaderError::NotAiAnnotation`] or a workspace error.
    pub async fn pin<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        now: u64,
    ) -> Result<(), ReaderError> {
        self.act(ws, path, id, State::Pinned, FeedbackAction::Pin, now)
            .await
    }

    /// Unpins the annotation: the card's pin is a toggle, so a second press takes the pin off
    /// and the note is visible and unresolved again (QA 55). No feedback: an unpin teaches the
    /// model nothing.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`], [`ReaderError::NotAiAnnotation`] or a workspace error.
    pub async fn unpin<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
    ) -> Result<(), ReaderError> {
        let _ = self.find_ai(ws, path, id).await?;
        ws.set_state(path, id, State::Open).await?;
        Ok(())
    }

    /// "Keep here": the author confirms a doubtful anchor ("not sure where", BRIEF §4.3)
    /// sits in the right place. The anchor is rebuilt on the current text with a fresh
    /// block hash and the note opens again, persisted as a re-anchor
    /// (`Reanchored` + `StateChanged`), never as a bare state flip.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`] or a workspace error.
    pub async fn keep_here<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
    ) -> Result<(), ReaderError> {
        let ann = ws
            .annotations(path)
            .await?
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| ReaderError::NoSuchAnnotation(id.to_string()))?;
        ws.reattach_annotation(path, id, ann.anchor.start, ann.anchor.end)
            .await?;
        Ok(())
    }

    /// "Argue back": stores the author's reply on the annotation, records it, and asks the
    /// model for one short answer. The answer is read as JSON `{"reply": ...}` (or plain
    /// text); an empty answer or one that offers wording is replaced by a fixed neutral line.
    /// A failed model call keeps the author's reply and is reported in the outcome.
    ///
    /// # Errors
    /// [`ReaderError::NoSuchAnnotation`], [`ReaderError::NotAiAnnotation`] or a workspace error.
    pub async fn reply<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        body: &str,
        now: u64,
    ) -> Result<ReplyOutcome, ReaderError> {
        let pending = self.start_reply(ws, path, id, body, now).await?;
        let result = pending.call(&*self.client()).await;
        Self::finish_reply(ws, pending, result).await
    }

    /// The first half of [`ReaderSession::reply`]: stores the author's reply, records it, and
    /// builds the request. A real model answers over the network, so the host sends the request
    /// itself ([`PendingReply::call`], off the UI thread) and then calls
    /// [`ReaderSession::finish_reply`].
    ///
    /// # Errors
    /// As [`ReaderSession::reply`].
    pub async fn start_reply<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        path: &VaultPath,
        id: &AnnotationId,
        body: &str,
        now: u64,
    ) -> Result<PendingReply, ReaderError> {
        if let Some(refused) = self.gone_refusal(AiTask::ArgueBack, now) {
            return Err(refused);
        }
        let (found, kind, fp, key) = self.find_ai(ws, path, id).await?;
        let user_reply = ws.reply(path, id, Author::User, body).await?;
        self.feedback
            .record(&key, kind, &fp, FeedbackAction::Reply, now);
        let (model, thinking) = self.model_for(AiTask::ArgueBack);
        let mut request =
            build_reply_request(&model, kind.as_str(), &found.title, &found.body, body);
        request.thinking = thinking;
        request.max_output_tokens = request
            .max_output_tokens
            .map(|n| n + delu_ai::thinking_headroom(thinking));
        request.truncated_retry_ceiling = Some(delu_ai::ARGUE_BACK_TRUNCATED_CEILING);
        // Providers that route by session (OpenCode Go) refuse a request without a key.
        request.session_key = Some(delu_ai::SessionKey::derive(&[path.as_str(), "reply"]));
        Ok(PendingReply {
            path: path.clone(),
            note: ws.note(path).and_then(|n| n.id.clone()),
            id: id.clone(),
            user_reply,
            request,
        })
    }

    /// The second half of [`ReaderSession::reply`]: stores the model's answer (or reports the
    /// failure; the author's reply stays either way).
    ///
    /// # Errors
    /// A workspace error while storing the answer.
    pub async fn finish_reply<V: Vault, C: Clock, I: IdGen>(
        ws: &Workspace<V, C, I>,
        pending: PendingReply,
        result: Result<CompletionResponse, LlmError>,
    ) -> Result<ReplyOutcome, ReaderError> {
        let PendingReply {
            path,
            note,
            id,
            user_reply,
            request,
        } = pending;
        // The note's name may have changed while the model answered (a title typed
        // in the editor renames its file): the id is the note's, the path follows it.
        let path = note
            .and_then(|id| {
                ws.notes()
                    .find(|n| n.id.as_ref() == Some(&id))
                    .map(|n| n.path.clone())
            })
            .unwrap_or(path);
        match result {
            Ok(r) => {
                // A local model's thinking is never the answer (nor a comment).
                let text = if request.model.provider.is_local() {
                    accept_reply(&delu_ai::strip_reply_thinking(&r.text))
                } else {
                    accept_reply(&r.text)
                };
                // A fallback answer is labelled with the model that actually answered.
                let mut served_ref = request.model.clone();
                served_ref.model = r.served_model(&request.model.model).to_owned();
                let author = Author::Ai {
                    model: served_ref.to_string(),
                };
                let ai_reply = ws.reply(&path, &id, author, &text).await?;
                Ok(ReplyOutcome {
                    user_reply,
                    ai_reply: Some(ai_reply),
                    ai_error: None,
                    call: Some((served_ref.model, r.usage)),
                })
            }
            Err(e) => Ok(ReplyOutcome {
                user_reply,
                ai_reply: None,
                ai_error: Some(e),
                call: None,
            }),
        }
    }
}

/// One block of a scoped check, and the part of it the check is for: `inside` is the
/// selected text (or the text from the caret on), `None` for the whole block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeWindow {
    /// The block to review.
    pub block: BlockRef,
    /// Only quotes overlapping this text are kept; `None` keeps the whole block.
    pub inside: Option<String>,
}

/// The byte range `inside` occupies in `text` (found the way quotes are found), if it is
/// still there.
fn byte_range_of(text: &str, inside: &str) -> Option<std::ops::Range<usize>> {
    let (s, e) = delu_annot::quote_in_text(text, inside)?;
    let start = text.char_indices().nth(s).map_or(text.len(), |(b, _)| b);
    let end = text.char_indices().nth(e).map_or(text.len(), |(b, _)| b);
    Some(start..end)
}

/// An "Argue back" whose author's reply is stored and whose model call is still to be made.
#[derive(Debug, Clone)]
pub struct PendingReply {
    path: VaultPath,
    /// The note's id when the reply started: what finds it again if its file is
    /// renamed while the answer is out.
    note: Option<delu_annot::NoteId>,
    id: AnnotationId,
    user_reply: ReplyId,
    request: delu_ai::CompletionRequest,
}

impl PendingReply {
    /// The annotation being answered.
    pub fn annotation_id(&self) -> &AnnotationId {
        &self.id
    }

    /// The request, ready to send.
    pub fn request(&self) -> &delu_ai::CompletionRequest {
        &self.request
    }

    /// Sends the request to `llm`.
    pub fn call<'a, L: LlmClient + ?Sized>(
        &self,
        llm: &'a L,
    ) -> delu_ai::LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        llm.complete(self.request.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ai::{EnvState, MockLlm, ModelRef, ProviderKind};
    use delu_ports::{FixedClock, MemoryVault, SeqIdGen, SeqUlidGen};

    type Ws = Workspace<MemoryVault, FixedClock, SeqUlidGen>;
    type Session = ReaderSession<MockLlm>;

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

    fn setup(text: &str) -> (Ws, Session, VaultPath, Arc<MockLlm>) {
        let vault = MemoryVault::new();
        vault.put("n.md", text).unwrap();
        let ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqUlidGen::new(),
        ))
        .unwrap();
        let llm = Arc::new(MockLlm::new());
        let model = ModelRef {
            provider: ProviderKind::Ollama,
            model: "mock".into(),
        };
        let mut session =
            ReaderSession::new(Arc::clone(&llm), model, delu_ai::ReaderSettings::default());
        let path = VaultPath::new("n.md").unwrap();
        session.open_note(&ws, &path).unwrap();
        (ws, session, path, llm)
    }

    #[test]
    fn split_of_an_unread_paragraph_schedules_no_wake() {
        // QA D/E at the session layer: a never-read paragraph (no engine
        // state), Enter-split, then idle past the settle: no wake, no tick.
        let first = words(30, "w");
        let second = words(30, "v");
        let para = format!("{first} {second}");
        let text = format!("# T\n\n{para}\n\n{}\n", words(28, "x"));
        let (mut ws, mut session, path, llm) = setup(&text);
        futures::executor::block_on(async {
            ws.apply_block_edit(&path, 1, &format!("{first}\n\n{second}"))
                .await
                .unwrap();
        });
        session.note_changed(&ws, &path, 1_000).unwrap();
        session
            .cursor_left_block(&path, &BlockRef::Index(1), 1_000)
            .unwrap();
        assert_eq!(session.next_wake(36_000), None, "no wake after a split");
        assert!(
            session.tick(&ws, 36_000, ENV).is_empty(),
            "no run after the settle too"
        );
        assert_eq!(llm.calls(), 0);
    }

    #[test]
    fn frontier_advances_on_completion_and_follows_a_split() {
        let p1 = "Everyone always agrees that minimum parking mandates are essential for \
                  every growing city, and nobody has ever shown that they cause any harm \
                  to housing supply, so the debate is settled.";
        let p2 = "Nobody ever rides the bus by choice, and transit agencies always waste \
                  money on routes that empty buses drive around all day long without any \
                  passengers on board in any city at all.";
        let text = format!("# T\n\n{p1}\n\n{p2}\n");
        let (mut ws, mut session, path, _llm) = setup(&text);
        assert_eq!(
            session.read_frontier(&path),
            None,
            "a fresh engine has no frontier (cards are not read state)"
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
                .unwrap();
            session.run(&mut ws, run, 1_000).await.unwrap();
        });
        let frontier = session.read_frontier(&path).expect("a run completed");
        assert_eq!(frontier.block_text, p2);
        assert_eq!(frontier.offset, p2.chars().count());
        // Split the frontier paragraph: the frontier follows its text to the
        // end of the second half, with no paragraph count involved.
        let (h1, h2) = p2.split_at(p2.find("without").unwrap());
        let h2 = h2.trim_start();
        futures::executor::block_on(async {
            ws.apply_block_edit(&path, 2, &format!("{h1}\n\n{h2}"))
                .await
                .unwrap();
        });
        session.note_changed(&ws, &path, 2_000).unwrap();
        let frontier = session.read_frontier(&path).expect("the frontier mapped");
        assert_eq!(frontier.block_text, h2);
        assert_eq!(frontier.offset, h2.chars().count());
        assert_eq!(
            session.next_wake(40_000),
            None,
            "the split itself scheduled nothing"
        );
    }

    #[test]
    fn frontier_mapping_insert_delete_and_merge() {
        let a = "Alpha paragraph with several ordinary words in it for the test.";
        let btext = "Bravo paragraph follows after the alpha one with more words here.";
        let doc = |src: &str| delu_md::parse(src).blocks().to_vec();
        // Insert before the frontier block: its id and offset stand.
        let mut t = BlockTracker::default();
        t.sync(&doc(&format!("{a}\n\n{btext}\n")), None);
        let bid = t.id_at(1).cloned().unwrap();
        let before = (bid.clone(), 10);
        let old_order = t.ids_in_order();
        let r = t.sync(
            &doc(&format!("Inserted opening words here.\n\n{a}\n\n{btext}\n")),
            None,
        );
        assert_eq!(
            map_frontier(Some(before), &r.updates, &r.removed, &old_order, &t),
            Some((bid.clone(), 10))
        );
        // Delete the frontier block: clamp to the end of the preceding block.
        let mut t = BlockTracker::default();
        t.sync(&doc(&format!("{a}\n\n{btext}\n")), None);
        let bid = t.id_at(1).cloned().unwrap();
        let aid = t.id_at(0).cloned().unwrap();
        let old_order = t.ids_in_order();
        let r = t.sync(&doc(&format!("{a}\n")), None);
        assert_eq!(
            map_frontier(
                Some((bid, btext.chars().count())),
                &r.updates,
                &r.removed,
                &old_order,
                &t
            ),
            Some((aid, a.chars().count()))
        );
        // Merge into the frontier block: the offset shifts by the joined text.
        let mut t = BlockTracker::default();
        t.sync(&doc(&format!("{a}\n\n{btext}\n")), None);
        let bid = t.id_at(1).cloned().unwrap();
        let old_order = t.ids_in_order();
        let merged = format!("{a}{btext}");
        let r = t.sync(&doc(&format!("{merged}\n")), None);
        let (mid, moff) = map_frontier(Some((bid, 5)), &r.updates, &r.removed, &old_order, &t)
            .expect("the frontier maps into the merge");
        assert_eq!(t.text_of(&mid), Some(merged.as_str()));
        assert_eq!(moff, a.chars().count() + 5);
    }

    fn setup_two(
        settings: delu_ai::ReaderSettings,
    ) -> (Ws, Session, VaultPath, VaultPath, String, String) {
        let vault = MemoryVault::new();
        let pa = "Everyone always agrees that parking minimums help every single street in town.";
        let pb = "Nobody ever rides the bus by choice and transit agencies waste money always.";
        vault.put("a.md", &format!("# A\n\n{pa}\n")).unwrap();
        vault.put("b.md", &format!("# B\n\n{pb}\n")).unwrap();
        let ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqUlidGen::new(),
        ))
        .unwrap();
        let llm = Arc::new(MockLlm::new());
        let model = ModelRef {
            provider: ProviderKind::Ollama,
            model: "mock".into(),
        };
        let mut session = ReaderSession::new(Arc::clone(&llm), model, settings);
        let path_a = VaultPath::new("a.md").unwrap();
        let path_b = VaultPath::new("b.md").unwrap();
        session.open_note(&ws, &path_a).unwrap();
        session.open_note(&ws, &path_b).unwrap();
        (ws, session, path_a, path_b, pa.to_owned(), pb.to_owned())
    }

    #[test]
    fn restored_reads_start_one_at_a_time_90s_apart_across_notes() {
        let (ws, mut session, path_a, path_b, pa, pb) =
            setup_two(delu_ai::ReaderSettings::default());
        for (path, text) in [(&path_a, &pa), (&path_b, &pb)] {
            session
                .restore_pending(&ws, path, &[delu_ai::content_hash(text)], &[], 0)
                .unwrap();
        }
        assert_eq!(
            session.tick(&ws, 0, ENV).len(),
            1,
            "one restored read first"
        );
        assert!(
            session.tick(&ws, 89_000, ENV).is_empty(),
            "the next waits the gap"
        );
        assert_eq!(session.tick(&ws, 90_000, ENV).len(), 1, "then the second");
    }

    #[test]
    fn the_hourly_cap_counts_the_whole_library() {
        let settings = delu_ai::ReaderSettings {
            hourly_cap: 1,
            cooldown_ms: 0,
            ..delu_ai::ReaderSettings::default()
        };
        let (ws, mut session, path_a, path_b, pa, pb) = setup_two(settings);
        for (path, text) in [(&path_a, &pa), (&path_b, &pb)] {
            session
                .restore_pending(&ws, path, &[delu_ai::content_hash(text)], &[], 0)
                .unwrap();
        }
        assert_eq!(
            session.tick(&ws, 0, ENV).len(),
            1,
            "cap 1 across the library"
        );
        assert!(
            session.tick(&ws, 1_000, ENV).is_empty(),
            "the cap holds note two"
        );
        assert_eq!(
            session.tick(&ws, 3_600_000, ENV).len(),
            1,
            "an hour later the cap reopens"
        );
    }

    fn setup_with(
        llm: MockLlm,
        provider: ProviderKind,
        text: &str,
    ) -> (Ws, Session, VaultPath, Arc<MockLlm>) {
        let vault = MemoryVault::new();
        vault.put("n.md", text).unwrap();
        let ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqUlidGen::new(),
        ))
        .unwrap();
        let llm = Arc::new(llm);
        let model = ModelRef {
            provider,
            model: "mock".into(),
        };
        let mut session =
            ReaderSession::new(Arc::clone(&llm), model, delu_ai::ReaderSettings::default());
        let path = VaultPath::new("n.md").unwrap();
        session.open_note(&ws, &path).unwrap();
        (ws, session, path, llm)
    }

    /// A card naming the wrong paragraph (or an id spelling the plan never
    /// issued) still lands on the paragraph its quote is in, when unique.
    #[test]
    fn a_card_naming_the_wrong_paragraph_still_lands() {
        // Block ids are assigned deterministically from the note text, so a
        // first setup reads them and a second replays against them.
        let probe = setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        let ids: Vec<String> = probe
            .1
            .notes
            .get(&probe.2)
            .unwrap()
            .tracker
            .ids_in_order()
            .iter()
            .map(|i| i.as_str().to_owned())
            .collect();
        assert!(ids.len() >= 3, "title plus two paragraphs: {ids:?}");
        let wrong = &ids[1];
        let reply = format!(
            r#"{{"nothing_to_flag":false,"annotations":[{{"block_id":"{wrong}","quote":"Nobody ever rides the bus by choice","kind":"assumption","severity":"minor","confidence":"high","title":"A title","body":"A body.","question_for_author":"Who rides, then?","sources":[]}}]}}"#
        );
        let (mut ws, mut session, path, _llm) = setup_with(
            MockLlm::with_responses([reply.as_str()]),
            ProviderKind::Ollama,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(2)], 0)
                .unwrap();
            match session.run(&mut ws, run, 1_000).await.unwrap() {
                RunOutcome::Created { cards, .. } => assert_eq!(cards.len(), 1),
                other => panic!("the card must land: {other:?}"),
            }
        });
    }

    /// A reply whose only card quotes text that is nowhere in the note:
    /// validated drops it, the outcome says so in counts (never a silent
    /// read-and-empty at the session level either).
    #[test]
    fn a_card_quoting_absent_text_counts_as_dropped() {
        let probe = setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        let ids: Vec<String> = probe
            .1
            .notes
            .get(&probe.2)
            .unwrap()
            .tracker
            .ids_in_order()
            .iter()
            .map(|i| i.as_str().to_owned())
            .collect();
        let reply = format!(
            r#"{{"nothing_to_flag":false,"annotations":[{{"block_id":"{}","quote":"a sentence that is nowhere in this note at all","kind":"assumption","severity":"minor","confidence":"high","title":"A title","body":"A body.","question_for_author":"Where?","sources":[]}}]}}"#,
            ids[1]
        );
        let (mut ws, mut session, path, _llm) = setup_with(
            MockLlm::with_responses([reply.as_str()]),
            ProviderKind::Ollama,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 0)
                .unwrap();
            match session.run(&mut ws, run, 1_000).await.unwrap() {
                RunOutcome::Empty {
                    validated,
                    unlocated,
                    drops,
                } => {
                    assert_eq!(validated, 0);
                    assert_eq!(unlocated, 0);
                    assert_eq!(
                        drops,
                        vec![("quote_not_found", 1)],
                        "the dropped card is counted by reason"
                    );
                }
                other => panic!("expected counted Empty: {other:?}"),
            }
        });
    }

    /// The real phi3 reply on the real copied-in note: the app ids differ
    /// from the probe's, the heading card drops by design (headings are not
    /// reviewable), and the other three land on their paragraphs.
    #[test]
    fn phi3_copied_in_note_three_cards_land() {
        let note = include_str!("../tests/fixtures/phi3-note.md");
        let reply = include_str!("../tests/fixtures/phi3-reply.json");
        let (mut ws, mut session, path, _llm) =
            setup_with(MockLlm::with_responses([reply]), ProviderKind::Ollama, note);
        futures::executor::block_on(async {
            let run = session
                .check_me(
                    &ws,
                    &path,
                    &[BlockRef::Index(1), BlockRef::Index(2), BlockRef::Index(3)],
                    0,
                )
                .unwrap();
            match session.run(&mut ws, run, 1_000).await.unwrap() {
                RunOutcome::Created { cards, .. } => {
                    assert_eq!(cards.len(), 3, "three cards land: {cards:?}");
                    let text = ws.text(&path).unwrap();
                    for card in &cards {
                        assert!(
                            text.contains(card.anchor.exact.as_str()),
                            "quote landed in the note: {}",
                            card.anchor.exact
                        );
                    }
                }
                other => panic!("expected 3 created cards: {other:?}"),
            }
        });
    }

    /// The whole-note fallback only places a card in paragraphs this check
    /// was asked about: a unique quote in an unreviewed paragraph or in the
    /// heading does not land.
    #[test]
    fn locate_fallback_stays_inside_the_checked_paragraphs() {
        let (ws, session, path, _llm) = setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        let ids: Vec<delu_ai::BlockId> = session
            .notes
            .get(&path)
            .unwrap()
            .tracker
            .ids_in_order()
            .clone();
        let va = |block_id: delu_ai::BlockId, quote: &str| delu_ai::ValidatedAnnotation {
            run_id: 1,
            block_id,
            quote: quote.into(),
            range: delu_ai::ByteRange::new(0, quote.len()).unwrap(),
            kind: delu_ai::Kind::Question,
            fallacy_name: None,
            severity: delu_ai::Severity::Minor,
            confidence: delu_ai::Confidence::High,
            title: "t".into(),
            body: "b".into(),
            question_for_author: String::new(),
            sources: Vec::new(),
            fingerprint: String::new(),
            created_at_ms: 0,
        };
        let tracker = &session.notes.get(&path).unwrap().tracker;
        // Allowed set: only the first paragraph (ids[1] after the title ids[0]).
        let allowed: std::collections::BTreeSet<delu_ai::BlockId> =
            [ids[1].clone()].into_iter().collect();
        let para2_quote = "Nobody ever rides the bus by choice";
        let got = locate_validated(
            &ws,
            Some(tracker),
            &path,
            &[va(ids[1].clone(), para2_quote)],
            &allowed,
        );
        assert_eq!(got, vec![None], "unreviewed paragraph never receives it");
        let heading = locate_validated(
            &ws,
            Some(tracker),
            &path,
            &[va(ids[1].clone(), "T")],
            &allowed,
        );
        assert_eq!(heading, vec![None], "the heading never receives it");
        let own = locate_validated(
            &ws,
            Some(tracker),
            &path,
            &[va(ids[1].clone(), "Everyone always agrees")],
            &allowed,
        );
        assert!(own[0].is_some(), "the checked paragraph itself lands");
    }

    const TWO_PARAS: &str = "# T\n\nEveryone always agrees that minimum parking mandates are \
        essential for every growing city, and nobody has ever shown that they cause any harm \
        to housing supply, so the debate is settled.\n\nNobody ever rides the bus by choice, \
        and transit agencies always waste money on routes that empty buses drive around all \
        day long without any passengers on board in any city at all.\n";

    /// Over the local model's known context, a run shrinks (one paragraph) and then is
    /// not sent at all: no call, a `TooLong` outcome, and the blocks settled.
    #[test]
    fn a_local_run_over_the_known_context_is_never_sent() {
        let (mut ws, mut session, path, llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        session.set_local_context_cap(Some(10));
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
                .unwrap();
            assert!(run.too_long_for_model(), "planned but declined to send");
            assert!(
                run.plan().blocks.is_empty(),
                "no paragraph fits, so none goes"
            );
            let outcome = session.run(&mut ws, run, 1_000).await.unwrap();
            assert_eq!(outcome, RunOutcome::TooLong);
        });
        assert_eq!(llm.calls(), 0, "the client was never called");
        assert!(
            session.tick(&ws, 200_000, ENV).is_empty(),
            "the run settled its blocks instead of replanning them"
        );
        assert!(!read(&session, &path, 2), "never judged, so never read");
    }

    /// Whether block `index` of the note counts as read.
    fn read(session: &Session, path: &VaultPath, index: usize) -> bool {
        let id = session.block_id(path, index).unwrap();
        session.notes[path].engine.reviewed_text(id).is_some()
    }

    /// Shrinking to fit the known window records how many blocks were
    /// planned, so the host can say the read covered the first paragraph
    /// only instead of looking whole.
    #[test]
    fn a_run_shrunk_to_the_window_records_what_it_covered() {
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        let whole = session
            .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
            .unwrap();
        assert_eq!(whole.part(), None);
        let two = window_taking(whole.request());
        // A fresh session: the first prepare left a run in flight.
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        session.set_local_context_cap(Some(two - 1));
        let shrunk = session
            .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
            .unwrap();
        assert_eq!(
            shrunk.part(),
            Some(PartRead {
                read: 1,
                of: 2,
                too_long: 0
            })
        );
        assert_eq!(shrunk.plan().blocks.len(), 1);
        let sent: String = shrunk
            .request()
            .messages
            .iter()
            .flat_map(|m| m.content.iter().map(|p| p.text.as_str()))
            .collect();
        assert!(sent.contains("minimum parking"), "the first paragraph goes");
        assert!(
            !sent.contains("rides the bus"),
            "the second one does not: {sent}"
        );
        assert!(
            !shrunk.too_long_for_model(),
            "the shrunk run fits: it is sent"
        );
    }

    /// A local server's too-long refusal (unknown window, sent anyway)
    /// settles as `TooLong` with its plain line, never as a failed run.
    #[test]
    fn a_local_too_long_refusal_settles_as_too_long() {
        let (mut ws, mut session, path, _llm) = setup_with(
            MockLlm::with_results([Err(delu_ai::LlmError::InvalidResponse(
                delu_ai::PROMPT_TOO_LONG.into(),
            ))]),
            ProviderKind::Ollama,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            let outcome = session.run(&mut ws, run, 2_000).await.unwrap();
            assert_eq!(outcome, RunOutcome::TooLong);
        });
    }

    /// A reply whose reported prompt tokens are far below what was sent
    /// means the server cut the prompt: the answer is not read-and-empty.
    #[test]
    fn a_server_that_counted_half_the_prompt_did_not_read_it() {
        let (mut ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            let reply = delu_ai::CompletionResponse {
                text: "{\"nothing_to_flag\":true,\"annotations\":[]}".into(),
                usage: delu_ai::Usage {
                    input: 1,
                    ..delu_ai::Usage::default()
                },
                model: "m".into(),
            };
            let outcome = session
                .finish(&mut ws, run, Ok(reply), 2_000)
                .await
                .unwrap();
            assert_eq!(outcome, RunOutcome::TooLong, "a cut prompt");
        });
    }

    /// A cut prompt is still an answer from the server, so a stop raised earlier for the
    /// same model ends with it.
    #[test]
    fn a_cut_reply_still_ends_the_stop_for_its_model() {
        let (mut ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        futures::executor::block_on(async {
            let check = [BlockRef::Index(1)];
            let run = session.check_me(&ws, &path, &check, 1_000).unwrap();
            let slow = delu_ai::LlmError::RateLimited {
                retry_after_ms: None,
            };
            assert!(
                session
                    .finish(&mut ws, run, Err(slow), 2_000)
                    .await
                    .is_err()
            );
            assert_eq!(session.settings().stops.len(), 1, "stopped");
            let run = session.check_me(&ws, &path, &check, 3_000).unwrap();
            let reply = delu_ai::CompletionResponse {
                text: "{\"nothing_to_flag\":true,\"annotations\":[]}".into(),
                usage: counted(1, 0),
                model: "m".into(),
            };
            let outcome = session.finish(&mut ws, run, Ok(reply), 4_000).await;
            assert_eq!(outcome.unwrap(), RunOutcome::TooLong);
            assert!(session.settings().stops.is_empty(), "the server answered");
        });
    }

    /// What a run over one note settles as when the server's reply says it counted
    /// `usage` prompt tokens.
    fn outcome_counting(
        provider: ProviderKind,
        cap: Option<u32>,
        text: &str,
        usage: delu_ai::Usage,
    ) -> RunOutcome {
        let (mut ws, mut session, path, _llm) = setup_with(MockLlm::new(), provider, text);
        session.set_local_context_cap(cap);
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            assert!(!run.too_long_for_model(), "it is sent");
            let reply = delu_ai::CompletionResponse {
                text: "{\"nothing_to_flag\":true,\"annotations\":[]}".into(),
                usage,
                model: "m".into(),
            };
            session
                .finish(&mut ws, run, Ok(reply), 2_000)
                .await
                .unwrap()
        })
    }

    fn counted(input: u32, cache_read: u32) -> delu_ai::Usage {
        delu_ai::Usage {
            input,
            cache_read,
            ..delu_ai::Usage::default()
        }
    }

    /// H6: a count at the window is a cut prompt, even when it is far more than half
    /// of what was sent. Well under the window, the reply is a full answer.
    #[test]
    fn a_count_at_the_window_is_never_a_full_answer() {
        let lm = |input| {
            outcome_counting(
                ProviderKind::LmStudio,
                Some(4096),
                TWO_PARAS,
                counted(input, 0),
            )
        };
        assert_eq!(lm(4_000), RunOutcome::TooLong);
        assert!(matches!(lm(900), RunOutcome::Empty { .. }), "{:?}", lm(900));
        // Ollama's window is the 8,192 asked for, not the 16,384 ceiling.
        let ollama = |input| {
            outcome_counting(
                ProviderKind::Ollama,
                Some(delu_ai::OLLAMA_MAX_NUM_CTX),
                TWO_PARAS,
                counted(input, 0),
            )
        };
        assert_eq!(ollama(8_000), RunOutcome::TooLong);
        assert!(matches!(ollama(900), RunOutcome::Empty { .. }));
    }

    /// Tokens a server took from its cache were still read: they count.
    #[test]
    fn a_cached_prompt_is_not_a_cut_one() {
        let outcome = outcome_counting(ProviderKind::LmStudio, None, TWO_PARAS, counted(3, 900));
        assert!(matches!(outcome, RunOutcome::Empty { .. }), "{outcome:?}");
    }

    /// H6 for Chinese text: a quarter of the bytes is far too few tokens, so a note
    /// that cannot fit is not sent, and one cut to the window is seen to be cut.
    #[test]
    fn chinese_text_is_counted_by_the_character() {
        let note = format!("# T\n\n{}\n", "今天天气很好我们去公园散步。".repeat(400));
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::LmStudio, &note);
        let whole = session
            .check_me(&ws, &path, &[BlockRef::Index(1)], 0)
            .unwrap();
        let tokens = delu_ai::estimate_prompt_tokens(whole.request());
        assert!(tokens > 5_600, "one per character: {tokens}");
        let output = whole.request().max_output_tokens.unwrap();
        let window = u32::try_from(tokens).unwrap() + output - 500;
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::LmStudio, &note);
        session.set_local_context_cap(Some(window));
        let run = session
            .check_me(&ws, &path, &[BlockRef::Index(1)], 0)
            .unwrap();
        assert!(
            run.too_long_for_model(),
            "bytes/4 would have let it through"
        );
        // No window known: a server that kept 2,048 of them cut the note.
        let outcome = outcome_counting(ProviderKind::LmStudio, None, &note, counted(2_048, 0));
        assert_eq!(outcome, RunOutcome::TooLong);
    }

    /// A small window counts the answer for less, so more of the note is sent; the answer
    /// then gets the room that prompt leaves.
    #[test]
    fn a_small_window_gets_a_smaller_answer_budget() {
        let off = delu_ai::Thinking::Off;
        assert_eq!(output_tokens(true, None, off), 2048);
        assert_eq!(output_tokens(true, Some(16_384), off), 2048);
        assert_eq!(output_tokens(true, Some(4096), off), 1365);
        assert_eq!(output_tokens(true, Some(2048), off), 1280);
        assert_eq!(output_tokens(false, Some(4096), off), 1024);
        // About a thousand tokens of note now fit LM Studio's default window.
        let note = format!("# T\n\n{}\n", "word ".repeat(800));
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::LmStudio, &note);
        session.set_local_context_cap(Some(4096));
        let run = session
            .check_me(&ws, &path, &[BlockRef::Index(1)], 0)
            .unwrap();
        assert!(!run.too_long_for_model());
        let prompt = u32::try_from(delu_ai::estimate_prompt_tokens(run.request())).unwrap();
        assert!(prompt > 4096 - 2048, "the note needs the room: {prompt}");
        assert_eq!(run.request().max_output_tokens, Some(4096 - prompt));
    }

    /// Every window from 2,048 to 8,192: the answer keeps the full budget wherever the
    /// whole note fits beside it, which it always had before the budget followed the
    /// window (then counted as a quarter of the bytes, plus 2,048). Only a note that needs
    /// the room shrinks it, never under the window's own share.
    #[test]
    fn a_note_that_fits_gets_the_full_answer_at_every_window() {
        let off = delu_ai::Thinking::Off;
        for n in [2, 12, 60, 120] {
            let note = parts_note(n, english);
            let (ws, mut session, path, _llm) =
                setup_with(MockLlm::new(), ProviderKind::LmStudio, &note);
            let whole = session.check_me(&ws, &path, &blocks(n), 0).unwrap();
            let request = whole.request();
            let parts = request.messages.iter().flat_map(|m| m.content.iter());
            let bytes = request.system.len() + parts.map(|p| p.text.len()).sum::<usize>();
            let fitted_from = u32::try_from(bytes / 4).unwrap() + LOCAL_MAX_TOKENS;
            for window in (2048..=8192).step_by(64) {
                let (ws, mut session, path, _llm) = windowed(&note, window);
                let run = session.check_me(&ws, &path, &blocks(n), 0).unwrap();
                let given = run.request().max_output_tokens.unwrap();
                let at = format!("{n} paragraphs, window {window}");
                if fitted_from <= window {
                    assert_eq!(given, LOCAL_MAX_TOKENS, "{at}");
                    assert_eq!(run.part(), None, "{at}");
                }
                if !run.too_long_for_model() {
                    assert!(given >= output_tokens(true, Some(window), off), "{at}");
                    assert!(given <= LOCAL_MAX_TOKENS, "{at}");
                    let needs = delu_ai::estimate_request_tokens(run.request());
                    assert!(needs <= window as usize, "{at}: needs {needs}");
                }
            }
        }
    }

    /// H3: what a shrunk run did not send is still unread afterwards.
    #[test]
    fn a_shrunk_run_leaves_the_rest_unread() {
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::Ollama, TWO_PARAS);
        let whole = session
            .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
            .unwrap();
        let two = window_taking(whole.request());
        let (mut ws, mut session, path, _llm) = setup_with(
            MockLlm::with_responses(["{\"nothing_to_flag\":true,\"annotations\":[]}"]),
            ProviderKind::Ollama,
            TWO_PARAS,
        );
        session.set_local_context_cap(Some(two - 1));
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1), BlockRef::Index(2)], 0)
                .unwrap();
            session.run(&mut ws, run, 1_000).await.unwrap();
        });
        assert!(read(&session, &path, 1), "the sent paragraph is read");
        assert!(!read(&session, &path, 2), "the other one is not");
    }

    /// A weak local answer (broken JSON) settles as nothing usable: no error, no
    /// retry. The same reply from a cloud provider still fails the run.
    /// An empty answer and a thinking-only truncated answer are unreadable,
    /// never a silent read-and-empty: a manual local press settles as
    /// `NothingUsable` (the honest line upstream), for both shapes.
    #[test]
    fn an_empty_or_truncated_local_answer_is_nothing_usable() {
        let (mut ws, mut session, path, llm) = setup_with(
            MockLlm::with_results([Err(delu_ai::LlmError::Truncated), Ok(String::new())]),
            ProviderKind::Ollama,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            let outcome = session.run(&mut ws, run, 2_000).await.unwrap();
            assert!(
                matches!(outcome, RunOutcome::NothingUsable { .. }),
                "thinking-only truncation: {outcome:?}"
            );
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 3_000)
                .unwrap();
            let outcome = session.run(&mut ws, run, 4_000).await.unwrap();
            assert!(
                matches!(outcome, RunOutcome::NothingUsable { .. }),
                "empty answer: {outcome:?}"
            );
        });
        assert_eq!(llm.calls(), 2);
    }

    /// For a local model the title block is context, never under review:
    /// `prepare` drops it from the plan's blocks while the snapshot still
    /// carries its text. A cloud plan keeps whatever it was given.
    #[test]
    fn the_title_is_context_not_review_for_local_models() {
        for (kind, excluded) in [
            (ProviderKind::Ollama, true),
            (ProviderKind::Anthropic, false),
        ] {
            let (ws, mut session, path, _llm) = setup_with(MockLlm::new(), kind.clone(), TWO_PARAS);
            session.open_note(&ws, &path).unwrap();
            let ids: Vec<delu_ai::BlockId> = session
                .notes
                .get(&path)
                .expect("open")
                .tracker
                .ids_in_order();
            assert!(ids.len() >= 3, "title plus two paragraphs: {ids:?}");
            let (title_id, para_id) = (ids[0].clone(), ids[1].clone());
            let plan = {
                let st = session.notes.get_mut(&path).expect("open");
                st.engine.track_block(&title_id, "# T");
                st.engine
                    .track_block(&para_id, "Everyone always agrees with this.");
                st.engine
                    .manual_request(&[title_id.clone(), para_id.clone()], 0)
                    .unwrap()
            };
            let run = session.prepare(&ws, &path, plan);
            let planned: Vec<&delu_ai::BlockId> =
                run.plan.blocks.iter().map(|b| &b.block_id).collect();
            assert_eq!(
                planned.contains(&&title_id),
                !excluded,
                "{kind:?}: title under review = {planned:?}"
            );
            assert!(
                run.snapshot.iter().any(|b| b.block_id == title_id),
                "{kind:?}: title stays in the snapshot as context"
            );
        }
    }

    /// Records the requests it is sent, answers nothing-to-flag.
    #[derive(Default)]
    struct CaptureLlm {
        seen: std::sync::Mutex<Vec<delu_ai::CompletionRequest>>,
    }

    impl delu_ai::LlmClient for CaptureLlm {
        fn complete(
            &self,
            req: delu_ai::CompletionRequest,
        ) -> delu_ai::LlmFuture<'_, Result<delu_ai::CompletionResponse, delu_ai::LlmError>>
        {
            self.seen.lock().expect("seen").push(req);
            Box::pin(futures::future::ready(Ok(delu_ai::CompletionResponse {
                text: "{\"annotations\":[],\"nothing_to_flag\":true}".into(),
                usage: delu_ai::Usage::default(),
                model: "mock".into(),
            })))
        }
    }

    /// From the app's default switch state (five switched kinds, none off)
    /// to the request a local model is actually sent: the schema enum and
    /// the prompt's kind list are the four local-tier kinds. Assumption off
    /// leaves three; every tier kind off runs nothing and says so. A cloud
    /// run with the same settings keeps exactly the five switched kinds.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one chain from switch state to request body, case by case"
    )]
    fn local_kinds_come_from_switches_to_the_request_body() {
        use delu_ai::{Kind, ProviderKind};
        let switched = [
            Kind::Counterpoint,
            Kind::Steelman,
            Kind::Fallacy,
            Kind::Assumption,
            Kind::Contradiction,
        ];
        let run_case = |provider: ProviderKind, disabled: Vec<Kind>| {
            let vault = MemoryVault::new();
            vault.put("n.md", TWO_PARAS).unwrap();
            let mut ws = futures::executor::block_on(Workspace::open(
                vault,
                FixedClock::new(0),
                SeqUlidGen::new(),
            ))
            .unwrap();
            let capture = std::sync::Arc::new(CaptureLlm::default());
            let settings = delu_ai::ReaderSettings {
                enabled_kinds: switched
                    .iter()
                    .copied()
                    .filter(|k| !disabled.contains(k))
                    .collect(),
                disabled_kinds: disabled,
                ..delu_ai::ReaderSettings::default()
            };
            let mut session = ReaderSession::new(
                std::sync::Arc::clone(&capture),
                ModelRef {
                    provider,
                    model: "mock".into(),
                },
                settings,
            );
            let path = VaultPath::new("n.md").unwrap();
            session.open_note(&ws, &path).unwrap();
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            let outcome = futures::executor::block_on(session.run(&mut ws, run, 2_000));
            (capture, outcome)
        };
        let enum_of = |capture: &CaptureLlm, i: usize| -> Vec<String> {
            let seen = capture.seen.lock().expect("seen");
            seen[i]
                .json_schema
                .as_ref()
                .and_then(|s| s.pointer("/properties/annotations/items/properties/kind/enum"))
                .and_then(serde_json::Value::as_array)
                .map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
        };
        // Default switches: four tier kinds reach the local request.
        let (capture, outcome) = run_case(ProviderKind::Ollama, vec![]);
        assert!(outcome.is_ok(), "{outcome:?}");
        let mut got = enum_of(&capture, 0);
        got.sort();
        assert_eq!(
            got,
            ["ambiguity", "assumption", "evidence_gap", "question"],
            "every card kind a local model may raise is offered"
        );
        if let Ok(out) = std::env::var("DELU_REQUEST_BODY_OUT") {
            let seen = capture.seen.lock().expect("seen");
            let body = serde_json::to_string_pretty(&seen[0]).expect("body");
            std::fs::write(&out, body).expect("write request body");
        }
        // Assumption switched off: three remain.
        let (capture, _) = run_case(ProviderKind::LmStudio, vec![Kind::Assumption]);
        let mut got = enum_of(&capture, 0);
        got.sort();
        assert_eq!(got, ["ambiguity", "evidence_gap", "question"]);
        // Everything a local model may raise is off: no call, and told.
        let (capture, outcome) = run_case(ProviderKind::Ollama, delu_ai::LOCAL_TIER_KINDS.to_vec());
        assert!(
            matches!(outcome, Err(ReaderError::NoKinds)),
            "told, not silent: {outcome:?}"
        );
        assert_eq!(capture.seen.lock().expect("seen").len(), 0, "no check runs");
        // Cloud with the same default switches, unchanged byte for byte:
        // the prompt names exactly the five switched kinds (question,
        // evidence_gap and ambiguity never reach a cloud prompt today),
        // while the schema still lists every kind as it always has.
        let (capture, _) = run_case(ProviderKind::Anthropic, vec![]);
        let text: String = {
            let seen = capture.seen.lock().expect("seen");
            seen[0]
                .messages
                .iter()
                .flat_map(|m| &m.content)
                .map(|p| p.text.clone())
                .collect()
        };
        assert!(
            text.contains(
                "Kinds for this run: counterpoint, steelman, fallacy, assumption, contradiction"
            ),
            "cloud prompt kinds unchanged: {text:.300}"
        );
        assert_eq!(
            enum_of(&capture, 0).len(),
            8,
            "cloud schema unchanged (all kinds)"
        );
    }

    /// A declined run (all kinds off) settles its engine run: the next
    /// press is answered the same way, never "already reading".
    #[test]
    fn a_declined_run_leaves_nothing_in_flight() {
        use delu_ai::{Kind, ProviderKind};
        let vault = MemoryVault::new();
        vault.put("n.md", TWO_PARAS).unwrap();
        let mut ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqUlidGen::new(),
        ))
        .unwrap();
        let capture = std::sync::Arc::new(CaptureLlm::default());
        let settings = delu_ai::ReaderSettings {
            enabled_kinds: vec![Kind::Counterpoint],
            disabled_kinds: delu_ai::LOCAL_TIER_KINDS.to_vec(),
            ..delu_ai::ReaderSettings::default()
        };
        let mut session = ReaderSession::new(
            std::sync::Arc::clone(&capture),
            ModelRef {
                provider: ProviderKind::Ollama,
                model: "mock".into(),
            },
            settings,
        );
        let path = VaultPath::new("n.md").unwrap();
        session.open_note(&ws, &path).unwrap();
        for now in [1_000u64, 2_000] {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], now)
                .expect("a second press replans, never already-reading");
            let outcome = futures::executor::block_on(session.run(&mut ws, run, now + 500));
            assert!(
                matches!(outcome, Err(ReaderError::NoKinds)),
                "declined again, told: {outcome:?}"
            );
        }
        assert_eq!(capture.seen.lock().expect("seen").len(), 0, "nothing sent");
    }

    /// A cloud press with every kind off is refused by the engine before
    /// any plan exists: nothing is sent and the refusal is told, not lost.
    #[test]
    fn a_cloud_press_with_every_kind_off_sends_nothing() {
        use delu_ai::{EngineError, ProviderKind};
        let vault = MemoryVault::new();
        vault.put("n.md", TWO_PARAS).unwrap();
        let ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqIdGen::new("id"),
        ))
        .unwrap();
        let capture = std::sync::Arc::new(CaptureLlm::default());
        let settings = delu_ai::ReaderSettings {
            enabled_kinds: Vec::new(),
            ..delu_ai::ReaderSettings::default()
        };
        let mut session = ReaderSession::new(
            std::sync::Arc::clone(&capture),
            ModelRef {
                provider: ProviderKind::Anthropic,
                model: "mock".into(),
            },
            settings,
        );
        let path = VaultPath::new("n.md").unwrap();
        session.open_note(&ws, &path).unwrap();
        let refused = session.check_me(&ws, &path, &[BlockRef::Index(1)], 1_000);
        assert!(
            matches!(refused, Err(ReaderError::Engine(EngineError::NoKinds))),
            "refused at the press, told plainly: {refused:?}"
        );
        assert_eq!(
            capture.seen.lock().expect("seen").len(),
            0,
            "nothing sent, cloud or local"
        );
    }

    /// A gone model holds every automatic read (three reopened sessions on
    /// the carried settings included) while a press always probes it.
    #[test]
    fn a_gone_model_sends_nothing_again_until_another_is_picked() {
        let gone = delu_ai::LlmError::ModelGone {
            model: "mock".into(),
            provider: "OpenCode Go".into(),
        };
        let empty = Ok(r#"{"nothing_to_flag":true,"annotations":[]}"#.to_owned());
        let (mut ws, mut session, path, llm) = setup_with(
            MockLlm::with_results([Err(gone), empty.clone(), empty]),
            ProviderKind::OpenCodeGo,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            let refused = session.run(&mut ws, run, 2_000).await;
            assert!(
                matches!(
                    refused,
                    Err(ReaderError::Llm(delu_ai::LlmError::ModelGone { .. }))
                ),
                "the 410 read fails typed: {refused:?}"
            );
            assert_eq!(llm.calls(), 1);
            // The gone stop holds automatic reads, never for good: it is a day at most.
            assert!(
                session.tick(&ws, 200_000, ENV).is_empty(),
                "no automatic run"
            );
            assert_eq!(llm.calls(), 1, "nothing more sent");
            // Three reopened sessions on the carried settings: still nothing.
            let carried = session.settings().clone();
            assert!(
                carried
                    .stops
                    .iter()
                    .any(|s| s.reason == delu_ai::StopReason::ModelGone && s.model == "mock"),
                "the session learned the gone model: {:?}",
                carried.stops
            );
            for _ in 0..3 {
                let mut reopened = ReaderSession::new(
                    Arc::clone(&llm),
                    ModelRef {
                        provider: ProviderKind::OpenCodeGo,
                        model: "mock".into(),
                    },
                    carried.clone(),
                );
                reopened.open_note(&ws, &path).unwrap();
                assert!(
                    reopened.tick(&ws, 300_000, ENV).is_empty(),
                    "reopen sends nothing"
                );
            }
            assert_eq!(llm.calls(), 1, "three reopens sent nothing");
            // Their own press is a probe: it is never refused for good, and a
            // model that answers again clears the stop.
            let mut reopened = ReaderSession::new(
                Arc::clone(&llm),
                ModelRef {
                    provider: ProviderKind::OpenCodeGo,
                    model: "mock".into(),
                },
                carried.clone(),
            );
            reopened.open_note(&ws, &path).unwrap();
            let run = reopened
                .check_me(&ws, &path, &[BlockRef::Index(1)], 301_000)
                .expect("a press probes the model again");
            assert!(reopened.run(&mut ws, run, 302_000).await.is_ok());
            assert_eq!(llm.calls(), 2, "the press went out");
            // Another model picked: the next read goes out.
            let mut switched = ReaderSession::new(
                Arc::clone(&llm),
                ModelRef {
                    provider: ProviderKind::OpenCodeGo,
                    model: "other-model".into(),
                },
                carried,
            );
            switched.open_note(&ws, &path).unwrap();
            let run = switched
                .check_me(&ws, &path, &[BlockRef::Index(1)], 302_000)
                .expect("the picked model reads");
            let _ = switched.run(&mut ws, run, 303_000).await;
            assert_eq!(
                llm.calls(),
                3,
                "the next read after picking another model went out"
            );
        });
    }

    /// A quota failure's wait survives a reopened session (seeded from
    /// settings, as the host carries it): automatic sends nothing during
    /// the wait, and a manual press still goes out.
    #[test]
    fn a_quota_stop_waits_out_reopen_but_manual_still_sends() {
        let quota = delu_ai::LlmError::QuotaExceeded("quota".into());
        let (mut ws, mut session, path, llm) = setup_with(
            MockLlm::with_results([Err(quota.clone()), Ok(String::new())]),
            ProviderKind::Anthropic,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
                .unwrap();
            assert!(session.run(&mut ws, run, 2_000).await.is_err());
            assert_eq!(llm.calls(), 1);
            assert!(
                session.tick(&ws, 61_000, ENV).is_empty(),
                "automatic waits out the stop in this session"
            );
            // Reopened: the host carries the stop in settings.
            let carried = session.settings().clone();
            let mut reopened = ReaderSession::new(
                Arc::clone(&llm),
                ModelRef {
                    provider: ProviderKind::Anthropic,
                    model: "mock".into(),
                },
                carried,
            );
            reopened.open_note(&ws, &path).unwrap();
            assert!(
                reopened.tick(&ws, 62_000, ENV).is_empty(),
                "reopening does not bypass the wait"
            );
            assert_eq!(llm.calls(), 1, "nothing sent while stopped");
            let run = reopened
                .check_me(&ws, &path, &[BlockRef::Index(1)], 63_000)
                .expect("a press is never blocked by the stop");
            let _ = reopened.run(&mut ws, run, 64_000).await;
            assert_eq!(llm.calls(), 2, "the manual press went out");
        });
    }
    const ONE_PARA_BODY: &str = "Everyone always agrees that minimum parking mandates are \
        essential for every growing city, and nobody has ever shown that they cause any harm \
        to housing supply, so the debate is settled.";

    /// A session with one paragraph owed a read, so the next tick can plan it:
    /// these tests press nothing and only watch whether the automatic read goes.
    fn owed_setup(llm: MockLlm, provider: ProviderKind) -> (Ws, Session, VaultPath, Arc<MockLlm>) {
        let text = format!("# T\n\n{ONE_PARA_BODY}\n");
        let (ws, mut session, path, llm) = setup_with(llm, provider, &text);
        session
            .restore_pending(&ws, &path, &[delu_ai::content_hash(ONE_PARA_BODY)], &[], 0)
            .unwrap();
        (ws, session, path, llm)
    }

    /// A quota stop belongs to the key it was raised under: another key ends it
    /// in the open session, without anyone lowering a switch.
    #[test]
    fn a_key_stop_ends_when_the_key_changes() {
        let quota = delu_ai::LlmError::QuotaExceeded("quota".into());
        let (mut ws, mut session, _path, llm) = owed_setup(
            MockLlm::with_results([
                Err(quota),
                Ok(r#"{"nothing_to_flag":true,"annotations":[]}"#.into()),
            ]),
            ProviderKind::Anthropic,
        );
        session.set_key_stamp("k1".into());
        futures::executor::block_on(async {
            let run = session.tick(&ws, 0, ENV).pop().expect("a read is owed");
            assert!(session.run(&mut ws, run, 1_000).await.is_err());
            assert!(
                session.tick(&ws, 200_000, ENV).is_empty(),
                "the same key stays stopped"
            );
            session.set_key_stamp("k2".into());
            let run = session
                .tick(&ws, 200_000, ENV)
                .pop()
                .expect("a new key ends the stop by itself");
            assert!(session.run(&mut ws, run, 201_000).await.is_ok());
        });
        assert_eq!(llm.calls(), 2);
    }

    /// The stop is about the model and provider too: changing either lets the
    /// next automatic read out, and going back brings it back while it is true.
    #[test]
    fn a_stop_ends_when_the_model_or_provider_changes_and_returns_while_true() {
        let quota = delu_ai::LlmError::QuotaExceeded("quota".into());
        let (mut ws, mut session, _path, llm) = owed_setup(
            MockLlm::with_results([Err(quota.clone()), Err(quota.clone()), Err(quota)]),
            ProviderKind::Anthropic,
        );
        session.set_key_stamp("k1".into());
        let pick = |session: &mut Session, provider, model: &str| {
            session.set_llm(
                llm.clone(),
                ModelRef {
                    provider,
                    model: model.into(),
                },
            );
        };
        futures::executor::block_on(async {
            let run = session.tick(&ws, 0, ENV).pop().expect("a read is owed");
            assert!(session.run(&mut ws, run, 1_000).await.is_err());
            // Another model: the old stop no longer matches.
            pick(&mut session, ProviderKind::Anthropic, "other");
            let run = session
                .tick(&ws, 200_000, ENV)
                .pop()
                .expect("another model ends the stop");
            assert!(session.run(&mut ws, run, 201_000).await.is_err());
            // Back: the first stop is still true.
            pick(&mut session, ProviderKind::Anthropic, "mock");
            assert!(
                session.tick(&ws, 400_000, ENV).is_empty(),
                "going back brings back what is still true"
            );
            // Another provider: nothing of the old stop applies.
            pick(&mut session, ProviderKind::OpenAi, "mock");
            let run = session
                .tick(&ws, 600_000, ENV)
                .pop()
                .expect("another provider ends the stop");
            assert!(session.run(&mut ws, run, 601_000).await.is_err());
            pick(&mut session, ProviderKind::Anthropic, "mock");
            assert!(
                session.tick(&ws, 800_000, ENV).is_empty(),
                "back on the provider, the stop is still true"
            );
        });
    }

    /// A gone model is held, not sealed: the provider listing it again ends
    /// the stop, and the next automatic read goes.
    #[test]
    fn a_gone_model_listed_again_reads_again() {
        let gone = delu_ai::LlmError::ModelGone {
            model: "mock".into(),
            provider: "Anthropic".into(),
        };
        let (mut ws, mut session, _path, llm) = owed_setup(
            MockLlm::with_results([
                Err(gone),
                Ok(r#"{"nothing_to_flag":true,"annotations":[]}"#.into()),
            ]),
            ProviderKind::Anthropic,
        );
        futures::executor::block_on(async {
            let run = session.tick(&ws, 0, ENV).pop().expect("a read is owed");
            assert!(session.run(&mut ws, run, 1_000).await.is_err());
            assert!(
                session.tick(&ws, 100_000, ENV).is_empty(),
                "held while the model is gone"
            );
            assert!(
                !session.set_listed_models(&ProviderKind::Anthropic, &[]),
                "no answer ends nothing"
            );
            assert!(
                session.set_listed_models(&ProviderKind::Anthropic, &["mock".to_owned()]),
                "the provider names it again: the stop ends"
            );
            let run = session
                .tick(&ws, 200_000, ENV)
                .pop()
                .expect("listed again: the next automatic read goes");
            assert!(session.run(&mut ws, run, 201_000).await.is_ok());
        });
        assert_eq!(llm.calls(), 2, "one failed read, one read after the list");
    }

    /// A gone model's stop is a day at most: after it, the automatic read is
    /// tried again even with no list and no press.
    #[test]
    fn a_gone_model_stop_ends_after_a_day() {
        let gone = delu_ai::LlmError::ModelGone {
            model: "mock".into(),
            provider: "Anthropic".into(),
        };
        let (mut ws, mut session, _path, llm) = owed_setup(
            MockLlm::with_results([
                Err(gone),
                Ok(r#"{"nothing_to_flag":true,"annotations":[]}"#.into()),
            ]),
            ProviderKind::Anthropic,
        );
        futures::executor::block_on(async {
            let run = session.tick(&ws, 0, ENV).pop().expect("a read is owed");
            assert!(session.run(&mut ws, run, 1_000).await.is_err());
            let just_before = 1_000 + crate::MODEL_GONE_MS - 1;
            assert!(
                session.tick(&ws, just_before, ENV).is_empty(),
                "still held a millisecond before the day is up"
            );
            let run = session
                .tick(&ws, 1_000 + crate::MODEL_GONE_MS, ENV)
                .pop()
                .expect("a day ends every stop");
            assert!(session.run(&mut ws, run, just_before + 1).await.is_ok());
        });
        assert_eq!(llm.calls(), 2, "the day ended the stop");
    }

    /// A clock set back cannot stretch a stop past its own length: the record
    /// is repaired to one length from the new now, then ends.
    #[test]
    fn a_clock_set_back_does_not_stretch_a_stop() {
        let now0 = 1_800_000_000_000u64;
        let quota = delu_ai::LlmError::QuotaExceeded("quota".into());
        let (mut ws, mut session, _path, _llm) = owed_setup(
            MockLlm::with_results([Err(quota), Ok(String::new())]),
            ProviderKind::Anthropic,
        );
        // The stop alone decides: no cooldown in the way of the later check.
        session.set_settings(delu_ai::ReaderSettings {
            cooldown_ms: 0,
            ..delu_ai::ReaderSettings::default()
        });
        futures::executor::block_on(async {
            let run = session.tick(&ws, now0, ENV).pop().expect("a read is owed");
            assert!(session.run(&mut ws, run, now0 + 1_000).await.is_err());
        });
        let back = now0 - 365 * 24 * 3_600_000;
        assert!(
            session.tick(&ws, back, ENV).is_empty(),
            "right after the setback the stop still holds"
        );
        assert_eq!(
            session.tick(&ws, back + 3_600_001, ENV).len(),
            1,
            "one length later it is over, not a year later"
        );
    }

    /// An unreadable local answer (broken JSON) is not read-and-empty: the
    /// blocks stay unchecked for one automatic retry, then settle until
    /// their text changes; a manual press always reads again.
    #[test]
    fn a_broken_local_reply_retries_once_then_settles() {
        let para = "Everyone always agrees that minimum parking mandates are \
            essential for every growing city, and nobody has ever shown that they cause any harm \
            to housing supply, so the debate is settled.";
        let one_para = format!("# T\n\n{para}\n");
        let (mut ws, mut session, path, llm) = setup_with(
            MockLlm::with_responses(["{not json", "{still not json", "{never json"]),
            ProviderKind::Ollama,
            &one_para,
        );
        session
            .restore_pending(&ws, &path, &[delu_ai::content_hash(para)], &[], 0)
            .unwrap();
        futures::executor::block_on(async {
            // Automatic path: the owed paragraph is pending, so tick plans it.
            let first = session.tick(&ws, 0, ENV);
            assert_eq!(first.len(), 1, "the automatic read plans once");
            let outcome = session
                .run(&mut ws, first.into_iter().next().unwrap(), 1_000)
                .await
                .unwrap();
            assert!(matches!(outcome, RunOutcome::NothingUsable { .. }));
            // Not settled: the automatic path plans the same block once more.
            let retry = session.tick(&ws, 200_000, ENV);
            assert_eq!(retry.len(), 1, "one automatic retry stays available");
            let outcome = session
                .run(&mut ws, retry.into_iter().next().unwrap(), 201_000)
                .await
                .unwrap();
            assert!(matches!(outcome, RunOutcome::NothingUsable { .. }));
        });
        assert_eq!(llm.calls(), 2);
        assert!(
            session.tick(&ws, 400_000, ENV).is_empty(),
            "after the one retry the blocks settle until their text changes"
        );
        // A press reads again even settled.
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 401_000)
                .unwrap();
            let outcome = session.run(&mut ws, run, 402_000).await.unwrap();
            assert!(matches!(outcome, RunOutcome::NothingUsable { .. }));
        });
        assert_eq!(llm.calls(), 3, "the press was one more call, no loop");

        let (mut ws, mut session, path, _llm) = setup_with(
            MockLlm::with_responses(["{not json"]),
            ProviderKind::Anthropic,
            TWO_PARAS,
        );
        futures::executor::block_on(async {
            let run = session
                .check_me(&ws, &path, &[BlockRef::Index(1)], 0)
                .unwrap();
            let err = session.run(&mut ws, run, 1_000).await;
            assert!(
                matches!(err, Err(ReaderError::Response(_))),
                "a cloud broken reply still fails: {err:?}"
            );
        });
    }

    /// A title and `n` paragraphs of one size, each naming its number.
    fn parts_note(n: usize, line: impl Fn(usize) -> String) -> String {
        let paragraphs: Vec<String> = (1..=n).map(line).collect();
        format!("# T\n\n{}\n", paragraphs.join("\n\n"))
    }

    fn english(i: usize) -> String {
        format!(
            "Paragraph {i:02} says that parking mandates raise the price of every new home, \
             that nobody has shown otherwise, and that the matter is therefore settled for good."
        )
    }

    fn chinese(i: usize) -> String {
        format!(
            "第{i:02}段。停车位配建标准抬高了每一套新房的价格，没有人证明过相反的结论，所以这件事已经有了定论。"
        )
    }

    fn blocks(n: usize) -> Vec<BlockRef> {
        (0..=n).map(BlockRef::Index).collect()
    }

    /// The smallest window that takes this request's prompt beside the answer budget it
    /// is then given.
    fn window_taking(request: &delu_ai::CompletionRequest) -> u32 {
        let prompt = u32::try_from(delu_ai::estimate_prompt_tokens(request)).unwrap();
        (prompt + LOCAL_MIN_TOKENS)
            .max((prompt * 3).div_ceil(2))
            .min(prompt + LOCAL_MAX_TOKENS)
    }

    /// The window a whole local read of a note with `n` paragraphs needs.
    fn window_for(n: usize, line: impl Fn(usize) -> String) -> u32 {
        let (ws, mut session, path, _llm) =
            setup_with(MockLlm::new(), ProviderKind::LmStudio, &parts_note(n, line));
        let whole = session.check_me(&ws, &path, &blocks(n), 0).unwrap();
        window_taking(whole.request()) + 8
    }

    /// A local session over `note` with that window.
    fn windowed(note: &str, window: u32) -> (Ws, Session, VaultPath, Arc<MockLlm>) {
        let (ws, mut session, path, llm) = setup_with(MockLlm::new(), ProviderKind::LmStudio, note);
        session.set_local_context_cap(Some(window));
        (ws, session, path, llm)
    }

    /// The paragraph numbers a run sends, as the request carries them, in order.
    fn sent(run: &PendingRun, n: usize, line: impl Fn(usize) -> String) -> Vec<usize> {
        let text: String = run
            .request()
            .messages
            .iter()
            .flat_map(|m| m.content.iter().map(|p| p.text.as_str()))
            .collect();
        let mut at: Vec<(usize, usize)> = (1..=n)
            .filter_map(|i| text.find(&line(i)).map(|at| (at, i)))
            .collect();
        at.sort_unstable();
        at.into_iter().map(|(_, i)| i).collect()
    }

    fn press(
        ws: &mut Ws,
        session: &mut Session,
        path: &VaultPath,
        n: usize,
        line: impl Fn(usize) -> String,
        now: u64,
    ) -> (Vec<usize>, Option<PartRead>) {
        let run = session.check_me(ws, path, &blocks(n), now).unwrap();
        let out = (sent(&run, n, line), run.part());
        assert!(!run.too_long_for_model(), "what is chosen fits");
        futures::executor::block_on(session.run(ws, run, now)).unwrap();
        out
    }

    fn edit(ws: &mut Ws, session: &mut Session, path: &VaultPath, i: usize, text: &str, now: u64) {
        futures::executor::block_on(ws.apply_block_edit(path, i, text)).unwrap();
        session
            .block_edited(ws, path, &BlockRef::Index(i), now)
            .unwrap();
    }

    fn part(read: usize, of: usize, too_long: usize) -> PartRead {
        PartRead { read, of, too_long }
    }

    /// H3: Check me moves on with every press until the whole note is read, each paragraph
    /// once, the newest edit first; a further press starts over.
    #[test]
    fn check_me_reads_a_long_note_in_parts_newest_first() {
        for line in [english as fn(usize) -> String, chinese] {
            let note = parts_note(12, line);
            let (mut ws, mut session, path, llm) = windowed(&note, window_for(5, line));
            let (three, nine) = (line(3), line(9));
            edit(&mut ws, &mut session, &path, 3, &three, 10);
            edit(&mut ws, &mut session, &path, 9, &nine, 20);
            let (s, p) = press(&mut ws, &mut session, &path, 12, line, 1_000);
            assert_eq!(s, [1, 2, 3, 4, 9], "the edited two, then the note's order");
            assert_eq!(p, Some(part(5, 12, 0)));
            let (s, p) = press(&mut ws, &mut session, &path, 12, line, 2_000);
            assert_eq!((s, p), (vec![5, 6, 7, 8, 10], Some(part(10, 12, 0))));
            let (s, p) = press(&mut ws, &mut session, &path, 12, line, 3_000);
            assert_eq!((s, p), (vec![11, 12], Some(part(12, 12, 0))));
            for i in 1..=12 {
                assert!(read(&session, &path, i), "paragraph {i} is read");
            }
            // All read: the next press starts over, and the one after moves on again.
            let (s, p) = press(&mut ws, &mut session, &path, 12, line, 4_000);
            assert_eq!((s, p), (vec![1, 2, 3, 4, 9], Some(part(5, 12, 0))));
            let (s, _) = press(&mut ws, &mut session, &path, 12, line, 5_000);
            assert_eq!(s, [5, 6, 7, 8, 10]);
            assert_eq!(llm.calls(), 5, "one press, one call");
        }
    }

    /// H3: a paragraph changed between two presses comes first in the next one.
    #[test]
    fn typing_between_presses_puts_the_changed_paragraph_first() {
        let note = parts_note(12, english);
        let (mut ws, mut session, path, _llm) = windowed(&note, window_for(5, english));
        let (s, _) = press(&mut ws, &mut session, &path, 12, english, 1_000);
        assert_eq!(s, [1, 2, 3, 4, 5]);
        let changed = english(2).replace("for good", "forever");
        edit(&mut ws, &mut session, &path, 2, &changed, 2_000);
        let line = |i: usize| if i == 2 { changed.clone() } else { english(i) };
        let (s, p) = press(&mut ws, &mut session, &path, 12, line, 3_000);
        assert_eq!(s, [2, 6, 7, 8, 9]);
        assert_eq!(p, Some(part(9, 12, 0)));
        let (s, p) = press(&mut ws, &mut session, &path, 12, line, 4_000);
        assert_eq!((s, p), (vec![10, 11, 12], Some(part(12, 12, 0))));
    }

    /// A paragraph bigger than the window is never sent, cut or whole, and never counts as
    /// read; the others are read round and round as before.
    #[test]
    fn a_paragraph_bigger_than_the_window_is_left_out_and_said() {
        let huge = "Nobody ever rides the bus by choice and every route runs empty. ".repeat(200);
        let line = |i: usize| {
            if i == 3 {
                huge.trim().to_owned()
            } else {
                english(i)
            }
        };
        let note = parts_note(5, line);
        let (mut ws, mut session, path, llm) = windowed(&note, window_for(4, english));
        let (s, p) = press(&mut ws, &mut session, &path, 5, line, 1_000);
        assert_eq!((s, p), (vec![1, 2, 4, 5], Some(part(4, 5, 1))));
        assert!(!read(&session, &path, 3), "never sent, so never read");
        let (s, p) = press(&mut ws, &mut session, &path, 5, line, 2_000);
        assert_eq!(
            (s, p),
            (vec![1, 2, 4, 5], Some(part(4, 5, 1))),
            "starts over"
        );
        assert_eq!(llm.calls(), 2);
    }

    /// An automatic read of one huge paragraph sends nothing, leaves it unread and does not
    /// come back to it until it changes.
    #[test]
    fn an_automatic_read_of_a_huge_paragraph_is_planned_once() {
        let huge = "Nobody ever rides the bus by choice and every route runs empty. ".repeat(200);
        let note = format!("# T\n\n{}\n\n{}\n", english(1), english(2));
        let (mut ws, mut session, path, llm) =
            setup_with(MockLlm::new(), ProviderKind::LmStudio, &note);
        session.set_local_context_cap(Some(3_000));
        edit(&mut ws, &mut session, &path, 2, huge.trim(), 0);
        let mut runs = session.tick(&ws, 30_000, ENV);
        let run = runs.remove(0);
        assert!(run.too_long_for_model());
        assert_eq!(run.part(), Some(part(0, 2, 1)));
        let outcome = futures::executor::block_on(session.run(&mut ws, run, 30_000)).unwrap();
        assert_eq!(outcome, RunOutcome::TooLong);
        assert_eq!(llm.calls(), 0);
        assert!(!read(&session, &path, 2));
        assert!(session.tick(&ws, 300_000, ENV).is_empty());
        assert_eq!(session.next_wake(300_000), None);
    }

    /// Typing in a paragraph that was not sent leaves the run alone.
    #[test]
    fn typing_in_an_unsent_paragraph_keeps_the_read_out() {
        let note = parts_note(2, english);
        let (mut ws, mut session, path, _llm) = windowed(&note, window_for(1, english));
        let run = session.check_me(&ws, &path, &blocks(2), 1_000).unwrap();
        assert_eq!(sent(&run, 2, english), [1]);
        let changed = english(2).replace("for good", "forever");
        edit(&mut ws, &mut session, &path, 2, &changed, 2_000);
        let outcome = futures::executor::block_on(session.run(&mut ws, run, 3_000)).unwrap();
        assert_ne!(outcome, RunOutcome::Discarded);
        assert!(read(&session, &path, 1));
        assert!(!read(&session, &path, 2));
    }

    /// Automatic reads take the newest edit first and go on by themselves, one per gap.
    #[test]
    fn automatic_reads_take_the_parts_under_the_same_gap() {
        let note = parts_note(3, english);
        let (mut ws, mut session, path, llm) = windowed(&note, window_for(1, english));
        for (i, at) in [(1, 10), (2, 20), (3, 30)] {
            let text = english(i).replace("for good", "forever");
            edit(&mut ws, &mut session, &path, i, &text, at);
        }
        let line = |i: usize| english(i).replace("for good", "forever");
        let mut now = 60_000;
        for (want, read) in [(3, 1), (2, 2), (1, 3)] {
            let run = session.tick(&ws, now, ENV).remove(0);
            assert_eq!(sent(&run, 3, line), [want]);
            assert_eq!(run.part().map_or(3, |p| p.read), read);
            futures::executor::block_on(session.run(&mut ws, run, now)).unwrap();
            assert!(
                session.tick(&ws, now + 89_999, ENV).is_empty(),
                "the gap holds"
            );
            now += 90_000;
        }
        assert!(session.tick(&ws, now + 90_000, ENV).is_empty());
        assert_eq!(llm.calls(), 3);
        assert_eq!(session.library_run_starts(now).len(), 3);
    }
}
