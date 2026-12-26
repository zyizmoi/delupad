//! The UI-free half of Delu: a [`Workspace`] over a mirror of the library's
//! Markdown and a [`ReaderSession`] over the built egress client.
//!
//! The editor's document is exported to Markdown and pushed in with [`Bridge::sync_note`];
//! the reader never writes into the real note. Everything the mirror's vault does completes
//! at once, so the async workspace calls are driven with [`drive`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use delu_ai::{CompletionResponse, EnvState, LlmError, ReaderSettings};
use delu_annot::{Annotation, AnnotationId, Kind, NoteId, State};
use delu_core::Workspace;
use delu_ports::VaultPath;
use delu_reader::{
    BlockRef, PendingRun, ReaderError, ReaderSession, ReplyOutcome, RunOutcome, SharedLlm,
};

use super::clock::{SysClock, UlidIds, now_ms};
use super::provider::Choice;
use super::vault::SidecarVault;
use crate::delu_egress::{Built, Egress, HoldFlag};
use crate::delu_settings::Provider;

/// Polls a future once. `None` if it is not ready, which the mirror's vault and the mock model
/// never are (a real network model will need the split-phase `PendingRun::call` path).
pub(crate) fn drive<F: Future>(f: F) -> Option<F::Output> {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

fn drafts_file(note: &str) -> Option<VaultPath> {
    VaultPath::new(format!(".delu/drafts/{note}.json")).ok()
}

/// Why a bridge call failed.
#[derive(Debug)]
pub(crate) enum BridgeError {
    /// The reader refused or failed.
    Reader(ReaderError),
    /// The workspace failed.
    Core(delu_core::Error),
    /// The note path is not a valid vault path.
    Path(String),
    /// A call did not complete at once.
    NotReady,
    /// The selected text is not in the note's Markdown as written (inline marks inside it).
    NotFound,
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reader(e) => write!(f, "{e}"),
            Self::Core(e) => write!(f, "{e}"),
            Self::Path(p) => write!(f, "not a note path: {p}"),
            Self::NotReady => f.write_str("the reader call did not complete"),
            Self::NotFound => f.write_str("select plain text: the selection contains formatting"),
        }
    }
}

impl BridgeError {
    /// What the status line may say: plain words and a next step, never an internal name.
    /// Not a failure, only "not now": Delu is already reading, there is nothing to read yet, or a
    /// gate said to wait. The status line says so and Delu does not look worried.
    pub(crate) fn is_not_now(&self) -> bool {
        use delu_ai::EngineError as E;
        matches!(
            self,
            Self::Reader(ReaderError::Engine(
                E::Busy | E::NothingToReview | E::NotNow(_)
            ))
        )
    }

    pub(crate) fn friendly(&self) -> String {
        match self {
            Self::Reader(e) => e.friendly(),
            Self::Core(_) | Self::NotReady => {
                "Delu could not use the note. Reopen it and try again.".into()
            }
            Self::Path(_) => "This note can't be read by Delu.".into(),
            Self::NotFound => self.to_string(),
        }
    }
}

impl std::error::Error for BridgeError {}

impl From<ReaderError> for BridgeError {
    fn from(e: ReaderError) -> Self {
        Self::Reader(e)
    }
}

impl From<delu_core::Error> for BridgeError {
    fn from(e: delu_core::Error) -> Self {
        Self::Core(e)
    }
}

type Ws = Workspace<SidecarVault, SysClock, UlidIds>;

/// FNV-1a, to give a note without an id a stable one (so its sidecar is found again).
/// Path equality for home matching: exact, then Unicode-normalised.
fn path_eq(a: &str, b: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    a == b || a.nfc().collect::<String>() == b.nfc().collect::<String>()
}

fn fnv(s: &str) -> u128 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    u128::from(h)
}

/// `md` with this fixed frontmatter id (tests building a mirror text by hand).
#[cfg(test)]
pub(crate) fn with_id(md: &str, path: &str) -> String {
    delu_md::frontmatter_set(md, "delu-id", &delu_ports::ulid(0, fnv(path)))
}

/// The reader for one library: workspace, session, and the text last mirrored per note.
pub(crate) struct Bridge {
    ws: Ws,
    session: ReaderSession<Egress>,
    vault: SidecarVault,
    /// An embedder is set (asking the session would load a lazy model).
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the desktop reader tracks whether an embedder is set without loading it"
        )
    )]
    embedder_set: bool,
    /// Where each note's annotations sat at each recent text of the note, so that an undo or redo
    /// that brings an earlier text back brings the anchors back with it.
    history: HashMap<String, History>,
    /// Counts history writes, so the least recently edited note is the one forgotten.
    history_tick: u64,
    /// The notes whose stored quotes were checked for front matter this session (see
    /// `repair_front_quotes`).
    repaired: HashSet<String>,
    /// Notes whose persisted pending read was restored this session (once each,
    /// by note id so a rename does not restore twice: restoring again after
    /// the read lands would spend a second call).
    pending_restored: HashSet<String>,
    /// The pending-read file content last written per note id, so an unchanged
    /// pending set is not rewritten on every sync.
    pending_saved: HashMap<String, String>,
    /// What a restored pending read must still match (provider, model, mode,
    /// consent — a fingerprint, never a key) to be sent: set by the app when
    /// the choice is known. `None` (tests) matches any stamp.
    pending_stamp: Option<String>,
    /// Splices queued for the moments in [`IdMoment`] only, for the app
    /// to write into the real files (`drain_id_writes`):
    /// `(path, Some(id))` sets the line. The mirror never writes a real
    /// note; the app does this through the store.
    id_writes: Vec<(String, Option<String>)>,
    /// The `id:` each note's file carried at its last sync, by path. The
    /// own-action queue compares the mirror id against this to know
    /// which one line a note still needs.
    file_ids: HashMap<String, String>,
    /// Orphan logs a plan could not solve, by content hash: not planned
    /// again until the log changes or an outside change touches notes.
    pub(crate) repair_remembered: HashMap<NoteId, u64>,
    /// Log stems and duplicated ids already planned since this bridge
    /// opened: at most one plan per open for the rest.
    pub(crate) repair_planned: std::collections::HashSet<NoteId>,
    /// A rename's new home, not yet in the log: a note can be renamed
    /// several times in a row, so the Home event is written only when a sync
    /// confirms the name final (see `flush_pending_home`).
    pending_home: HashMap<NoteId, String>,
    /// (path, note id) reservations made in memory since the last drain:
    /// glue feeds them to the store so a move records the id even before
    /// the line reaches the note's file.
    reservations: Vec<(String, String)>,
    /// Recorded home path per delu-id (from the logs' Home events):
    /// the one record of who had the id first.
    home_by_id: HashMap<NoteId, String>,
    /// Notes whose mirror text the session has not finished taking in: the
    /// text's hash, the anchors at the text before it (for the undo
    /// history) and the mapped moves a failed sync was carrying. A sync
    /// writes the mirror before the session and anchor work that can fail,
    /// so a retry finds the text already there; this keeps the missed work
    /// pending until it lands (Try again, the next save, or closing the
    /// note), and it never writes the note itself.
    pending_changes: HashMap<String, PendingChange>,
    /// Evidence that a file is still the note its log belongs to
    /// (`.delu/identity.jsonl`): recorded home, file identity, text
    /// fingerprint per id. A path alone never adopts a log.
    evidence: HashMap<String, delu_annot::EvidenceRecord>,
    /// The evidence index changed in memory; flush it at rest (drain,
    /// quit, open adoption), never per save.
    evidence_dirty: bool,
    /// The telling quotes of each log's open cards, from the logs at
    /// open: quote evidence for adoption checks. All of them, not a
    /// sample: adoption must hold every open card's words, so dropping
    /// one would let a template quote pass for the whole log.
    open_quotes: HashMap<NoteId, Vec<String>>,
    /// Logs whose note was seen deleted, trashed or replaced while this
    /// bridge ran. A quote never adopts them again: only the restored
    /// note (same whole text) or the same file does. In memory only:
    /// a deletion while the app was closed is the accepted leftover
    /// (docs/spec/BRIEF.md, note identity). Bounded by [`GONE_KEEP`].
    gone_ids: HashSet<NoteId>,
    /// The insertion order `gone_ids` is capped by (oldest out first).
    gone_order: std::collections::VecDeque<NoteId>,
    /// Paths whose next sync is the editor's own save (marked by
    /// `sync_note_with_map`): identity continuity there is the
    /// session's, not evidence's — typing may replace the file and
    /// rewrite the quoted words away in the same save.
    own_saves: HashSet<String>,
    /// Telling-quote uniqueness cache (`false` = the quote also occurs
    /// in another note: shared boilerplate, never evidence).
    /// Recomputed per quote on first use; cleared when a sync changes
    /// a text.
    quote_unique: std::cell::RefCell<HashMap<String, bool>>,
}

/// The reader work a sync that already wrote the mirror still owes (see
/// [`Bridge::pending_changes`]).
struct PendingChange {
    /// The mirror text's hash when the sync wrote it.
    text: u64,
    /// The anchors at the text before it, remembered once the session takes
    /// the text in.
    before: Option<Seen>,
    /// Mapped moves `(annotation, quote, before, after)` the sync carried.
    moves: Vec<(String, String, String, String)>,
}

/// How many gone identities stay remembered (a long session may delete many
/// notes; the oldest is forgotten first, and forgetting one only means the
/// accepted leftover case can apply to it again).
const GONE_KEEP: usize = 4096;
/// How many earlier texts of a note keep their anchors (a few hundred small records, no text).
const HISTORY: usize = 256;
/// How many notes keep a history: the least recently edited one is forgotten past this (A09-09),
/// so a long session over many notes does not grow without bound.
const HISTORY_NOTES: usize = 32;

/// The anchors of a note at one text, found again by the text's hash. Quotes are kept as hashes
/// too: no note text stays in memory here (A09-09).
struct Seen {
    text: u64,
    /// (annotation, start, end, state, hash of the quoted characters)
    anchors: Vec<(AnnotationId, usize, usize, State, u64)>,
}

/// A note's earlier texts, oldest first, and when it was last written.
#[derive(Default)]
struct History {
    touched: u64,
    ring: std::collections::VecDeque<Seen>,
}

/// True when the characters `start..end` of `text` hash to `quote` (a [`text_hash`]).
fn holds_hash(text: &str, start: usize, end: usize, quote: u64) -> bool {
    if end < start {
        return false;
    }
    let span: String = text.chars().skip(start).take(end - start).collect();
    span.chars().count() == end - start && text_hash(&span) == quote
}

/// True when the characters `start..end` of `text` are `quote`.
fn holds(text: &str, start: usize, end: usize, quote: &str) -> bool {
    end >= start
        && end - start == quote.chars().count()
        && text.chars().skip(start).take(end - start).eq(quote.chars())
}

/// Where `a` really sits in `text`, in characters: the stored span when it holds the quote, else
/// the quote's occurrence nearest to it. A sidecar written by something that counted from
/// another start (the body without its frontmatter) has spans that name other words; they must
/// never be restored as they are, for that would rewrite the quote with what lies there.
fn on_quote(text: &str, a: &Annotation) -> Option<(usize, usize)> {
    let (s, e) = (a.anchor.start, a.anchor.end);
    if holds(text, s, e, &a.anchor.exact) {
        return Some((s, e));
    }
    let len = a.anchor.exact.chars().count();
    text.match_indices(a.anchor.exact.as_str())
        .filter(|_| len > 0)
        .map(|(byte, _)| text[..byte].chars().count())
        .min_by_key(|at| at.abs_diff(s))
        .map(|at| (at, at + len))
}

/// When the quote `exact` reaches into the front matter of `text` (a whole line of the quote is a
/// whole line of the front matter, such as `id: …` or `status: draft`) and is not words of the
/// body: the part of the quote that lies after the front matter (empty when none does). A line
/// that only holds a piece of a front matter line, or a rule on its own, is not enough. A quote like
/// this was stored when a selection was mapped onto the mirror with the wrong start, before the
/// front matter was counted; it names metadata the reader never shows, so it cannot stay there.
fn past_front<'a>(text: &str, exact: &'a str) -> Option<&'a str> {
    let (front, body) = delu_doc::markdown::front_matter(text);
    let is_fence = |l: &str| matches!(l.trim_end(), "---" | "...");
    if front.is_empty() || exact.is_empty() || body.contains(exact) {
        return None;
    }
    let mine: Vec<&str> = front
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty() && !is_fence(l))
        .collect();
    let first = exact
        .lines()
        .map(str::trim_end)
        .position(|q| mine.contains(&q))?;
    // what follows the last fence line after that, if any
    let mut after = None;
    let mut at = 0;
    for (i, line) in exact.split_inclusive('\n').enumerate() {
        at += line.len();
        if i > first && is_fence(line.trim_end_matches(['\r', '\n'])) {
            after = exact.get(at..);
        }
    }
    Some(after.map_or("", str::trim))
}

/// A hash of a text (FNV-1a), the key of [`Seen`].
fn text_hash(s: &str) -> u64 {
    // fnv() holds the 64-bit hash in a u128
    u64::try_from(fnv(s)).unwrap_or_default()
}

impl fmt::Debug for Bridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bridge")
            .field("notes", &self.ws.note_count())
            .finish_non_exhaustive()
    }
}

/// Quitting with a rename not yet settled by a sync: the deferred home is
/// written now (best-effort, one poll). A hard kill loses it instead; the
/// stale-home repair problem records the carrier at the next open.
impl Drop for Bridge {
    fn drop(&mut self) {
        self.flush_pending_changes();
        for (_, path) in self.pending_home.drain() {
            if let Ok(vp) = Self::path(&path) {
                let _ = drive(self.ws.append_home(&vp));
            }
        }
        self.flush_evidence();
    }
}

/// The owner's closed list of moments that may add Delupad's one
/// `delu-id:` line to a note: its first comment (the person's or
/// Delu's), or the person answering, keeping or dismissing a comment.
/// Nothing else. It is the only thing [`Bridge::queue_id_write`] takes,
/// so any other caller has no variant to pass and does not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdMoment {
    /// The note gets its first comment: the person's own.
    FirstComment,
    /// The note gets its first comment: Delu's first really-stored card.
    FirstDeluCard,
    /// The person answers a comment (Argue back).
    Answer,
    /// The person keeps a comment (Fair point).
    Keep,
    /// The person dismisses a comment.
    Dismiss,
}

impl Bridge {
    /// A bridge over `notes` (path, Markdown) with sidecars kept under `root` when given.
    pub(crate) fn open(
        notes: &[(String, String)],
        root: Option<std::path::PathBuf>,
        settings: ReaderSettings,
    ) -> Result<Self, BridgeError> {
        let vault = SidecarVault::new(root);
        let mut file_ids: HashMap<String, String> = HashMap::new();
        for (p, md) in notes {
            // A name the reader cannot take (a backslash, from another program) leaves out that
            // one note, not the library.
            if vault.put_note(p, md).is_err() {
                crate::logging::write("Delu left out a note whose file name it cannot use");
                continue;
            }
            if let Some(id) = Self::effective_id(md) {
                file_ids.insert(p.clone(), id);
            }
        }
        let ws = drive(Workspace::open(vault.clone(), SysClock, UlidIds))
            .ok_or(BridgeError::NotReady)??;
        // No provider until the app picks the provider the settings name (`set_client`): the
        // initial client refuses every completion, so nothing can read before that.
        let unbuilt = crate::delu_egress::build(
            &Choice {
                provider: Provider::NotConnected,
                model: String::new(),
                keyed: false,
                chatgpt: false,
                chatgpt_free: false,
                builtin_key: false,
                local_kind: None,
                local_base: None,
            },
            None,
            &crate::delu_settings::Secrets::open(),
            HoldFlag::new(),
        );
        let session = ReaderSession::new(unbuilt.client, unbuilt.model, settings);
        let mut bridge = Self {
            ws,
            session,
            vault,
            embedder_set: false,
            history: HashMap::new(),
            history_tick: 0,
            repaired: HashSet::new(),
            pending_restored: HashSet::new(),
            pending_saved: HashMap::new(),
            pending_stamp: None,
            id_writes: Vec::new(),
            file_ids,
            repair_remembered: HashMap::new(),
            repair_planned: std::collections::HashSet::new(),
            pending_home: HashMap::new(),
            reservations: vec![],
            home_by_id: HashMap::new(),
            pending_changes: HashMap::new(),
            evidence: HashMap::new(),
            evidence_dirty: false,
            open_quotes: HashMap::new(),
            gone_ids: HashSet::new(),
            gone_order: std::collections::VecDeque::new(),
            own_saves: HashSet::new(),
            quote_unique: std::cell::RefCell::new(HashMap::new()),
        };
        // Repairs are planned over the whole library off the window
        // thread (glue) and applied through `apply_repair_plan`; opening
        // shows the pre-repair state until the plan lands. Starting
        // changes no note file (Constitution, Article 7): a note whose
        // file carries no `delu-id:` takes its identity from its log's
        // recorded home, in the mirror only, until the person's own
        // action in the note writes the line.
        bridge.load_evidence();
        bridge.load_homes();
        bridge.adopt_copies();
        bridge.adopt_homes();
        bridge.strip_duplicate_carriers();
        bridge.flush_evidence();
        Ok(bridge)
    }

    /// Mirror-side splice guard, mirroring the store's: broken
    /// frontmatter or a duplicated `delu-id:` key is left alone.
    fn spliceable(text: &str) -> bool {
        !delu_md::frontmatter_broken(text) && delu_md::frontmatter_key_count(text, "delu-id") <= 1
    }

    /// Applies a repair plan computed over the whole library: mirror
    /// texts and queued splices for id assignments/strips (also for
    /// notes the capped mirror does not hold — the splice queue is the
    /// store's), appended log events for moves and re-attaches.
    pub(crate) fn apply_repair_plan(
        &mut self,
        plan: &delu_core::RepairPlan,
    ) -> Result<usize, BridgeError> {
        let mut applied = 0;
        for action in &plan.actions {
            match action {
                delu_core::RepairAction::AssignDeluId { path, id } => {
                    let p = path.as_str().to_owned();
                    // Never clobber an identity the mirror already decided
                    // in `.delu` (the person's own action minted this
                    // note's own id while a plan was in flight).
                    let decided_elsewhere = Self::path(&p)
                        .ok()
                        .and_then(|vp| self.ws.note(&vp).and_then(|n| n.id.clone()))
                        .is_some_and(|m| {
                            m.as_str() != id.as_str()
                                && !self.ws.duplicate_note_ids().iter().any(|(d, _)| d == &m)
                        });
                    if !decided_elsewhere
                        && let Ok(vp) = Self::path(&p)
                        && let Some(text) = self.ws.text(&vp).map(str::to_owned)
                        && Self::spliceable(&text)
                    {
                        drive(self.ws.set_own_id_line(&vp, Some(id)))
                            .ok_or(BridgeError::NotReady)??;
                        // The assigned identity is evidence-backed from
                        // here on: record it (and the log's telling
                        // quotes) so later syncs keep it by evidence.
                        self.refresh_quotes_for(id);
                        self.record_evidence_for(id, &p, &text);
                    }
                    self.file_ids.remove(&p);
                    // Mirror only (Article 7): the line reaches the file
                    // with the person's next own action in this note.
                    applied += 1;
                }
                delu_core::RepairAction::StripDeluId { path } => {
                    let p = path.as_str().to_owned();
                    // Only a currently-duplicated mirror id is stripped:
                    // an id the mirror decided in `.delu` meanwhile (the
                    // person's own action minted its own) stands.
                    let duplicated = Self::path(&p)
                        .ok()
                        .and_then(|vp| self.ws.note(&vp).and_then(|n| n.id.clone()))
                        .is_some_and(|m| self.ws.duplicate_note_ids().iter().any(|(d, _)| d == &m));
                    if duplicated
                        && let Ok(vp) = Self::path(&p)
                        && let Some(text) = self.ws.text(&vp).map(str::to_owned)
                        && Self::spliceable(&text)
                    {
                        drive(self.ws.set_own_id_line(&vp, None))
                            .ok_or(BridgeError::NotReady)??;
                    }
                    self.file_ids.remove(&p);
                    // Mirror only (Article 7): the app never removes a
                    // `delu-id:` line by itself; the duplicate's line
                    // stays in its file until the person's own action
                    // there gives it its own line.
                    applied += 1;
                }
                delu_core::RepairAction::RecordHome { log, path } => {
                    let _ = drive(self.ws.record_home(log, path));
                    self.home_by_id
                        .insert(log.clone(), path.as_str().to_owned());
                    applied += 1;
                }
                delu_core::RepairAction::MoveCard {
                    annotation,
                    from,
                    to,
                } => {
                    drive(self.ws.record_move(from, annotation, to))
                        .ok_or(BridgeError::NotReady)??;
                    applied += 1;
                }
                delu_core::RepairAction::Reattach { log, id, anchor } => {
                    drive(self.ws.record_reattach(log, id, anchor))
                        .ok_or(BridgeError::NotReady)??;
                    applied += 1;
                }
            }
        }
        Ok(applied)
    }

    /// A copy's log, just written in this folder by a move: its comments, home and quotes.
    pub(crate) fn take_log(&mut self, id: &str) {
        self.vault.ingest_disk_log(id);
        let id = NoteId::new(id);
        self.refresh_home(&id);
        self.refresh_quotes_for(&id);
    }

    /// The log of the note at `path` when its line's id, `line`, is also a namesake's: a move
    /// copied it under an id of its own, kept in `.delu` until the note's next comment or answer
    /// writes that line. It is the one made of `line`'s comments whose recorded home is this
    /// note.
    fn copy_log(&self, line: &str, path: &str, text: &str) -> Option<NoteId> {
        self.home_by_id
            .iter()
            .filter(|(id, home)| {
                id.as_str() != line && path_eq(path, home) && !self.gone_ids.contains(*id)
            })
            .filter_map(|(id, _)| {
                let file = VaultPath::new(format!(".delu/annotations/{id}.jsonl")).ok()?;
                let bytes = drive(delu_ports::Vault::read(&self.vault, &file))?.ok()?;
                let events = delu_annot::parse_jsonl(&String::from_utf8(bytes).ok()?).events;
                let made_of_line = events.iter().any(|e| {
                    matches!(e, delu_annot::Event::Created { annotation, .. }
                        if annotation.note_id.as_str() == line)
                });
                // With a record of what its file was, it must still be that file or hold its words.
                let still_here = !self.evidence.contains_key(id.as_str())
                    || self.strong_evidence_ok(id, path, text)
                    || self
                        .open_quotes
                        .get(id)
                        .is_some_and(|qs| qs.iter().any(|q| text.contains(q.as_str())));
                let at = events
                    .iter()
                    .filter(|e| matches!(e, delu_annot::Event::Home { .. }))
                    .map(delu_annot::Event::at)
                    .max();
                (made_of_line && still_here).then(|| (at, id.clone()))
            })
            .max_by(|a, b| (a.0, a.1.as_str()).cmp(&(b.0, b.1.as_str())))
            .map(|(_, id)| id)
    }

    /// Gives each note whose line's id has a copy of its own log that log's id, in the mirror only.
    fn adopt_copies(&mut self) {
        let notes: Vec<(VaultPath, NoteId)> = self
            .ws
            .notes()
            .filter_map(|n| Some((n.path.clone(), n.id.clone()?)))
            .collect();
        for (p, line) in notes {
            let Some(text) = self.ws.text(&p).map(str::to_owned) else {
                continue;
            };
            if Self::spliceable(&text)
                && let Some(id) = self.copy_log(line.as_str(), p.as_str(), &text)
            {
                let _ = drive(self.ws.set_own_id_line(&p, Some(&id)));
                self.record_evidence_for(&id, p.as_str(), &text);
            }
        }
    }

    /// The mirror note id of the note at `path`, if it has one.
    pub(crate) fn note_id_at(&self, path: &str) -> Option<String> {
        let vp = Self::path(path).ok()?;
        self.ws
            .note(&vp)
            .and_then(|n| n.id.clone())
            .map(|i| i.as_str().to_owned())
    }

    /// The mirror text of the note at `path`, if this bridge holds it.
    pub(crate) fn text_of(&self, path: &str) -> Option<&str> {
        let vp = Self::path(path).ok()?;
        self.ws.text(&vp)
    }

    /// Reserves the note's id in memory (minting it if it has none yet):
    /// glue feeds the reservation to the store, so a move records the id
    /// even before its line reaches the file. Appends go to this top's
    /// own log; settle is the only thing that carries them across.
    fn reserve_id_at(&mut self, path: &str) {
        let Ok(vp) = Self::path(path) else { return };
        if let Some(Ok(id)) = drive(self.ws.ensure_note_id(&vp)) {
            self.reservations
                .push((path.to_string(), id.as_str().to_owned()));
            // The mint is ours: evidence exists from this moment, so
            // syncs that arrive while the check runs keep the identity
            // (by fingerprint, then by quote at this path).
            if let Some(text) = self.ws.text(&vp).map(str::to_owned) {
                self.record_evidence_for(&id, path, &text);
            }
        }
    }

    /// Reservations made since the last drain (glue feeds them to the store).
    pub(crate) fn take_reservations(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.reservations)
    }

    /// The mirror path of the note carrying `did`, if this bridge holds it.
    pub(crate) fn path_of_id(&self, did: &str) -> Option<String> {
        self.ws
            .notes()
            .find(|n| n.id.as_ref().is_some_and(|i| i.as_str() == did))
            .map(|n| n.path.as_str().to_owned())
    }

    /// Takes `did`'s log from this vault's disk copy into memory (a settle
    /// landed events here while this bridge stood parked).
    pub(crate) fn refresh_log(&self, did: &str) {
        self.vault.ingest_disk_log(did);
    }

    /// The repair inputs this bridge already holds: every log in the
    /// vault (ours by name, full text) for off-thread planning. Note
    /// texts come from the store in glue (the mirror is capped).
    pub(crate) fn log_snapshots(&self) -> Vec<delu_core::LogSnapshot> {
        let prefix = ".delu/annotations/";
        let listed = drive(delu_ports::Vault::list(&self.vault, ".delu/annotations"))
            .and_then(Result::ok)
            .unwrap_or_default();
        let mut out = Vec::new();
        for p in listed {
            let Some(stem) = p
                .as_str()
                .strip_prefix(prefix)
                .and_then(|x| x.strip_suffix(".jsonl"))
            else {
                continue;
            };
            if !delu_md::is_safe_note_id(stem) {
                continue;
            }
            if let Some(bytes) =
                drive(delu_ports::Vault::read(&self.vault, &p)).and_then(Result::ok)
                && let Ok(text) = String::from_utf8(bytes)
            {
                let id = delu_annot::NoteId::new(stem);
                // The recorded home (loaded at open, refreshed on
                // stores) checked by evidence — no second parse of the
                // log here.
                let home_ok = self.home_by_id.get(&id).is_some_and(|home| {
                    Self::path(home).is_ok_and(|vp| {
                        self.ws
                            .text(&vp)
                            .is_some_and(|t| self.evidence_ok(&id, home, t))
                    })
                });
                let gone = self.gone_ids.contains(&id);
                out.push(delu_core::LogSnapshot {
                    id,
                    text,
                    home_ok,
                    gone,
                });
            }
        }
        out
    }

    /// Every log's (stem, content hash, has cards, has a Home event) from
    /// the vault memory: the only repair inputs that can move. No file
    /// is read.
    pub(crate) fn log_states(&self) -> Vec<(NoteId, u64, bool, bool)> {
        self.log_snapshots()
            .iter()
            .map(|l| {
                let parsed = delu_annot::parse_jsonl(&l.text);
                let anns = delu_annot::fold(&parsed.events);
                (
                    l.id.clone(),
                    delu_core::fnv1a64(l.text.as_bytes()),
                    !anns.is_empty(),
                    parsed
                        .events
                        .iter()
                        .any(|e| matches!(e, delu_annot::Event::Home { .. })),
                )
            })
            .collect()
    }

    /// Records the note's home in its log when the log has none yet
    /// (`.delu` only — never the note file): with the `delu-id:` line
    /// written only by the person's own action (Article 7), the log
    /// plus this record are the identity from the first stored
    /// annotation on, automatic cards included.
    fn ensure_home(&mut self, path: &str) {
        let Ok(vp) = Self::path(path) else { return };
        let Some(id) = self.ws.note(&vp).and_then(|n| n.id.clone()) else {
            return;
        };
        if self.home_by_id.contains_key(&id) {
            return;
        }
        let _ = drive(self.ws.append_home(&vp));
        self.refresh_home(&id);
        self.refresh_quotes_for(&id);
        self.record_evidence(path);
    }

    /// Reloads one log's recorded home from the vault memory.
    fn refresh_home(&mut self, id: &NoteId) {
        let home = self
            .log_snapshots()
            .iter()
            .find(|l| &l.id == id)
            .and_then(|l| {
                delu_annot::home_path(&delu_annot::parse_jsonl(&l.text).events).map(str::to_owned)
            });
        match home {
            Some(h) => {
                self.home_by_id.insert(id.clone(), h);
            }
            None => {
                self.home_by_id.remove(id);
            }
        }
    }

    /// The current file identity for `path` under the vault root.
    fn current_file_identity(&self, path: &str) -> Option<(u64, u64, u64)> {
        let root = self.vault.root()?;
        delu_doc::vfs::file_identity(&root.join(path))
    }

    /// Whether the file at `path` with `text` is still the note `id`'s
    /// log belongs to, by evidence: a telling quote from the log
    /// survives in the text, or the recorded file identity (device,
    /// file number, creation time) still matches this file, or the
    /// recorded text fingerprint still matches. A path alone never
    /// proves it.
    fn evidence_ok(&self, id: &NoteId, path: &str, text: &str) -> bool {
        if let Some(rec) = self.evidence.get(id.as_str()) {
            if let Some(fid) = rec.file_identity()
                && self.current_file_identity(path) == Some(fid)
            {
                return true;
            }
            if !rec.fingerprint.is_empty() && rec.fingerprint == delu_annot::text_fingerprint(text)
            {
                return true;
            }
        }
        self.quote_evidence(id, path, text)
            || self
                .file_ids
                .get(path)
                .is_some_and(|line| self.copy_log(line, path, text).as_ref() == Some(id))
    }

    /// Remembers that `id`'s note was seen gone, keeping the set bounded
    /// (the oldest identity is forgotten first).
    fn mark_gone(&mut self, id: NoteId) {
        if !self.gone_ids.insert(id.clone()) {
            return;
        }
        self.gone_order.push_back(id);
        while self.gone_order.len() > GONE_KEEP {
            if let Some(old) = self.gone_order.pop_front() {
                self.gone_ids.remove(&old);
            }
        }
    }

    /// Whether `path` is the path the log's home (or its evidence record)
    /// names.
    fn same_recorded_path(&self, id: &NoteId, path: &str) -> bool {
        self.evidence
            .get(id.as_str())
            .is_some_and(|r| path_eq(path, &r.home) || path.eq_ignore_ascii_case(&r.home))
            || self
                .home_by_id
                .get(id)
                .is_some_and(|h| path_eq(path, h) || path.eq_ignore_ascii_case(h))
    }

    /// Non-quote evidence: the same file (device, number, creation time)
    /// or the same whole normalized text.
    fn strong_evidence_ok(&self, id: &NoteId, path: &str, text: &str) -> bool {
        let Some(rec) = self.evidence.get(id.as_str()) else {
            return false;
        };
        if let Some(fid) = rec.file_identity()
            && self.current_file_identity(path) == Some(fid)
        {
            return true;
        }
        !rec.fingerprint.is_empty() && rec.fingerprint == delu_annot::text_fingerprint(text)
    }

    /// Quote evidence for identity continuity: the log's telling quote
    /// survives in `text`, at the SAME path the log's home names, and the
    /// quote is not shared boilerplate (it occurs in no other note of the
    /// library). Across paths a quote never counts — only the same file
    /// or the same whole text do (see `evidence_ok`). A log whose note was
    /// seen gone is never re-tied by a quote: only the restored note
    /// (same whole text) or the same file gets it back.
    fn quote_evidence(&self, id: &NoteId, path: &str, text: &str) -> bool {
        if self.gone_ids.contains(id) || !self.same_recorded_path(id, path) {
            return false;
        }
        let Some(qs) = self.open_quotes.get(id) else {
            return false;
        };
        qs.iter()
            .any(|q| text.contains(q.as_str()) && self.quote_unique(q, path))
    }

    /// The stricter rule for adopting a log into a note that carries it
    /// nowhere yet, when neither the file identity nor the whole text is
    /// the same: every open card's quote that can be judged must be in the
    /// text, and at least one of them, 40 characters or longer, must be
    /// unique in the library. One surviving quote is not enough: a
    /// template sentence can be all that is left of a note deleted a
    /// moment ago (its other copy deleted too), so a single quote only
    /// adopts when it is long and unique. A quote can be judged when it
    /// is telling (`delu_annot::telling_quote`): empty or trivial ones
    /// prove nothing either way. Returns false when the note was seen
    /// gone: quotes never bring it back.
    fn adoption_quote_ok(&self, id: &NoteId, path: &str, text: &str) -> bool {
        if self.gone_ids.contains(id) || !self.same_recorded_path(id, path) {
            return false;
        }
        let Some(qs) = self.open_quotes.get(id) else {
            return false;
        };
        let judged: Vec<&String> = qs.iter().filter(|q| delu_annot::telling_quote(q)).collect();
        !judged.is_empty()
            && judged.iter().all(|q| text.contains(q.as_str()))
            && judged
                .iter()
                .any(|q| q.chars().count() >= 40 && self.quote_unique(q, path))
    }

    /// Whether `q` occurs in no other note's text than `except`'s
    /// (template lines shared across the library are boilerplate and
    /// prove nothing). Cached; cleared when a sync changes a text.
    fn quote_unique(&self, q: &str, except: &str) -> bool {
        if let Some(u) = self.quote_unique.borrow().get(q) {
            return *u;
        }
        let mut hits = 0usize;
        for n in self.ws.notes() {
            if n.path.as_str() == except {
                continue;
            }
            if self.ws.text(&n.path).is_some_and(|t| t.contains(q)) {
                hits += 1;
                if hits > 0 {
                    break;
                }
            }
        }
        let unique = hits == 0;
        self.quote_unique.borrow_mut().insert(q.to_owned(), unique);
        unique
    }

    /// The one id `path`/`text` may adopt by evidence, if exactly one
    /// candidate passes: candidates are ids whose recorded home is this
    /// path, whose recorded file or fingerprint matches what is here,
    /// or whose telling quote survives in the text. A quote alone is held
    /// to [`Self::adoption_quote_ok`], never to mere survival.
    fn try_adopt(&mut self, path: &str, text: &str) -> Option<NoteId> {
        let mut candidates: std::collections::HashSet<NoteId> = std::collections::HashSet::new();
        for (id, home) in &self.home_by_id {
            if path_eq(path, home) || path.eq_ignore_ascii_case(home) {
                candidates.insert(id.clone());
            }
        }
        let fid = self.current_file_identity(path);
        let fp = delu_annot::text_fingerprint(text);
        for (id, rec) in &self.evidence {
            if (rec.file_identity().is_some() && rec.file_identity() == fid && fid.is_some())
                || (!rec.fingerprint.is_empty() && rec.fingerprint == fp)
            {
                candidates.insert(NoteId::new(id));
            }
        }
        for (id, qs) in &self.open_quotes {
            if qs.iter().any(|q| text.contains(q.as_str())) {
                candidates.insert(id.clone());
            }
        }
        // Legacy beta.2: the file's own `id:` line naming a log that
        // exists is that log's note (the pair is beta.2's writing) —
        // itself evidence, even with no telling quote or index entry.
        let mut legacy_pass: Option<NoteId> = None;
        if let Some(l) = delu_md::legacy_note_id(text) {
            let nid = NoteId::new(&l);
            let log_exists = self.evidence.contains_key(l.as_str())
                || self.home_by_id.contains_key(&nid)
                || self.open_quotes.contains_key(&nid)
                || VaultPath::new(format!(".delu/annotations/{l}.jsonl")).is_ok_and(|p| {
                    drive(delu_ports::Vault::read(&self.vault, &p))
                        .and_then(Result::ok)
                        .is_some_and(|b| !b.is_empty())
                });
            if log_exists {
                legacy_pass = Some(nid.clone());
                candidates.insert(nid);
            }
        }
        // The same file or the same whole text proves identity outright;
        // a quote only under the stricter adoption rule above (one
        // surviving template quote is not enough).
        let passing: Vec<NoteId> = candidates
            .into_iter()
            .filter(|id| {
                Some(id) == legacy_pass.as_ref()
                    || self.strong_evidence_ok(id, path, text)
                    || self.adoption_quote_ok(id, path, text)
            })
            .collect();
        let [one] = passing.as_slice() else {
            return None;
        };
        // A note that came back by its file or its whole text is no
        // longer gone: quotes may count for it again later.
        if self.strong_evidence_ok(one, path, text) {
            self.gone_ids.remove(one);
        }
        Some(one.clone())
    }

    /// Records (in memory; flushed at rest) what this id's file is now:
    /// home path, file identity, text fingerprint.
    fn record_evidence_for(&mut self, id: &NoteId, path: &str, text: &str) {
        let (dev, ino, created) = self.current_file_identity(path).unwrap_or((0, 0, 0));
        self.evidence.insert(
            id.as_str().to_owned(),
            delu_annot::EvidenceRecord {
                home: path.to_owned(),
                dev,
                ino,
                created_nanos: created,
                fingerprint: delu_annot::text_fingerprint(text),
            },
        );
        self.evidence_dirty = true;
    }

    /// Rebuilds one log's telling quotes from its current content (a
    /// store in this session may have added the first telling quote
    /// after open collected none).
    fn refresh_quotes_for(&mut self, id: &NoteId) {
        let Ok(p) = VaultPath::new(format!(".delu/annotations/{id}.jsonl")) else {
            return;
        };
        let Some(Ok(bytes)) = drive(delu_ports::Vault::read(&self.vault, &p)) else {
            return;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return;
        };
        let mut qs: Vec<String> = vec![];
        for a in delu_annot::fold(&delu_annot::parse_jsonl(&text).events) {
            if a.state == State::Open
                && delu_annot::telling_quote(&a.anchor.exact)
                && !qs.contains(&a.anchor.exact)
            {
                qs.push(a.anchor.exact);
            }
        }
        if qs.is_empty() {
            self.open_quotes.remove(id);
        } else {
            self.open_quotes.insert(id.clone(), qs);
        }
    }

    fn record_evidence(&mut self, path: &str) {
        let Ok(vp) = Self::path(path) else { return };
        let (Some(id), Some(text)) = (
            self.ws.note(&vp).and_then(|n| n.id.clone()),
            self.ws.text(&vp).map(str::to_owned),
        ) else {
            return;
        };
        self.record_evidence_for(&id, path, &text);
    }

    /// Writes the evidence index under `.delu` when it changed in
    /// memory. At rest only (drain, quit, after open adoption): never a
    /// write per save.
    pub(crate) fn flush_evidence(&mut self) {
        if !self.evidence_dirty {
            return;
        }
        self.evidence_dirty = false;
        let Some(root) = self.vault.root().map(|r| r.to_path_buf()) else {
            return;
        };
        let dir = root.join(".delu");
        let _ = delu_doc::vfs::create_dir_all(&dir);
        let text = delu_annot::render_evidence_index(&self.evidence);
        let _ = delu_doc::vfs::write_atomic(dir.join("identity.jsonl"), text.as_bytes());
    }

    /// Loads the evidence index recorded at rest (bridge open).
    fn load_evidence(&mut self) {
        let Some(root) = self.vault.root().map(|r| r.to_path_buf()) else {
            return;
        };
        if let Ok(text) = delu_doc::vfs::read_to_string(root.join(".delu/identity.jsonl")) {
            self.evidence = delu_annot::parse_evidence_index(&text);
        }
    }

    /// The identity gate for a note the mirror currently carries `id`:
    /// with no line in the file, the mirror may keep the id only while
    /// evidence still ties this file to that log. On failure the mirror
    /// id is evicted (the note starts empty; its first own action mints
    /// a new id) and `false` is returned.
    fn validate_identity(&mut self, path: &str, id: &NoteId) -> bool {
        let Ok(vp) = Self::path(path) else {
            return false;
        };
        if self.file_ids.get(path).is_some_and(|f| f == id.as_str()) {
            return true;
        }
        let text = self.ws.text(&vp).unwrap_or_default().to_owned();
        // A legacy beta.2 `id:` in the (synced) text naming this very
        // id, with no modern line: the file's own identity record; the
        // splice writes `delu-id:` beside it. (Syncs precede actions,
        // so the mirror text is this file's.)
        if delu_md::legacy_note_id(&text).as_deref() == Some(id.as_str())
            && delu_md::own_line_id(&text).is_none()
        {
            return true;
        }
        if self.evidence_ok(id, path, &text) {
            return true;
        }
        let _ = drive(self.ws.set_own_id_line(&vp, None));
        self.session.close_note(&vp);
        false
    }

    /// Gives every note without a mirror id the one id it can prove by
    /// evidence (same file, same text, or a telling quote surviving) —
    /// mirror only, the file is not touched. This is how a note the
    /// app never spliced a line into, or whose line the person removed
    /// by hand, keeps its identity across restarts: from `.delu` alone
    /// (log, home record and evidence index). A path reused by a new
    /// note proves nothing and adopts nothing.
    fn adopt_homes(&mut self) {
        let notes: Vec<(VaultPath, String)> = self
            .ws
            .notes()
            .filter_map(|n| {
                n.id.as_ref()
                    .is_none()
                    .then(|| {
                        self.ws
                            .text(&n.path)
                            .map(|t| (n.path.clone(), t.to_owned()))
                    })
                    .flatten()
            })
            .collect();
        for (p, text) in notes {
            if !Self::spliceable(&text) {
                continue;
            }
            if let Some(id) = self.try_adopt(p.as_str(), &text) {
                let _ = drive(self.ws.set_own_id_line(&p, Some(&id)));
                self.record_evidence_for(&id, p.as_str(), &text);
            }
        }
    }

    /// Loads every log's recorded home and telling quotes (bridge open).
    fn load_homes(&mut self) {
        for l in self.log_snapshots() {
            let events = delu_annot::parse_jsonl(&l.text).events;
            if let Some(h) = delu_annot::home_path(&events) {
                self.home_by_id.insert(l.id.clone(), h.to_owned());
            }
            let mut qs: Vec<String> = vec![];
            for a in delu_annot::fold(&events) {
                if a.state == State::Open
                    && delu_annot::telling_quote(&a.anchor.exact)
                    && !qs.contains(&a.anchor.exact)
                {
                    qs.push(a.anchor.exact.clone());
                }
            }
            if !qs.is_empty() {
                self.open_quotes.insert(l.id.clone(), qs);
            }
        }
    }

    /// Removes a duplicated delu-id from every carrier's mirror text:
    /// until the repair plan settles ownership, every carrier counts as
    /// a note without an id in the mirror (no card is filed under, or
    /// shown from, the shared log), and no splice is queued (Article 7:
    /// file lines are never removed by the app). Their session entries close;
    /// a run in flight for one is discarded at finish, never misfiled.
    fn strip_duplicate_carriers(&mut self) {
        for (id, paths) in self.ws.duplicate_note_ids() {
            let home = self.home_by_id.get(&id).cloned();
            for p in paths {
                // The recorded home carrier keeps its mirror id; every
                // other carrier counts as id-less until the plan.
                if let Some(h) = &home
                    && (path_eq(p.as_str(), h) || p.as_str().eq_ignore_ascii_case(h))
                {
                    continue;
                }
                // No re-anchor: an id line coming or going writes no log
                // event and marks nothing stale.
                if drive(self.ws.set_own_id_line(&p, None)).and_then(Result::ok) == Some(true) {
                    self.session.close_note(&p);
                }
            }
        }
    }

    /// The quoted words of a log's cards (for glue's changed-text
    /// recheck of remembered orphans). Empty when the log is unknown.
    pub(crate) fn orphan_quotes(&self, stem: &NoteId) -> Vec<String> {
        self.log_snapshots()
            .iter()
            .find(|l| &l.id == stem)
            .map_or_else(Vec::new, |l| {
                delu_annot::fold(&delu_annot::parse_jsonl(&l.text).events)
                    .iter()
                    .map(|a| a.anchor.exact.clone())
                    .filter(|q| !q.is_empty())
                    .collect()
            })
    }

    /// The recorded home path of `id` (from its log's Home events), if any.
    pub(crate) fn home_of(&self, id: &NoteId) -> Option<&str> {
        self.home_by_id.get(id).map(String::as_str)
    }

    /// Which log stems / duplicated ids need a plan, from index-held
    /// facts only: a log with cards no note owns or with no Home event
    /// (and not remembered at this content, not already planned this
    /// open), a delu-id two notes carry, or a lone carrier away from
    /// its recorded home (`stale_homes`, computed from the index: a
    /// rename then quit, or a rename outside the app). The
    /// owned-but-homeless case is what records the lone carrier's home
    /// once at first open, so a later copy crisis never has to infer
    /// it. Pure over its inputs so tests can count decisions.
    pub(crate) fn repair_problems(
        logs: &[(NoteId, u64, bool, bool)],
        delu_ids: &[Option<NoteId>],
        remembered: &HashMap<NoteId, u64>,
        planned: &std::collections::HashSet<NoteId>,
        stale_homes: &[NoteId],
    ) -> Vec<NoteId> {
        let mut owned: std::collections::HashSet<&NoteId> = std::collections::HashSet::new();
        let mut counts: HashMap<&NoteId, usize> = HashMap::new();
        for id in delu_ids.iter().flatten() {
            owned.insert(id);
            *counts.entry(id).or_default() += 1;
        }
        let mut out: Vec<NoteId> = Vec::new();
        for (id, n) in &counts {
            if *n > 1 {
                // Duplicates always plan, as often as they arrive: the
                // once-per-open cap is for orphan logs only.
                out.push((*id).clone());
            }
        }
        for (stem, hash, has_cards, has_home) in logs {
            // An owned log with cards but no Home plans once (the lone
            // carrier is recorded); duplicates above always plan anyway.
            if *has_cards
                && (!owned.contains(stem) || !*has_home)
                && remembered.get(stem) != Some(hash)
                && !planned.contains(stem)
                && !out.contains(stem)
            {
                out.push(stem.clone());
            }
        }
        // A lone carrier away from its recorded home plans once per
        // content (the plan records the new home; the remembered hash
        // then matches and it never plans again for the same log).
        for stem in stale_homes {
            if out.contains(stem) || planned.contains(stem) {
                continue;
            }
            if let Some((_, hash, has_cards, _)) = logs.iter().find(|(s, _, _, _)| s == stem)
                && *has_cards
                && remembered.get(stem) != Some(hash)
            {
                out.push(stem.clone());
            }
        }
        out
    }

    /// An outside change touched a note's identity: logs owned by its old
    /// or new id are fair game again.
    pub(crate) fn note_outside_identity_change(
        &mut self,
        old: Option<&NoteId>,
        new: Option<&NoteId>,
    ) {
        for id in [old, new].into_iter().flatten() {
            self.repair_remembered.remove(id);
            self.repair_planned.remove(id);
        }
    }

    /// Records the outcome of a plan pass: every problem it was asked
    /// about counts as planned this open; problems it did not solve
    /// (no adoption, cards not all moved out) are remembered by their
    /// log content until the log or an outside note change moves.
    pub(crate) fn remember_unsolved(
        &mut self,
        problems: &[NoteId],
        snapshots: &[delu_core::LogSnapshot],
        plan: &delu_core::RepairPlan,
    ) {
        for stem in problems {
            self.repair_planned.insert(stem.clone());
            let solved = plan.actions.iter().any(
                |a| matches!(a, delu_core::RepairAction::AssignDeluId { id, .. } if id == stem),
            );
            let all_moved = snapshots
                .iter()
                .find(|l| &l.id == stem)
                .is_some_and(|l| {
                    let anns = delu_annot::fold(&delu_annot::parse_jsonl(&l.text).events);
                    !anns.is_empty()
                        && anns.iter().all(|a| {
                            plan.actions.iter().any(|x| {
                                matches!(x, delu_core::RepairAction::MoveCard { annotation, from, .. } if from == stem && annotation.id == a.id)
                            })
                        })
                });
            if !solved
                && !all_moved
                && let Some(l) = snapshots.iter().find(|l| &l.id == stem)
            {
                self.repair_remembered
                    .insert(stem.clone(), delu_core::fnv1a64(l.text.as_bytes()));
            }
        }
    }

    /// Plans and applies repairs from the mirror alone (tests; the app
    /// plans over the whole library in glue).
    #[cfg(test)]
    pub(crate) fn repair_now(&mut self) -> Result<(), BridgeError> {
        let notes: Vec<delu_core::NoteSnapshot> = self
            .ws
            .notes()
            .map(|n| delu_core::NoteSnapshot {
                path: n.path.clone(),
                text: self.ws.text(&n.path).unwrap_or_default().to_owned(),
                modified: drive(delu_ports::Vault::stat(&self.vault, &n.path))
                    .and_then(Result::ok)
                    .map_or(u64::MAX, |m| m.modified_ms.max(0) as u64),
            })
            .collect();
        let logs = self.log_snapshots();
        let plan = delu_core::plan_repairs(&notes, &logs);
        self.apply_repair_plan(&plan)?;
        Ok(())
    }

    /// Queues the splice `path`'s file needs when its mirror id and the id
    /// its file carried at the last sync disagree. Called only for the
    /// moments in [`IdMoment`], the owner's closed list (Article 7):
    /// never from sync, repairs or start, and never to remove a line.
    /// `_moment` carries no behaviour of its own; it is the proof that
    /// the caller is one of the listed moments.
    fn queue_id_write(&mut self, path: &str, _moment: IdMoment) {
        let Ok(vp) = Self::path(path) else { return };
        let cur = self.ws.note(&vp).and_then(|n| n.id.clone());
        // Right before a line would be written into the file, the
        // evidence is checked once more: a mirror id the file does not
        // carry may be spliced only while this file still proves to be
        // that log's note. On failure the mirror id is evicted and
        // nothing is queued (the action itself stands under a fresh id
        // minted by its store path, never under the old log's id).
        if let Some(id) = &cur
            && !self.file_ids.get(path).is_some_and(|f| f == id.as_str())
            && !self.validate_identity(path, id)
        {
            return;
        }
        let queued = match (self.file_ids.get(path), &cur) {
            (None, Some(id)) => Some(Some(id.as_str().to_owned())),
            (Some(file), Some(id)) if file != id.as_str() => Some(Some(id.as_str().to_owned())),
            _ => None,
        };
        if let Some(q) = queued {
            match &q {
                Some(id) => {
                    self.file_ids.insert(path.to_owned(), id.clone());
                }
                None => {
                    self.file_ids.remove(path);
                }
            }
            self.id_writes.push((path.to_owned(), q));
        }
    }

    /// The id splices the real files still need, queued only for the
    /// moments in [`IdMoment`] (the owner's list): a note's first
    /// comment, the person's or Delu's, or the person answering,
    /// keeping (Fair point) or dismissing a comment: `(path, Some(id))`
    /// sets the frontmatter `delu-id:`. The app applies them through the
    /// store; each is queued once. Opening, a check that stores nothing,
    /// syncs, repairs, settle, starts, pinning, editing, removing,
    /// reopening and re-anchoring never queue (Article 7) — ownership is
    /// decided in `.delu` (log, home record, evidence) and a duplicate's
    /// line stays in its file until the person's own action there gives
    /// it its own line.
    pub(crate) fn drain_id_writes(&mut self) -> Vec<(String, Option<String>)> {
        let writes = std::mem::take(&mut self.id_writes);
        self.flush_evidence();
        writes
    }

    /// Sets what a restored pending read must match to be sent (see the field).
    pub(crate) fn set_pending_stamp(&mut self, stamp: String) {
        self.pending_stamp = Some(stamp);
    }

    /// The note id `path`'s pending sidecar is filed under.
    fn pending_id(&self, path: &str) -> Option<String> {
        let vp = Self::path(path).ok()?;
        Self::effective_id(self.ws.text(&vp)?)
    }

    fn path(p: &str) -> Result<VaultPath, BridgeError> {
        VaultPath::new(p).map_err(|_| BridgeError::Path(p.to_owned()))
    }

    /// The note's modern id in `md`: its `delu-id:` value only (the
    /// splice-tracking key). Identity reads go through `identity_of`.
    fn effective_id(md: &str) -> Option<String> {
        delu_md::own_line_id(md)
    }

    /// The identity a text carries for reading: modern `delu-id:`, else
    /// the legacy beta.2 `id:` (beta.2 libraries keep their identity
    /// this way; splicing still only ever writes `delu-id:`).
    fn identity_of(md: &str) -> Option<String> {
        delu_md::identity_note_id(md)
    }

    /// `md` with our id under `delu-id:` (the only key that is ours).
    fn with_effective_id(md: &str, id: &str) -> String {
        delu_md::frontmatter_set(md, "delu-id", id)
    }

    /// Makes the mirror's text of `path` equal `md` and tells the reader what
    /// changed. Returns false when nothing differed. The file is the truth
    /// for identity: `md`'s own `delu-id:` when it has one; the mirror
    /// entry's id when `md` has none and the entry is still live (the
    /// editor dropped the frontmatter — the entry leaves with its note
    /// on a rename or a removal, so a freed path has no entry to keep
    /// from). No adoption by text: a same-text note at a freed path is a
    /// new note. A legacy rename the bridge did not hear about (no
    /// `delu-id:` in the file yet) is recovered by the repair plan.
    pub(crate) fn sync_note(&mut self, path: &str, md: &str) -> Result<bool, BridgeError> {
        let owned = self.own_saves.remove(path);
        let vp = Self::path(path)?;
        let file_id = Self::effective_id(md);
        match &file_id {
            Some(id) => {
                self.file_ids.insert(path.to_owned(), id.clone());
            }
            None => {
                self.file_ids.remove(path);
            }
        }
        let mut evicting = false;
        let wanted = if let Some(line) = &file_id {
            match self.copy_log(line, path, md) {
                Some(copy) => {
                    self.record_evidence_for(&copy, path, md);
                    Self::with_effective_id(md, copy.as_str())
                }
                None => md.to_owned(),
            }
        } else {
            // The file carries no line. The mirror id may ride only
            // while evidence ties this file to that log (same file,
            // same text, surviving quote) — a path reused under the
            // running app evicts at once, not at restart. With no
            // mirror id, evidence may adopt one (a Finder rename seen
            // by the watcher); without evidence the note starts empty.
            match self.ws.text(&vp).and_then(Self::identity_of) {
                // The file itself carries this identity (its modern or
                // legacy beta.2 line): the strongest form, no evidence
                // question to ask.
                Some(id)
                    if owned
                        || delu_md::identity_note_id(md).as_deref() == Some(id.as_str())
                        || self.evidence_ok(&NoteId::new(&id), path, md) =>
                {
                    self.record_evidence_for(&NoteId::new(&id), path, md);
                    Self::with_effective_id(md, &id)
                }
                Some(_) => {
                    // The path now holds a different text. Not remembered as
                    // gone: a checkout away and back is no deletion, and the
                    // strict quote rule below still guards a real adoption.
                    evicting = true;
                    md.to_owned()
                }
                None => match self.try_adopt(path, md) {
                    Some(id) => {
                        self.record_evidence_for(&id, path, md);
                        Self::with_effective_id(md, id.as_str())
                    }
                    None => md.to_owned(),
                },
            }
        };
        if self.ws.text(&vp) == Some(wanted.as_str()) {
            self.session.open_note(&self.ws, &vp)?;
            self.restore_pending(path);
            if self.repaired.insert(path.to_owned()) {
                self.repair_front_quotes(path, &vp);
            }
            // Sync writes no id line to the file (Article 7): a mirror id
            // the file lacks rides in the mirror until the person's own
            // annotation action in this note splices it.
            self.flush_pending_home(path);
            // The mirror held this text already, but a sync that failed
            // after writing it still owes the session and the anchors
            // their update: land that now, and say so if it cannot.
            self.land_pending(path, &vp)?;
            return Ok(false);
        }
        let known = self.ws.text(&vp).is_some();
        let before = if known { self.seen(path, &vp) } else { None };
        drive(delu_ports::Vault::write(
            &self.vault,
            &vp,
            wanted.as_bytes(),
        ))
        .ok_or(BridgeError::NotReady)?
        .map_err(delu_core::Error::from)?;
        if evicting {
            // Drop the old entry first: external_change would otherwise
            // reanchor the old log's cards onto the new text and write
            // those events into the old log. An evicted identity's log
            // is written by no one; the new note starts with no entry.
            self.remove_note_evicted(path)?;
        }
        drive(self.ws.external_change(&vp, wanted.as_bytes())).ok_or(BridgeError::NotReady)??;
        if let Some(id) = self.ws.note(&vp).and_then(|n| n.id.clone()) {
            self.refresh_home(&id);
        }
        // A duplicated delu-id (a copy synced in): every carrier counts
        // as id-less in the mirror until the plan settles ownership.
        self.strip_duplicate_carriers();
        self.quote_unique.borrow_mut().clear();
        if evicting {
            // An evicted identity's log is written by no one: closing
            // the session entry here keeps note_changed from appending
            // a detached event (or any other) to the old log. What sync
            // remembers goes to the evidence index only.
            self.session.close_note(&vp);
        }
        if known {
            self.pending_changes.insert(
                path.to_owned(),
                PendingChange {
                    text: text_hash(&wanted),
                    before,
                    moves: Vec::new(),
                },
            );
            self.land_pending(path, &vp)?;
        } else {
            self.session.open_note(&self.ws, &vp)?;
        }
        if self.repaired.insert(path.to_owned()) {
            self.repair_front_quotes(path, &vp);
        }
        self.restore_pending(path);
        self.persist_pending(path);
        self.flush_pending_home(path);
        Ok(true)
    }

    /// The half-typed replies of the note filed under `note`, by card id:
    /// `.delu/drafts/<note id>.json`, beside its comments and never in the
    /// note. The person's words, so they stay until sent, emptied, or the card
    /// or the note is gone for good. `None` when the file is there and cannot
    /// be read, which is not the same as no drafts.
    pub(crate) fn drafts(&self, note: &str) -> Option<BTreeMap<String, String>> {
        let Some(file) = drafts_file(note) else {
            return Some(BTreeMap::new());
        };
        match self.vault.read_current(&file) {
            Some(b) => serde_json::from_slice(&b).ok(),
            None => self.vault.is_absent(&file).then(BTreeMap::new),
        }
    }

    /// Keeps `drafts` as that note's half-typed replies; an empty map removes
    /// the file. False when it could not be written (the words are still in
    /// memory, and the next save tries again).
    pub(crate) fn set_drafts(&self, note: &str, drafts: &BTreeMap<String, String>) -> bool {
        let Some(file) = drafts_file(note) else {
            return false;
        };
        if drafts.is_empty() {
            return self.vault.drop_file(&file).is_ok();
        }
        serde_json::to_vec(drafts).is_ok_and(|json| {
            matches!(
                drive(delu_ports::Vault::write(&self.vault, &file, &json)),
                Some(Ok(()))
            )
        })
    }

    /// The pending-read sidecar of `path`: `.delu/pending/<note id>.txt`, three
    /// comma-separated lines (owed block hashes, recent run starts, and the
    /// waiting-conditions fingerprint). Hashes only, never note text, never a key.
    fn pending_file(&self, path: &str) -> Option<(VaultPath, VaultPath)> {
        let vp = Self::path(path).ok()?;
        let id = Self::effective_id(self.ws.text(&vp)?)?;
        let file = VaultPath::new(format!(".delu/pending/{id}.txt")).ok()?;
        Some((vp, file))
    }

    /// Restores the note's persisted pending read once (see
    /// `ReaderSession::restore_pending`): a paragraph finished inside the
    /// gap still reads when the gap ends, even across a restart.
    fn restore_pending(&mut self, path: &str) {
        let Some(id) = self.pending_id(path) else {
            return;
        };
        if !self.pending_restored.insert(id) {
            return;
        }
        let Some((vp, file)) = self.pending_file(path) else {
            return;
        };
        let Some(Ok(bytes)) = drive(delu_ports::Vault::read(&self.vault, &file)) else {
            return;
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut lines = text.lines();
        let parse = |s: Option<&str>| -> Vec<u64> {
            s.map_or_else(Vec::new, |l| {
                l.split(',')
                    .filter_map(|p| p.trim().parse::<u64>().ok())
                    .collect()
            })
        };
        let hashes = parse(lines.next());
        let runs = parse(lines.next());
        let stamp = lines.next().unwrap_or_default().trim();
        let matches = self
            .pending_stamp
            .as_deref()
            .is_none_or(|want| want == stamp);
        if matches {
            let _ = self
                .session
                .restore_pending(&self.ws, &vp, &hashes, &runs, now_ms());
        } else {
            // The conditions it waited under moved (provider, model, mode or
            // consent): hold it like an in-session switch — the run starts
            // still count toward the library cap.
            let _ = self
                .session
                .restore_pending(&self.ws, &vp, &[], &runs, now_ms());
            let _ = self
                .session
                .hold_pending_hashes(&self.ws, &vp, &hashes, now_ms());
        }
    }

    /// Writes the note's owed reads and run starts to its sidecar when they
    /// changed, so leaving the note or closing the app loses nothing.
    /// Best-effort: a read-only vault simply keeps the session-local state.
    fn persist_pending(&mut self, path: &str) {
        let Some((vp, file)) = self.pending_file(path) else {
            return;
        };
        let Some(id) = self.pending_id(path) else {
            return;
        };
        let now = now_ms();
        let (hashes, mut runs) = self.session.pending_reads(&vp, now);
        // The library's recent starts ride along, so the hourly cap counts
        // across notes after a reopen too (merged and deduped on restore).
        runs.extend(self.session.library_run_starts(now));
        runs.sort_unstable();
        runs.dedup();
        let num = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        let stamp = self.pending_stamp.clone().unwrap_or_default();
        let content = format!("{}\n{}\n{stamp}", num(&hashes), num(&runs));
        if self.pending_saved.get(&id).is_some_and(|c| c == &content) {
            return;
        }
        // Nothing owed: absence reads as empty on restore, so leave no file
        // behind, and remove one an earlier look wrote (a read the gate has
        // since settled must not come back on a restart).
        if hashes.is_empty() && runs.is_empty() {
            let on_disk =
                drive(delu_ports::Vault::read(&self.vault, &file)).is_some_and(|r| r.is_ok());
            if on_disk {
                let _ = drive(delu_ports::Vault::remove(&self.vault, &file));
                self.pending_saved.remove(&id);
            }
            return;
        }
        self.pending_saved.insert(id, content.clone());
        let _ = drive(delu_ports::Vault::write(
            &self.vault,
            &file,
            content.as_bytes(),
        ));
    }

    /// Why the gate is skipping this note's blocks right now (status line).
    pub(crate) fn gate_skips(&self, path: &str) -> Vec<delu_ai::GateReason> {
        match Self::path(path) {
            Ok(vp) => self.session.gate_skips(&vp),
            Err(_) => Vec::new(),
        }
    }

    /// A move writes the notes the frame mapped, not a diff of the note text.
    /// The mirror sync still runs for external edits; only the mapped quotes
    /// are reattached here, with the same primitive a detached note uses.
    pub(crate) fn sync_note_with_map(
        &mut self,
        path: &str,
        md: &str,
        updates: &[(String, String, String, String)],
    ) -> Result<bool, BridgeError> {
        // The editor's own save (the only caller): identity continuity
        // is the session's, evidence is refreshed, never evicting.
        self.own_saves.insert(path.to_owned());
        let changed = match self.sync_note(path, md) {
            Ok(changed) => changed,
            Err(e) => {
                // The sync left its reader work pending: the moves ride with
                // it, so the retry lands them too.
                if let Some(p) = self.pending_changes.get_mut(path) {
                    for u in updates {
                        if !p.moves.contains(u) {
                            p.moves.push(u.clone());
                        }
                    }
                }
                return Err(e);
            }
        };
        let mut failed = None;
        for (id, quote, before, after) in updates {
            if let Err(e) =
                self.reattach(path, &AnnotationId::new(id.as_str()), quote, before, after)
            {
                // A place that could not be written stays pending, and the
                // line says changes are not saved until it lands.
                let text = Self::path(path)
                    .ok()
                    .and_then(|vp| self.ws.text(&vp))
                    .map(text_hash)
                    .unwrap_or_default();
                let p = self
                    .pending_changes
                    .entry(path.to_owned())
                    .or_insert(PendingChange {
                        text,
                        before: None,
                        moves: Vec::new(),
                    });
                let u = (id.clone(), quote.clone(), before.clone(), after.clone());
                if !p.moves.contains(&u) {
                    p.moves.push(u);
                }
                failed.get_or_insert(e);
            }
        }
        match failed {
            Some(e) => Err(e),
            None => Ok(changed),
        }
    }

    /// Lands what a sync that already wrote the mirror owes (see
    /// [`Bridge::pending_changes`]): the session's view of the text, then the
    /// anchors it restores, then the moves it carried. The entry stays, and
    /// the error returns, until every write lands; nothing here writes the
    /// note.
    fn land_pending(&mut self, path: &str, vp: &VaultPath) -> Result<(), BridgeError> {
        let Some(p) = self.pending_changes.get(path) else {
            return Ok(());
        };
        let Some(text) = self.ws.text(vp).map(str::to_owned) else {
            // No note to land on any more: nothing can be written.
            self.pending_changes.remove(path);
            return Ok(());
        };
        if p.text != text_hash(&text) {
            // The mirror moved on: the next changed sync takes the new text in.
            self.pending_changes.remove(path);
            return Ok(());
        }
        self.session.note_changed(&self.ws, vp, now_ms())?;
        if let Some(seen) = self
            .pending_changes
            .get_mut(path)
            .and_then(|p| p.before.take())
        {
            self.remember(path, seen);
        }
        if let Some(e) = self.restore_anchors(path, vp, &text) {
            return Err(e);
        }
        while let Some(m) = self
            .pending_changes
            .get_mut(path)
            .and_then(|p| (!p.moves.is_empty()).then(|| p.moves.remove(0)))
        {
            if let Err(e) =
                self.reattach_text(path, &AnnotationId::new(m.0.as_str()), &m.1, &m.2, &m.3)
            {
                if let Some(p) = self.pending_changes.get_mut(path) {
                    p.moves.insert(0, m);
                }
                return Err(e);
            }
        }
        self.pending_changes.remove(path);
        Ok(())
    }

    /// Tries every pending change once more (a note is closing, or the
    /// bridge is going): what lands leaves, what cannot stays for later.
    pub(crate) fn flush_pending_changes(&mut self) {
        let paths: Vec<String> = self.pending_changes.keys().cloned().collect();
        for path in paths {
            if let Ok(vp) = Self::path(&path) {
                let _ = self.land_pending(&path, &vp);
            }
        }
    }

    /// One-time repair of quotes stored with the front matter in them (see `past_front`): the
    /// part of the quote that lies in the body is anchored again there. Without one, the reader's
    /// own note that nobody answered is deleted; whatever the author made (a highlight, a margin
    /// note) or answered goes to the detached list: it is never deleted. A note someone dismissed,
    /// accepted or pinned is left as it is. Done once per note: a mark in the sidecar
    /// (`.delu/repairs/front-quotes/<note id>`) says it was, for good; a note with nothing
    /// annotated costs nothing.
    fn repair_front_quotes(&self, path: &str, vp: &VaultPath) {
        let Some(text) = self.ws.text(vp) else {
            return;
        };
        let (front, body) = delu_doc::markdown::front_matter(text);
        let Some(mark) = Self::effective_id(text)
            .and_then(|id| VaultPath::new(format!(".delu/repairs/front-quotes/{id}")).ok())
        else {
            return;
        };
        if front.is_empty()
            || drive(delu_ports::Vault::read(&self.vault, &mark)).is_some_and(|r| r.is_ok())
        {
            return;
        }
        let all = self.annotations(path);
        let body_at = text.chars().count() - body.chars().count();
        for a in &all {
            if !matches!(
                a.state,
                State::Open | State::Stale | State::Uncertain | State::Detached
            ) {
                continue;
            }
            let Some(rest) = past_front(text, &a.anchor.exact) else {
                continue;
            };
            let mut found = body.match_indices(rest);
            let kept = match (found.next(), found.next()) {
                // the words after the front matter, once in the body: the quote is those
                (Some((byte, _)), None) if rest.chars().count() >= 8 => {
                    let start = body_at + body[..byte].chars().count();
                    Some((start, start + rest.chars().count()))
                }
                // or twice: the first, which is where a quote that began at the top ends up
                (Some((byte, _)), Some(_))
                    if rest.chars().count() >= 8 && body.trim_start().starts_with(rest) =>
                {
                    let start = body_at + body[..byte].chars().count();
                    Some((start, start + rest.chars().count()))
                }
                _ => None,
            };
            let _ = match kept {
                Some((s, e)) => drive(self.ws.reattach_annotation(vp, &a.id, s, e)),
                None if a.kind.is_ai() && a.replies.is_empty() => {
                    drive(self.ws.delete_annotation(vp, &a.id))
                }
                None if a.state == State::Detached => continue,
                None => drive(self.ws.set_state(vp, &a.id, State::Detached)),
            };
        }
        // an unreadable sidecar (read-only vault) just means it is looked at again next time
        if !all.is_empty() {
            let _ = drive(delu_ports::Vault::write(&self.vault, &mark, b"1"));
        }
    }

    /// Keeps `seen` as the latest earlier text of `path`, forgetting the oldest past [`HISTORY`],
    /// and the least recently edited note past [`HISTORY_NOTES`].
    fn remember(&mut self, path: &str, seen: Seen) {
        self.history_tick += 1;
        if !self.history.contains_key(path) && self.history.len() >= HISTORY_NOTES {
            let oldest = self
                .history
                .iter()
                .min_by_key(|(_, h)| h.touched)
                .map(|(p, _)| p.clone());
            if let Some(p) = oldest {
                self.history.remove(&p);
            }
        }
        let h = self.history.entry(path.to_owned()).or_default();
        h.touched = self.history_tick;
        h.ring.push_back(seen);
        if h.ring.len() > HISTORY {
            h.ring.pop_front();
        }
    }

    /// Writes a rename's deferred home when a sync confirms `path` is the
    /// note's settled name: earlier renames are superseded in
    /// `pending_home` and never reach the log.
    fn flush_pending_home(&mut self, path: &str) {
        let Ok(vp) = Self::path(path) else { return };
        let Some(id) = self.ws.note(&vp).and_then(|n| n.id.clone()) else {
            return;
        };
        if self.pending_home.get(&id).map(|p| p.as_str()) != Some(path) {
            return;
        }
        self.pending_home.remove(&id);
        let _ = drive(self.ws.append_home(&vp));
        self.refresh_home(&id);
        self.record_evidence(path);
    }

    /// The note `from` is now at `to` (its title changed, and the file is named after the title).
    /// Annotations follow by the note's id; so do the anchors it had at its earlier texts.
    pub(crate) fn rename(&mut self, from: &str, to: &str) -> Result<(), BridgeError> {
        let (f, t) = (Self::path(from)?, Self::path(to)?);
        drive(self.ws.rename_note(&f, &t)).ok_or(BridgeError::NotReady)??;
        // The file is already saved under the new path (the store moved
        // it). Another rename may follow before the name is
        // final, so the new home is only marked here; a sync at this path
        // (`flush_pending_home`) writes it, once, when the name settles.
        if let Some(id) = self.ws.note(&t).and_then(|n| n.id.clone()) {
            self.home_by_id.insert(id.clone(), t.as_str().to_owned());
            self.pending_home.insert(id, t.as_str().to_owned());
            // Our own rename: identity continuity is the session's, and
            // the evidence index follows to the new path at once (the
            // Home event itself still waits for the name to settle).
            self.record_evidence(t.as_str());
        }
        self.session.rename_note(&f, &t);
        if let Some(ring) = self.history.remove(from) {
            self.history.insert(to.to_owned(), ring);
        }
        if self.repaired.remove(from) {
            self.repaired.insert(to.to_owned());
        }
        if let Some(id) = self.file_ids.remove(from) {
            self.file_ids.insert(to.to_owned(), id);
        }
        for (p, _) in &mut self.id_writes {
            if p == from {
                *p = to.to_owned();
            }
        }
        Ok(())
    }

    /// The anchors of the note's annotations at its current text (None when there are none).
    fn seen(&self, path: &str, vp: &VaultPath) -> Option<Seen> {
        let text = self.ws.text(vp)?;
        let anchors: Vec<_> = self
            .annotations(path)
            .iter()
            .filter(|a| a.state == State::Open)
            .filter_map(|a| {
                let (s, e) = on_quote(text, a)?;
                Some((a.id.clone(), s, e, a.state, text_hash(&a.anchor.exact)))
            })
            .collect();
        (!anchors.is_empty()).then(|| Seen {
            text: text_hash(text),
            anchors,
        })
    }

    /// The text just became one this note had before (an undo or a redo): every note that was
    /// open there and has since gone stale, detached or elsewhere goes back to where it sat.
    /// Also re-attaches detached notes whose quote came back. The first write
    /// that cannot land is returned: the reader keeps the work pending and
    /// tries again later, never silently dropping a comment's new place.
    fn restore_anchors(&self, path: &str, vp: &VaultPath, text: &str) -> Option<BridgeError> {
        let mut failed = None;
        if let Some(then) = self
            .history
            .get(path)
            .and_then(|h| h.ring.iter().rev().find(|s| s.text == text_hash(text)))
        {
            self.restore_from(path, vp, text, then, &mut failed);
        }
        self.reattach_by_quote(path, vp, text, &mut failed);
        failed
    }

    /// Detached notes whose quoted words are back, exactly once, in the text (an undo whose
    /// earlier state was never recorded, such as a paragraph merged into the title and split
    /// out again) go back onto them.
    fn reattach_by_quote(
        &self,
        path: &str,
        vp: &VaultPath,
        text: &str,
        failed: &mut Option<BridgeError>,
    ) {
        let lost: Vec<_> = self
            .annotations(path)
            .into_iter()
            .filter(|a| a.state == State::Detached && !a.anchor.exact.is_empty())
            // a quote that is front matter is never put back onto it
            .filter(|a| past_front(text, &a.anchor.exact).is_none())
            .collect();
        for a in lost {
            let mut at = text.match_indices(a.anchor.exact.as_str());
            let (Some((byte, _)), None) = (at.next(), at.next()) else {
                continue;
            };
            let start = text[..byte].chars().count();
            let end = start + a.anchor.exact.chars().count();
            self.write_anchor(vp, &a.id, (start, end), failed);
        }
    }

    fn restore_from(
        &self,
        path: &str,
        vp: &VaultPath,
        text: &str,
        then: &Seen,
        failed: &mut Option<BridgeError>,
    ) {
        let now = self.annotations(path);
        let moved: Vec<_> = then
            .anchors
            .iter()
            .filter(|(id, s, e, _, quote)| {
                now.iter().find(|a| &a.id == id).is_some_and(|a| {
                    (a.state != State::Open || (a.anchor.start, a.anchor.end) != (*s, *e))
                        && matches!(
                            a.state,
                            State::Open | State::Stale | State::Uncertain | State::Detached
                        )
                        && holds_hash(text, *s, *e, *quote)
                })
            })
            .map(|(id, s, e, _, _)| (id.clone(), *s, *e))
            .collect();
        for (id, s, e) in moved {
            self.write_anchor(vp, &id, (s, e), failed);
        }
    }

    /// One re-anchor write; keeps the first failure for the caller.
    fn write_anchor(
        &self,
        vp: &VaultPath,
        id: &AnnotationId,
        (start, end): (usize, usize),
        failed: &mut Option<BridgeError>,
    ) {
        let wrote = drive(self.ws.reattach_annotation(vp, id, start, end))
            .ok_or(BridgeError::NotReady)
            .and_then(|r| r.map_err(BridgeError::Core));
        if let Err(e) = wrote
            && failed.is_none()
        {
            *failed = Some(e);
        }
    }

    /// What the vault's data format epoch lets this build do: read-only means no sidecar is written.
    pub(crate) fn access(&self) -> delu_annot::Access {
        self.vault.access()
    }

    /// The mirror's blocks of `path`, as plain text.
    fn block_texts(&self, vp: &VaultPath) -> Vec<String> {
        self.ws
            .text(vp)
            .map(|t| {
                delu_md::parse(t)
                    .blocks()
                    .iter()
                    .map(|b| b.text.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The mirror index of the block whose plain text is `text`, looked up now. An edit that
    /// splits a paragraph (Enter inside it) changes the paragraph's text, so the host resolves
    /// the index before that edit reaches the mirror and leaves by index after it.
    pub(crate) fn block_index_of(&self, path: &str, text: &str) -> Option<usize> {
        let vp = Self::path(path).ok()?;
        self.block_texts(&vp).iter().position(|b| b == text.trim())
    }

    /// The caret left a paragraph: by its mirror `index` (resolved before a pending edit was
    /// synced, see [`Bridge::block_index_of`]) when the block now at that index is still the
    /// paragraph that was left — its text equals the old text, or is a prefix of it (the first
    /// half of a split). A stale index (the old paragraph was merged away, deleted, or its
    /// split undone, so the index now points at the next paragraph) falls back to matching
    /// the old text, which then finds nothing and reads nothing at once.
    pub(crate) fn leave(
        &mut self,
        path: &str,
        index: Option<usize>,
        old: Option<&str>,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        if index.is_none() && old.is_none() {
            return Ok(());
        }
        let texts = self.block_texts(&vp);
        if let (Some(i), Some(old)) = (index, old)
            && let Some(now) = texts.get(i).map(|t| t.trim())
        {
            let old = old.trim();
            if !now.is_empty() && old.starts_with(now) {
                self.session
                    .cursor_left_block(&vp, &BlockRef::Index(i), now_ms())?;
                self.persist_pending(path);
                return Ok(());
            }
        }
        let Some(old) = old else {
            return Ok(());
        };
        let Some(i) = texts.iter().position(|b| b == old.trim()) else {
            return Ok(());
        };
        self.session
            .cursor_left_block(&vp, &BlockRef::Index(i), now_ms())?;
        self.persist_pending(path);
        Ok(())
    }

    /// Where reading has reached in the synced note text (display only).
    pub(crate) fn read_frontier(&self, path: &str) -> Option<delu_reader::ReadFrontier> {
        let vp = Self::path(path).ok()?;
        self.session.read_frontier(&vp)
    }

    /// "Check me": every block of the note.
    pub(crate) fn check_me(&mut self, path: &str) -> Result<PendingRun, BridgeError> {
        self.reserve_id_at(path);
        let vp = Self::path(path)?;
        let refs: Vec<BlockRef> = (0..self.block_texts(&vp).len())
            .map(BlockRef::Index)
            .collect();
        Ok(self.session.check_me(&self.ws, &vp, &refs, now_ms())?)
    }

    /// "Check selection" / "Check from here": `windows` are the editor's blocks in order,
    /// each as (its plain text, the part to keep quotes inside of). They are matched
    /// sequentially against the mirror's blocks — the same way `cursor_left` finds its
    /// block — and only those blocks are read. No window matches: the whole note, as
    /// `check_me` does.
    pub(crate) fn check_scoped(
        &mut self,
        path: &str,
        windows: &[(String, Option<String>)],
    ) -> Result<PendingRun, BridgeError> {
        self.reserve_id_at(path);
        let vp = Self::path(path)?;
        let texts = self.block_texts(&vp);
        let mut pos = 0usize;
        let mut scoped: Vec<delu_reader::ScopeWindow> = Vec::new();
        for (text, inside) in windows {
            let needle = text.trim();
            let Some(i) = (pos..texts.len()).find(|&i| texts[i].trim() == needle) else {
                continue;
            };
            pos = i + 1;
            scoped.push(delu_reader::ScopeWindow {
                block: BlockRef::Index(i),
                inside: inside.clone(),
            });
        }
        if scoped.is_empty() {
            return self.check_me(path);
        }
        Ok(self
            .session
            .check_scoped(&self.ws, &vp, &scoped, now_ms())?)
    }

    #[cfg_attr(
        not(feature = "voice"),
        allow(
            dead_code,
            reason = "only voice filing reads a filed range; unused without it"
        )
    )]
    /// Voice filing: reads blocks first..first + count of the note (spec §9). Allowed on battery,
    /// counted in the hourly cap, spaced 90 s from the last run.
    pub(crate) fn filed(
        &mut self,
        path: &str,
        first: usize,
        count: usize,
        env: EnvState,
    ) -> Result<PendingRun, BridgeError> {
        let vp = Self::path(path)?;
        let refs: Vec<BlockRef> = (first..first + count).map(BlockRef::Index).collect();
        Ok(self.session.filed(&self.ws, &vp, &refs, now_ms(), env)?)
    }

    /// The note was explicitly saved and "Also check on manual saves" may read it now (F10):
    /// every dirty block, under the automatic gates. `None` when the setting is off, a
    /// gate holds it, or nothing changed enough.
    pub(crate) fn saved(
        &mut self,
        path: &str,
        env: EnvState,
    ) -> Result<Option<PendingRun>, BridgeError> {
        let vp = Self::path(path)?;
        let run = self.session.on_save(&self.ws, &vp, now_ms(), env)?;
        if run.is_some() {
            self.persist_pending(path);
        }
        Ok(run)
    }

    /// Runs that should start at `now`: settled paragraphs, when every gate is open.
    pub(crate) fn tick_at(&mut self, now: u64, env: EnvState) -> Vec<PendingRun> {
        let runs = self.session.tick(&self.ws, now, env);
        for run in &runs {
            let path = run.path().as_str().to_owned();
            self.persist_pending(&path);
        }
        // The look may have settled paragraphs (the gate passed them): save
        // what is still owed for every open note, so a restart does not
        // bring a settled paragraph back as a read.
        for vp in self.session.open_paths() {
            self.persist_pending(vp.as_str());
        }
        runs
    }

    /// The folders Delu skips (see [`delu_reader::ReaderSession::set_skipped_folders`]).
    pub(crate) fn set_skipped_folders(&mut self, folders: Vec<String>) {
        self.session.set_skipped_folders(folders);
    }

    /// Whether `path` is in a folder Delu skips: nothing of it is sent by itself.
    pub(crate) fn skips(&self, path: &str) -> bool {
        Self::path(path).is_ok_and(|p| self.session.skips(&p))
    }

    /// Whether `path` has a paragraph that an automatic read still has to take: after a failed
    /// read, the one that will be tried again.
    pub(crate) fn owes_read(&self, path: &str) -> bool {
        // Nothing of a skipped folder is read by itself, so nothing there is owed.
        VaultPath::new(path).is_ok_and(|vp| {
            !self.session.skips(&vp) && !self.session.pending_reads(&vp, now_ms()).0.is_empty()
        })
    }

    /// When an automatic run could next start (see `ReaderEngine::next_wake`).
    pub(crate) fn next_wake(&self, now: u64) -> Option<u64> {
        self.session.next_wake(now)
    }

    /// Runs on the model client of `built` from now on.
    pub(crate) fn set_client(&mut self, built: &Built) {
        self.session
            .set_llm(SharedLlm::clone(&built.client), built.model.clone());
    }

    /// The non-reversible fingerprint of the key or sign-in in use (never
    /// the key): what stops are matched against.
    pub(crate) fn set_key_stamp(&mut self, key: String) {
        self.session.set_key_stamp(key);
    }

    /// The stop that holds for what the next automatic call would use now.
    pub(crate) fn active_stop(&self, now: u64) -> Option<&delu_ai::Stop> {
        self.session.active_stop(now)
    }

    /// The provider's own model list: a gone stop for a model it names
    /// again ends. Returns whether one ended (the host then saves the list).
    pub(crate) fn set_listed_models(
        &mut self,
        provider: &delu_ai::ProviderKind,
        models: &[String],
    ) -> bool {
        self.session.set_listed_models(provider, models)
    }

    /// What the next automatic call would use, for matching stops.
    pub(crate) fn stop_subject(&self) -> delu_ai::StopSubject {
        self.session.stop_subject()
    }

    /// Every stop the session keeps (for saving to the preferences).
    pub(crate) fn stops(&self) -> Vec<delu_ai::Stop> {
        self.session.settings().stops.clone()
    }

    /// Nothing is read on its own until its text changes (the provider just changed).
    pub(crate) fn hold_unread(&mut self) {
        self.session.hold_unread();
    }

    /// Sends a run to the model and waits for the reply, without borrowing the bridge.
    pub(crate) fn client(&self) -> SharedLlm<Egress> {
        self.session.client()
    }

    /// Applies a model reply; new annotations come back.
    pub(crate) fn finish(
        &mut self,
        run: PendingRun,
        result: Result<CompletionResponse, LlmError>,
    ) -> Result<RunOutcome, BridgeError> {
        let now = now_ms();
        let run_path = run.path().as_str().to_owned();
        self.reserve_id_at(&run_path);
        let plan_id = NoteId::new(run.plan().note_id.as_str());
        let out = drive(self.session.finish(&mut self.ws, run, result, now))
            .ok_or(BridgeError::NotReady)??;
        // The note may have been renamed while the call was out: persist
        // pending reads under the note it landed on now.
        let landed = out
            .created()
            .first()
            .and_then(|a| self.ws.note_by_id(&a.note_id))
            .map(|n| n.path.as_str().to_owned())
            .or_else(|| {
                self.ws
                    .note_by_id(&plan_id)
                    .map(|n| n.path.as_str().to_owned())
            })
            .unwrap_or(run_path);
        self.persist_pending(&landed);
        self.ensure_home(&landed);
        // A card that is really shown and stored may add the line too
        // (the owner's rule: the line is written when a note gets its
        // first comment, the person's or Delu's) — through the same
        // queue and evidence gate as an own action, at most one write,
        // and only when this finish actually stored a card. A check
        // that finds nothing queues nothing.
        if !out.created().is_empty() {
            self.record_evidence(&landed);
            self.queue_id_write(&landed, IdMoment::FirstDeluCard);
        }
        if let Some(id) = self
            .ws
            .note_by_id(&plan_id)
            .and_then(|n| n.id.clone())
            .or_else(|| out.created().first().map(|a| a.note_id.clone()))
        {
            self.refresh_home(&id);
        }
        Ok(out)
    }

    /// Shows one card of a reply that is still arriving. Returns how many notes it made (0 when
    /// the card did not pass the checks: it is dropped without a word).
    pub(crate) fn finish_card(
        &mut self,
        run: &PendingRun,
        card: &str,
    ) -> Result<usize, BridgeError> {
        let now = now_ms();
        let made = drive(self.session.finish_card(&mut self.ws, run, card, now))
            .ok_or(BridgeError::NotReady)??;
        if let Some(path) = made
            .first()
            .and_then(|a| self.ws.note_by_id(&a.note_id))
            .map(|n| n.path.as_str().to_owned())
        {
            self.ensure_home(&path);
            self.record_evidence(&path);
            self.queue_id_write(&path, IdMoment::FirstDeluCard);
        }
        Ok(made.len())
    }

    /// What the sidecar's appends did so far, for tests outside this module.
    #[cfg(test)]
    pub(crate) fn work_counts(&self) -> super::vault::WorkCounts {
        self.vault.work_counts()
    }

    /// The note's current annotations.
    pub(crate) fn annotations(&self, path: &str) -> Vec<Annotation> {
        Self::path(path)
            .ok()
            .and_then(|vp| drive(self.ws.annotations(&vp)))
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    /// The contradiction annotations of the notes that have any, with the note ids they name, for the
    /// graph's tensions. Only notes with an id (annotated ones) are read.
    pub(crate) fn contradictions(
        &self,
    ) -> (
        Vec<Annotation>,
        std::collections::HashMap<String, delu_graph::NoteKey>,
    ) {
        let mut keys = std::collections::HashMap::new();
        let mut out = Vec::new();
        for n in self.ws.notes() {
            let Some(id) = &n.id else { continue };
            if let Ok(k) = delu_graph::NoteKey::new(n.path.as_str()) {
                keys.insert(id.as_str().to_owned(), k);
            }
            if let Some(Ok(list)) = drive(self.ws.annotations(&n.path)) {
                out.extend(
                    list.into_iter()
                        .filter(|a| a.kind == delu_annot::Kind::Contradiction),
                );
            }
        }
        (out, keys)
    }

    /// Puts away the margin notes that say the notes at `a` and `b` disagree, as a pick on their
    /// card does: no feedback to the model and no id line in any note. Returns what each was,
    /// for [`Self::restore_states`].
    pub(crate) fn dismiss_between(
        &mut self,
        a: &str,
        b: &str,
    ) -> Vec<(String, AnnotationId, State)> {
        let mut found = Vec::new();
        for (own, other) in [(a, b), (b, a)] {
            let Ok(vp) = Self::path(own) else { continue };
            let Some(Ok(list)) = drive(self.ws.annotations(&vp)) else {
                continue;
            };
            for ann in list {
                let names_other = ann
                    .sources
                    .first()
                    .and_then(|s| self.note_path(&s.note_id))
                    .is_some_and(|p| p == other);
                if ann.kind == delu_annot::Kind::Contradiction
                    && ann.state != State::Dismissed
                    && names_other
                    && drive(self.ws.set_state(&vp, &ann.id, State::Dismissed))
                        .is_some_and(|r| r.is_ok())
                {
                    found.push((own.to_owned(), ann.id, ann.state));
                }
            }
        }
        found
    }

    /// Gives margin notes back the state each had.
    pub(crate) fn restore_states(&mut self, was: &[(String, AnnotationId, State)]) {
        for (path, id, state) in was {
            if let Ok(vp) = Self::path(path) {
                drive(self.ws.set_state(&vp, id, *state));
            }
        }
    }

    /// The note a source id names: by frontmatter id, or — for a note that
    /// has none yet, whose earlier blocks are keyed by path — by that path.
    fn source_note(&self, id: &delu_annot::NoteId) -> Option<&delu_core::NoteMeta> {
        self.ws.note_by_id(id).or_else(|| {
            VaultPath::new(id.as_str())
                .ok()
                .and_then(|p| self.ws.note(&p))
        })
    }

    /// The title of a note and its date ("14 Mar", from the frontmatter `created`), from its id.
    pub(crate) fn note_title(&self, id: &delu_annot::NoteId) -> Option<(String, Option<String>)> {
        let n = self.source_note(id)?;
        Some((n.title.clone(), self.created_short(n.path.as_str())))
    }

    /// The text of a note by its library path (the mirror's copy).
    pub(crate) fn note_text(&self, path: &str) -> Option<String> {
        let vp = Self::path(path).ok()?;
        self.ws.text(&vp).map(str::to_owned)
    }

    /// A note's date ("14 Mar", from the frontmatter `created`), from its library path. The one source of a
    /// note's date: the margin cards and the Tensions and Proposed wells all ask here.
    pub(crate) fn created_short(&self, path: &str) -> Option<String> {
        let vp = Self::path(path).ok()?;
        self.ws
            .text(&vp)
            .and_then(|t| delu_md::frontmatter_get(t, "created"))
            .and_then(|d| super::state::short_date(&d))
    }

    /// The mirror path of the note with this id (an earlier note a contradiction quotes).
    pub(crate) fn note_path(&self, id: &delu_annot::NoteId) -> Option<String> {
        self.source_note(id).map(|n| n.path.to_string())
    }

    /// Fair point, Dismiss, Pin or Keep here.
    pub(crate) fn act(
        &mut self,
        path: &str,
        id: &AnnotationId,
        action: Action,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        let now = now_ms();
        let r = match action {
            Action::Accept => drive(self.session.accept(&self.ws, &vp, id, now)),
            Action::Dismiss => drive(self.session.dismiss(&self.ws, &vp, id, now)),
            Action::Pin => drive(self.session.pin(&self.ws, &vp, id, now)),
            Action::Unpin => drive(self.session.unpin(&self.ws, &vp, id)),
            Action::KeepHere => drive(self.session.keep_here(&self.ws, &vp, id)),
        };
        r.ok_or(BridgeError::NotReady)??;
        // The owner's list: a keep or a dismiss is a comment moment; a
        // pin, an unpin and keep-here (a re-anchor of a doubtful one) are not.
        let moment = match action {
            Action::Accept => Some(IdMoment::Keep),
            Action::Dismiss => Some(IdMoment::Dismiss),
            Action::Pin | Action::Unpin | Action::KeepHere => None,
        };
        self.ensure_home(path);
        if let Some(moment) = moment {
            self.queue_id_write(path, moment);
        }
        Ok(())
    }

    /// The mirror's text of `path` and where `selected` sits in it (char offsets); see `own::md_range`.
    fn mirror_range(
        &self,
        vp: &VaultPath,
        selected: &str,
        before: &str,
        after: &str,
    ) -> Result<(usize, usize), BridgeError> {
        let text = self
            .ws
            .text(vp)
            .ok_or_else(|| BridgeError::Path(vp.to_string()))?;
        super::own::md_range(text, selected, before, after).ok_or(BridgeError::NotFound)
    }

    /// The author highlights (`Kind::Highlight`) or notes (`Kind::Comment`) a span. `selected` is
    /// the span's plain text, `before` and `after` the rest of its block. `body` is the author's own words.
    pub(crate) fn annotate_user(
        &mut self,
        path: &str,
        kind: Kind,
        selected: &str,
        before: &str,
        after: &str,
        body: &str,
    ) -> Result<AnnotationId, BridgeError> {
        let vp = Self::path(path)?;
        // Before anything is stored under the mirror id, evidence must
        // still tie this file to that log (a reused path evicts here, so
        // the comment mints a new id instead of landing in the old log).
        if let Some(id) = self.ws.note(&vp).and_then(|n| n.id.clone()) {
            self.validate_identity(path, &id);
        }
        self.reserve_id_at(path);
        let (start, end) = self.mirror_range(&vp, selected, before, after)?;
        let mut new = delu_core::NewAnnotation::new(kind, delu_annot::Author::User, start, end);
        new.body = body.to_owned();
        let context = |s: &str, from_end: bool| {
            if from_end {
                s.chars()
                    .rev()
                    .take(32)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>()
            } else {
                s.chars().take(32).collect()
            }
        };
        new.quote = Some((
            selected.to_owned(),
            context(before, true),
            context(after, false),
        ));
        let made = drive(self.ws.add_annotation(&vp, new)).ok_or(BridgeError::NotReady)??;
        self.ensure_home(path);
        self.queue_id_write(path, IdMoment::FirstComment);
        if let Some(id) = self.ws.note(&vp).and_then(|n| n.id.clone()) {
            self.refresh_home(&id);
        }
        Ok(made)
    }

    /// Whether a comment on `selected` could be anchored in the note's mirror; the same test
    /// [`Self::annotate_user`] makes, with nothing written.
    pub(crate) fn check_anchor(
        &self,
        path: &str,
        selected: &str,
        before: &str,
        after: &str,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        self.mirror_range(&vp, selected, before, after).map(drop)
    }

    /// Deletes an annotation of the author's choosing (a highlight, a note, a detached one).
    pub(crate) fn remove(&mut self, path: &str, id: &AnnotationId) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        drive(self.ws.delete_annotation(&vp, id)).ok_or(BridgeError::NotReady)??;
        self.ensure_home(path);
        Ok(())
    }

    /// Rewrites the body of the author's own note.
    pub(crate) fn edit(
        &mut self,
        path: &str,
        id: &AnnotationId,
        body: &str,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        drive(self.ws.edit_annotation(&vp, id, body)).ok_or(BridgeError::NotReady)??;
        self.ensure_home(path);
        Ok(())
    }

    /// Moves a (detached) annotation onto a newly selected span.
    pub(crate) fn reattach(
        &mut self,
        path: &str,
        id: &AnnotationId,
        selected: &str,
        before: &str,
        after: &str,
    ) -> Result<(), BridgeError> {
        self.reattach_text(path, id, selected, before, after)?;
        self.ensure_home(path);
        Ok(())
    }

    /// [`reattach`]'s sidecar half: moves the annotation to the mapped range and
    /// nothing else. A retried sync lands its pending moves with this, so it
    /// never writes the note's id line (Article 7).
    fn reattach_text(
        &mut self,
        path: &str,
        id: &AnnotationId,
        selected: &str,
        before: &str,
        after: &str,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        let (start, end) = self.mirror_range(&vp, selected, before, after)?;
        drive(self.ws.reattach_annotation(&vp, id, start, end)).ok_or(BridgeError::NotReady)??;
        self.ensure_home(path);
        Ok(())
    }

    /// Takes in what another window wrote to this note's comments.
    pub(crate) fn take_in_comments(&mut self, path: &str) {
        if let Some(id) = self.note_id_at(path) {
            self.vault.merge_disk_log(id.as_str());
        }
    }

    /// Hides a deleted comment (`Dismissed`) while its Undo is on offer, and puts a taken-back
    /// comment in the state it had. No `delu-id` line: neither is one of the owner's moments.
    pub(crate) fn set_state(
        &mut self,
        path: &str,
        id: &AnnotationId,
        state: State,
    ) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        drive(self.ws.set_state(&vp, id, state)).ok_or(BridgeError::NotReady)??;
        self.ensure_home(path);
        Ok(())
    }

    /// Puts a hidden comment back: the state it had, or for one that follows the text the state
    /// the text gives it now, "text changed" when its paragraph changed while it was away.
    pub(crate) fn restore(
        &mut self,
        path: &str,
        id: &AnnotationId,
        was: State,
    ) -> Result<(), BridgeError> {
        // "not sure where" is the person's to settle (Keep here), so it comes back as it was
        let now = (was != State::Uncertain)
            .then(|| self.note_text(path))
            .flatten()
            .and_then(|text| {
                let mut a = self.annotations(path).into_iter().find(|a| &a.id == id)?;
                a.state = was;
                Some(delu_annot::state_on(&a, &text))
            });
        self.set_state(path, id, now.unwrap_or(was))
    }

    /// Takes a dismissal back, as the tests of the bridge do it.
    #[cfg(test)]
    pub(crate) fn reopen(&mut self, path: &str, id: &AnnotationId) -> Result<(), BridgeError> {
        self.set_state(path, id, State::Open)
    }

    /// Argue back, first half: stores the author's reply and builds the model request.
    pub(crate) fn start_reply(
        &mut self,
        path: &str,
        id: &AnnotationId,
        body: &str,
    ) -> Result<delu_reader::PendingReply, BridgeError> {
        let vp = Self::path(path)?;
        let now = now_ms();
        let pending = drive(self.session.start_reply(&self.ws, &vp, id, body, now))
            .ok_or(BridgeError::NotReady)??;
        // The person's own words in this note: the line may follow now.
        self.ensure_home(path);
        self.queue_id_write(path, IdMoment::Answer);
        Ok(pending)
    }

    /// Argue back, second half: stores the model's answer.
    pub(crate) fn finish_reply(
        &self,
        pending: delu_reader::PendingReply,
        result: Result<CompletionResponse, LlmError>,
    ) -> Result<ReplyOutcome, BridgeError> {
        Ok(drive(ReaderSession::<Egress>::finish_reply(
            &self.ws, pending, result,
        ))
        .ok_or(BridgeError::NotReady)??)
    }

    /// Puts the decision gate (or, with `None`, the heuristics) in front of every run.
    pub(crate) fn set_gate(&mut self, gate: Option<std::sync::Arc<dyn delu_ai::Gate>>) {
        self.session.set_gate(gate);
    }

    /// Sets the local model's known context cap (tokens), if the server reports one.
    pub(crate) fn set_local_context_cap(&mut self, cap: Option<u32>) {
        self.session.set_local_context_cap(cap);
    }

    /// Settled paragraphs of `path` the decision model has not been asked about.
    pub(crate) fn remote_blocks(&self, path: &str, now: u64) -> Vec<delu_ai::BlockText> {
        Self::path(path)
            .map(|vp| self.session.blocks_for_remote(&vp, now))
            .unwrap_or_default()
    }

    /// Records the decision model's answer for a paragraph.
    pub(crate) fn record_remote(
        &mut self,
        path: &str,
        block: &delu_ai::BlockId,
        hash: u64,
        signals: delu_ai::RemoteSignals,
    ) {
        if let Ok(vp) = Self::path(path) {
            self.session.record_remote(&vp, block, hash, signals);
        }
    }

    /// When the reader reads by itself.
    pub(crate) fn mode(&self) -> delu_ai::Mode {
        self.session.settings().mode
    }

    /// A note that is gone from its path leaves the reader's index (its annotation log stays).
    pub(crate) fn remove_note(&mut self, path: &str) -> Result<(), BridgeError> {
        self.remove_note_inner(path, true)
    }

    /// [`Self::remove_note`], and the mirror's copy of the file's text with it, so that the note
    /// that now has this name can be renamed onto it.
    pub(crate) fn release_path(&mut self, path: &str) -> Result<(), BridgeError> {
        self.remove_note(path)?;
        // Nothing to remove is fine: the name is free.
        let _ = drive(delu_ports::Vault::remove(&self.vault, &Self::path(path)?));
        Ok(())
    }

    /// `remove_note` for a sync that evicted an identity because the path now
    /// holds a different text: that is an edit, not a deletion, so a later
    /// restore may still prove itself by its quotes (`seen_gone` false).
    fn remove_note_evicted(&mut self, path: &str) -> Result<(), BridgeError> {
        self.remove_note_inner(path, false)
    }

    fn remove_note_inner(&mut self, path: &str, seen_gone: bool) -> Result<(), BridgeError> {
        let vp = Self::path(path)?;
        // The note's pending-read sidecar goes with it (ids and hashes only,
        // never text, so a leftover would be inert; deleting keeps the
        // folder honest and stops a recreated note inheriting stale hashes).
        // Unless the id now lives at another path — a rename the watcher
        // reported as a remove plus a create: the sidecar is that note's.
        let id = self.pending_id(path);
        let id_elsewhere = id.as_ref().is_some_and(|s| {
            self.ws
                .note_by_id(&NoteId::new(s))
                .is_some_and(|n| n.path != vp)
        });
        if !id_elsewhere {
            if let Some((_, file)) = self.pending_file(path) {
                let _ = drive(delu_ports::Vault::remove(&self.vault, &file));
            }
            if let Some(id) = &id {
                self.pending_saved.remove(id);
                self.pending_restored.remove(id);
            }
        }
        if let Some(id) = &id {
            self.pending_home.remove(&NoteId::new(id));
        }
        // Whose log this path held is now a fact of the past: a quote
        // must never adopt it onto a later note at this path (only the
        // restored note, same whole text, or the same file gets it back).
        if seen_gone && let Some(id) = self.ws.text(&vp).and_then(Self::identity_of) {
            self.mark_gone(NoteId::new(id));
        }
        self.ws.external_remove(&vp);
        self.session.close_note(&vp);
        self.history.remove(path);
        self.repaired.remove(path);
        self.file_ids.remove(path);
        self.id_writes.retain(|(p, _)| p != path);
        Ok(())
    }

    /// Earlier-note search by meaning (`Some`) or by keywords (`None`).
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the desktop sync sets the reader embedder"
        )
    )]
    pub(crate) fn set_embedder(&mut self, embedder: Option<Arc<dyn delu_embed::Embedder>>) {
        self.embedder_set = embedder.is_some();
        self.session.set_embedder(embedder);
    }

    /// True while an embedder is set. Does not load a lazy model.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the desktop sync asks whether the reader holds an embedder"
        )
    )]
    pub(crate) fn uses_embeddings(&self) -> bool {
        self.embedder_set
    }

    /// Runs the session with new settings (the Delu page changed).
    pub(crate) fn apply_settings(&mut self, settings: ReaderSettings) {
        self.session.set_settings(settings);
    }

    /// "Fewer like this": turns `kind` off in the reader's settings.
    pub(crate) fn disable_kind(&mut self, kind: Kind) {
        let Some(k) = delu_kind(kind) else { return };
        let mut s = self.session.settings().clone();
        s.enabled_kinds.retain(|e| *e != k);
        self.session.set_settings(s);
    }

    /// True once `kind` has been dismissed twice.
    pub(crate) fn suggest_fewer(&self, kind: Kind) -> bool {
        delu_kind(kind).is_some_and(|k| self.session.suggest_fewer(k))
    }
}

pub(crate) fn delu_kind(k: Kind) -> Option<delu_ai::Kind> {
    Some(match k {
        Kind::Counterpoint => delu_ai::Kind::Counterpoint,
        Kind::Steelman => delu_ai::Kind::Steelman,
        Kind::Fallacy => delu_ai::Kind::Fallacy,
        Kind::Assumption => delu_ai::Kind::Assumption,
        Kind::Contradiction => delu_ai::Kind::Contradiction,
        Kind::Question => delu_ai::Kind::Question,
        Kind::EvidenceGap => delu_ai::Kind::EvidenceGap,
        Kind::Ambiguity => delu_ai::Kind::Ambiguity,
        _ => return None,
    })
}

/// What the author does with a note, besides replying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Fair point.
    Accept,
    /// Dismiss.
    Dismiss,
    /// Pin.
    Pin,
    /// Unpin: the pin is a toggle (QA 55).
    Unpin,
    /// Keep here: confirm a doubtful anchor.
    KeepHere,
}

impl Action {
    /// Parses the debug API's action names.
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "debug-api")),
        expect(
            dead_code,
            reason = "debug-api: only the browser's debug API parses action names"
        )
    )]
    #[cfg_attr(
        not(any(test, target_family = "wasm")),
        expect(
            dead_code,
            reason = "web-only: the browser's debug API parses action names"
        )
    )]
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "accept" | "fair" | "fair_point" => Some(Self::Accept),
            "dismiss" => Some(Self::Dismiss),
            "pin" => Some(Self::Pin),
            "unpin" => Some(Self::Unpin),
            "keep_here" | "keep" => Some(Self::KeepHere),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESSAY: &str = "# Cars\n\nEveryone hates parking and nobody has ever shown otherwise in any town, so the matter is settled for good and the argument is over now.\n";

    fn bridge() -> Bridge {
        with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        )
    }

    /// The heuristic stand-in behind the bridge's egress: `Bridge::open` builds the refusing
    /// no-provider client (app builds have no stand-in), so tests put the mock behind it.
    fn with_mock(mut b: Bridge) -> Bridge {
        let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(delu_ai::MockLlm::new());
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let built = crate::delu_egress::Built {
            client: SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Anthropic,
                model: "mock".into(),
            },
            test_double: true,
            refusal: None,
            hold: HoldFlag::new(),
        };
        b.set_client(&built);
        b
    }

    /// A file whose name Delu cannot take (a backslash, from another program) is left out;
    /// the other notes still open.
    #[test]
    fn one_oddly_named_file_leaves_the_other_notes_readable() {
        let b = Bridge::open(
            &[
                ("a\\b.md".into(), ESSAY.into()),
                ("Cars.md".into(), ESSAY.into()),
            ],
            None,
            ReaderSettings::default(),
        )
        .expect("the library opens");
        assert!(b.note_text("Cars.md").is_some());
    }

    #[test]
    fn check_me_creates_annotations_and_sidecar() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        let out = b.finish(run, result).unwrap();
        assert!(!out.created().is_empty());
        let notes = b.annotations("Cars.md");
        assert_eq!(notes.len(), out.created().len());
        assert!(notes[0].anchor.exact.contains("Everyone"));
        assert!(b.vault.put_note("x.md", "x").is_ok());
        let sidecars: Vec<_> = drive(delu_ports::Vault::list(&b.vault, ".delu"))
            .unwrap()
            .unwrap();
        assert_eq!(sidecars.len(), 1);
    }

    /// A09-09: the anchor history forgets the least recently edited note past its cap, keeps no
    /// quote text, and keeps each note's ring bounded.
    #[test]
    fn the_anchor_history_is_bounded_and_holds_no_text() {
        let mut b = bridge();
        let seen = |n: u64| Seen {
            text: n,
            anchors: vec![(
                AnnotationId::new("a"),
                0,
                5,
                State::Open,
                text_hash("Hello"),
            )],
        };
        for i in 0..(HISTORY_NOTES + 10) {
            b.remember(&format!("n{i}.md"), seen(i as u64));
        }
        assert_eq!(b.history.len(), HISTORY_NOTES);
        assert!(
            !b.history.contains_key("n0.md"),
            "the oldest note is forgotten"
        );
        assert!(
            b.history
                .contains_key(&format!("n{}.md", HISTORY_NOTES + 9))
        );
        for i in 0..(HISTORY + 5) {
            b.remember("busy.md", seen(i as u64));
        }
        assert_eq!(b.history["busy.md"].ring.len(), HISTORY);
        assert!(holds_hash("Hello world", 0, 5, text_hash("Hello")));
        assert!(!holds_hash("Hello world", 6, 11, text_hash("Hello")));
        assert!(!holds_hash("Hi", 0, 5, text_hash("Hello")));
    }

    /// The text hash behind the anchor history is FNV-1a 64. The known vectors pin the
    /// algorithm against a silent change (a changed hash would orphan every saved anchor).
    #[test]
    fn the_id_hash_is_fnv1a_64() {
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn the_note_text_is_never_changed_by_the_reader() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let text =
            b.ws.text(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .to_owned();
        assert!(text.contains(ESSAY.trim_start_matches("# Cars\n\n").trim_end()));
        // only an id was added to the mirror's frontmatter
        assert_eq!(
            text.replace(
                &format!(
                    "---\ndelu-id: {}\n---\n",
                    delu_md::frontmatter_get(&text, "delu-id").unwrap()
                ),
                ""
            ),
            ESSAY
        );
    }

    #[test]
    fn sync_keeps_the_note_id_and_reports_change() {
        let mut b = bridge();
        // Mint the id the way a stored card does; the file carries it from
        // then on, and syncing that text keeps it.
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let id = delu_md::frontmatter_get(
            b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
            "delu-id",
        )
        .unwrap();
        let with_id_text = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        assert!(!b.sync_note("Cars.md", &with_id_text).unwrap());
        // The same text without its id line (the editor dropped the
        // frontmatter) keeps the id too.
        assert!(!b.sync_note("Cars.md", ESSAY).unwrap());
        assert!(
            b.sync_note("Cars.md", &format!("{with_id_text}\nMore.\n"))
                .unwrap()
        );
        let t = b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap();
        assert_eq!(delu_md::frontmatter_get(t, "delu-id").unwrap(), id);
    }

    /// The leak (beta.3): a blank note is born at `Untitled.md`, gets a card there, and is
    /// renamed when its title is typed. The next blank note is born at `Untitled.md` again:
    /// it must inherit nothing from the renamed note.
    #[test]
    fn a_note_made_at_a_freed_untitled_path_inherits_no_card() {
        let mut b = with_mock(
            Bridge::open(
                &[("Untitled.md".into(), ESSAY.into())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Untitled.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        assert!(!b.annotations("Untitled.md").is_empty());
        // The title is typed: the file is renamed and the editor syncs it there.
        b.rename("Untitled.md", "Inbox cmd title.md").unwrap();
        b.sync_note("Inbox cmd title.md", ESSAY).unwrap();
        assert_eq!(
            b.annotations("Inbox cmd title.md").len(),
            1,
            "the card follows its note through the rename"
        );
        // A new blank note takes the freed path, with other words in it.
        b.sync_note(
            "Untitled.md",
            "# Graph cmd title\n\nTrams should run on their own lanes in every town, so the matter is settled for good.\n",
        )
        .unwrap();
        assert!(
            b.annotations("Untitled.md").is_empty(),
            "a new note at a freed path inherits no card: {:?}",
            b.annotations("Untitled.md")
                .iter()
                .map(|a| a.anchor.exact.clone())
                .collect::<Vec<_>>()
        );
    }

    /// The card followed the rename only in memory (its id came from the transient
    /// `Untitled.md` path): after a reopen the note is at its titled path, and its
    /// card must still be found.
    #[test]
    fn a_renamed_notes_card_is_found_again_after_a_reopen() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        {
            let mut b = with_mock(
                Bridge::open(
                    &[("Untitled.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Untitled.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            b.rename("Untitled.md", "Inbox cmd title.md").unwrap();
            b.sync_note("Inbox cmd title.md", ESSAY).unwrap();
            assert_eq!(b.annotations("Inbox cmd title.md").len(), 1);
        }
        let mut b = with_mock(
            Bridge::open(
                &[("Inbox cmd title.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note("Inbox cmd title.md", ESSAY).unwrap();
        assert_eq!(
            b.annotations("Inbox cmd title.md").len(),
            1,
            "the card is found again after a reopen"
        );
    }

    /// A check that finishes after its note was renamed lands on the
    /// renamed note; the old path holds nothing.
    #[test]
    fn a_check_finishing_after_a_rename_lands_on_the_renamed_note() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.rename("Cars.md", "Autos.md").unwrap();
        b.sync_note("Autos.md", ESSAY).unwrap();
        let out = b.finish(run, result).unwrap();
        assert!(!out.created().is_empty(), "the card lands somewhere");
        assert_eq!(b.annotations("Autos.md").len(), out.created().len());
        assert!(b.annotations("Cars.md").is_empty());
        // The first stored card queues the line — for the renamed path,
        // never the old one.
        let writes = b.drain_id_writes();
        assert!(
            writes.iter().any(|(p, id)| p == "Autos.md" && id.is_some()),
            "{writes:?}"
        );
        assert!(
            writes.iter().all(|(p, _)| p == "Autos.md"),
            "nothing is queued for the old path: {writes:?}"
        );
    }

    /// The reviewer's sequence: the check starts, the title is typed (the
    /// note is renamed), a new note is made at the freed path, and only
    /// then does the check finish. The card belongs to the note it was
    /// started on — by run identity, never by the freed path — with a
    /// different text there, and with the same text there.
    #[test]
    fn a_check_finishing_after_rename_and_recreate_lands_on_the_renamed_note() {
        for same_text in [false, true] {
            let mut b = bridge();
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.rename("Cars.md", "Autos.md").unwrap();
            b.sync_note("Autos.md", ESSAY).unwrap();
            let recreated = if same_text {
                ESSAY
            } else {
                "# Fresh\n\nBrand new words about trams, in a note of their own, saying nothing the old one said.\n"
            };
            b.sync_note("Cars.md", recreated).unwrap();
            let out = b.finish(run, result).unwrap();
            assert!(!out.created().is_empty(), "same_text={same_text}");
            assert_eq!(
                b.annotations("Autos.md").len(),
                out.created().len(),
                "lands on the renamed note (same_text={same_text})"
            );
            assert!(
                b.annotations("Cars.md").is_empty(),
                "never on the recreated note (same_text={same_text})"
            );
        }
    }

    /// A check whose note was deleted while it ran is dropped: nothing is
    /// stored, and a new note at the freed path starts clean.
    #[test]
    fn a_check_finishing_after_a_delete_writes_nothing() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.remove_note("Cars.md").unwrap();
        let out = b.finish(run, result).unwrap();
        assert!(out.created().is_empty());
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        assert!(
            b.annotations("Cars.md").is_empty(),
            "no late write brings the old note's card back"
        );
    }

    /// Two files carrying one frontmatter id (a Finder copy): opening the
    /// library repairs them — the holder of the quoted text keeps the id,
    /// the copy's id line is queued for removal, and each shows only its
    /// own annotations.
    #[test]
    fn opening_repairs_two_files_with_one_id() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let id = {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            delu_md::frontmatter_get(
                b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
                "delu-id",
            )
            .unwrap()
        };
        // A Finder copy of the note, edited away from the card's quote,
        // carrying the same frontmatter id.
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        let away = held.replace("Everyone hates parking", "Nobody here says anything");
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), held.clone()),
                    ("Cars copy.md".into(), away.clone()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        // The recorded home carrier keeps its mirror id (and card) at
        // open; the copy counts as id-less until the plan.
        assert!(b.ws.duplicate_note_ids().is_empty(), "stripped at open");
        assert_eq!(b.annotations("Cars.md").len(), 1, "the home shows its card");
        assert!(b.annotations("Cars copy.md").is_empty());
        let mut texts = vec![
            ("Cars.md".to_owned(), held.clone()),
            ("Cars copy.md".to_owned(), away),
        ];
        assert!(plan_once(&mut b, &mut texts), "the duplicate plans");
        assert!(b.ws.duplicate_note_ids().is_empty(), "repaired by the plan");
        assert_eq!(
            b.annotations("Cars.md").len(),
            1,
            "the holder keeps its card"
        );
        assert!(b.annotations("Cars copy.md").is_empty());
        // Article 7: the copy's file is untouched — its (shared) line
        // stays; ownership is decided in `.delu`, and the copy counts
        // as id-less in the mirror until the person's own action there.
        assert_eq!(
            delu_md::own_line_id(&texts[1].1).as_deref(),
            Some(id.as_str()),
            "the copy's file byte for byte untouched: {:?}",
            texts[1].1
        );
        assert_eq!(
            b.note_id_at("Cars copy.md"),
            None,
            "in the mirror the copy carries no id"
        );
        assert_eq!(
            delu_md::own_line_id(&texts[0].1).as_deref(),
            Some(id.as_str())
        );
    }

    /// A pre-Home log (cards, no `Home` event) whose note carries the id is
    /// a repair problem: the first open's pass records the lone carrier as
    /// home, and never again.
    #[test]
    fn an_owned_log_without_a_home_records_its_lone_carrier_once() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let id = {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            delu_md::frontmatter_get(
                b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
                "delu-id",
            )
            .unwrap()
            .to_string()
        };
        // As an intermediate build left it: owned log, cards, no Home.
        let log_path = dir.join(".delu/annotations").join(format!("{id}.jsonl"));
        let raw = std::fs::read_to_string(&log_path).unwrap();
        let pre_home: String = raw
            .lines()
            .filter(|l| !l.contains("\"type\":\"home\""))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        std::fs::write(&log_path, &pre_home).unwrap();
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), held.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let mut texts = vec![("Cars.md".to_owned(), held)];
        assert!(plan_once(&mut b, &mut texts), "the no-Home log plans once");
        let after = std::fs::read_to_string(&log_path).unwrap();
        assert_eq!(
            delu_annot::home_path(&delu_annot::parse_jsonl(&after).events),
            Some("Cars.md"),
            "{after}"
        );
        assert!(!plan_once(&mut b, &mut texts), "recorded: never again");
    }

    /// Sync never queues removing a file's id line. With no recorded home
    /// and both carriers synced (the copy first, so it alone carries the
    /// line in the mirror), the original's edited sync queues no removal:
    /// only the plan strips a loser.
    #[test]
    fn sync_never_queues_removing_an_id_line() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let id = {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            delu_md::frontmatter_get(
                b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
                "delu-id",
            )
            .unwrap()
            .to_string()
        };
        // No recorded home (pre-Home log), duplicating the review's shape.
        let log_path = dir.join(".delu/annotations").join(format!("{id}.jsonl"));
        let raw = std::fs::read_to_string(&log_path).unwrap();
        let pre_home: String = raw
            .lines()
            .filter(|l| !l.contains("\"type\":\"home\""))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        std::fs::write(&log_path, &pre_home).unwrap();
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        let away = held.replace("Everyone hates parking", "Nobody here says anything");
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), held.clone()),
                    ("Cars copy.md".into(), away.clone()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.sync_note("Cars copy.md", &away).unwrap();
        let edited = held.replace("over now.\n", "over nowadays.\n");
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        let writes = b.drain_id_writes();
        assert!(
            writes.is_empty(),
            "sync queued an id write (Article 7): {writes:?}"
        );
        // The plan still settles ownership in `.delu` (sync queued
        // nothing, the plan splices nothing): the original keeps the
        // shared id and becomes the recorded home; the copy's file is
        // untouched and its mirror carries no id.
        let mut texts = vec![
            ("Cars.md".to_owned(), edited),
            ("Cars copy.md".to_owned(), away),
        ];
        assert!(plan_once(&mut b, &mut texts), "the duplicate plans");
        assert_eq!(
            delu_md::own_line_id(&texts[0].1).as_deref(),
            Some(id.as_str()),
            "the original keeps the shared id: {:?}",
            texts[0].1
        );
        assert_eq!(
            delu_md::own_line_id(&texts[1].1).as_deref(),
            Some(id.as_str()),
            "the copy's file is untouched by the plan: {:?}",
            texts[1].1
        );
        assert_ne!(
            b.note_id_at("Cars copy.md").as_deref(),
            Some(id.as_str()),
            "the copy does not carry the id in the mirror"
        );
    }

    /// Several renames in a row: no Home per rename. The new
    /// home is recorded when a sync confirms the final name; intermediate
    /// names never reach the log.
    #[test]
    fn renames_in_a_row_record_one_home_when_settled() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let id = delu_md::frontmatter_get(
            &delu_md::frontmatter_set(
                ESSAY,
                "delu-id",
                b.ws.note(&VaultPath::new("Cars.md").unwrap())
                    .unwrap()
                    .id
                    .as_ref()
                    .unwrap()
                    .as_str(),
            ),
            "delu-id",
        )
        .unwrap()
        .to_string();
        let homes = |b: &Bridge| {
            b.log_snapshots()
                .iter()
                .find(|l| l.id.as_str() == id)
                .map(|l| {
                    let events = delu_annot::parse_jsonl(&l.text).events;
                    (
                        events
                            .iter()
                            .filter(|e| matches!(e, delu_annot::Event::Home { .. }))
                            .count(),
                        delu_annot::home_path(&events).map(str::to_owned),
                    )
                })
                .unwrap()
        };
        assert_eq!(homes(&b).0, 1, "the mint's home");
        b.rename("Cars.md", "Cars b.md").unwrap();
        b.rename("Cars b.md", "Cars bee.md").unwrap();
        assert_eq!(homes(&b).0, 1, "intermediate renames wrote no home");
        let text =
            b.ws.text(&VaultPath::new("Cars bee.md").unwrap())
                .unwrap()
                .to_owned();
        b.sync_note("Cars bee.md", &text).unwrap();
        assert_eq!(
            homes(&b),
            (2, Some("Cars bee.md".to_owned())),
            "one home, at the settled name"
        );
        b.sync_note("Cars bee.md", &text).unwrap();
        assert_eq!(homes(&b).0, 2, "a further sync at the same name adds none");
    }

    /// A rename outside the app: the lone carrier sits away from its
    /// recorded home, which is a repair problem recorded at the next open.
    #[test]
    fn a_rename_outside_the_app_is_recorded_at_the_next_open() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let id = {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.annotate_user(
                "Cars.md",
                Kind::Highlight,
                "Everyone hates parking",
                "",
                "",
                "",
            )
            .unwrap();
            b.note_id_at("Cars.md").unwrap()
        };
        let spliced = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        let mut b = with_mock(
            Bridge::open(
                &[("Other.md".into(), spliced.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let did = delu_annot::NoteId::new(&id);
        assert_eq!(b.home_of(&did), Some("Cars.md"));
        let mut texts = vec![("Other.md".to_owned(), spliced)];
        assert!(plan_once(&mut b, &mut texts), "the stale home plans");
        let log = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id == did)
            .unwrap()
            .text;
        assert_eq!(
            delu_annot::home_path(&delu_annot::parse_jsonl(&log).events),
            Some("Other.md")
        );
        assert!(!plan_once(&mut b, &mut texts), "recorded: never again");
    }

    /// Rename, then quit before any sync settles the name (the deferred
    /// home is lost with the process): the stale-home problem records
    /// the carrier at the next open.
    #[test]
    fn a_rename_then_quit_is_recorded_at_the_next_open() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let id = b.note_id_at("Cars.md").unwrap();
        let spliced = delu_md::frontmatter_set(ESSAY, "delu-id", &id);
        std::fs::write(dir.join("Cars.md"), &spliced).unwrap();
        b.rename("Cars.md", "New name.md").unwrap();
        assert_eq!(b.pending_home.len(), 1, "settled only by a later sync");
        b.pending_home.clear(); // the quit: deferred home lost with the process
        drop(b);
        std::fs::rename(dir.join("Cars.md"), dir.join("New name.md")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("New name.md".into(), spliced.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let did = delu_annot::NoteId::new(&id);
        assert_eq!(
            b.home_of(&did),
            Some("Cars.md"),
            "the quit lost the new home"
        );
        let mut texts = vec![("New name.md".to_owned(), spliced)];
        assert!(
            plan_once(&mut b, &mut texts),
            "the stale home plans at open"
        );
        let log = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id == did)
            .unwrap()
            .text;
        assert_eq!(
            delu_annot::home_path(&delu_annot::parse_jsonl(&log).events),
            Some("New name.md")
        );
    }

    /// Appends are never held: after the move's records land, 263 appends
    /// through the old top's bridge land in its own log at once and settle
    /// into the new top's log; an event a stale writer appends to the old
    /// log file afterwards settles over at the next open — nothing is
    /// lost in either direction.
    #[test]
    fn appends_follow_the_move_records_into_the_new_top() {
        let root_a = delu_doc::test_dir::test_dir("delu-gate-a");
        let root_b = delu_doc::test_dir::test_dir("delu-gate-b");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        let spliced = delu_md::frontmatter_set(ESSAY, "delu-id", &did);
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), &spliced).unwrap();
        let disk_log = root_a
            .join(".delu/annotations")
            .join(format!("{did}.jsonl"));
        let before = std::fs::read_to_string(&disk_log).unwrap();
        // The move (records land in A; the carry unions into B; A's log stays).
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        for i in 0..263 {
            b.annotate_user(
                "Cars.md",
                Kind::Comment,
                "Everyone hates parking",
                "",
                "",
                &format!("note {i}"),
            )
            .unwrap();
        }
        assert_eq!(b.annotations("Cars.md").len(), 264, "all shown");
        // Writers write their own top's log; settle carries to the new top.
        let own = std::fs::read_to_string(&disk_log).unwrap();
        assert_eq!(
            delu_annot::parse_jsonl(&own).events.len(),
            265,
            "all 263 appends are in the writer's own log at once"
        );
        let landed = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        let events = delu_annot::parse_jsonl(&landed).events;
        assert_eq!(events.len(), 265, "home + 264 created, all settled into B");
        assert_ne!(own, before);
        // A stale writer (an old build, a second app) appends straight to
        // the old log file: the settle at the next open carries it over.
        let stale = r#"{"type":"created","event_id":"01ARZ3NDEKTSV4RRFFQ69G5STALE1","at":1797354342400,"annotation":{"id":"01ARZ3NDEKTSV4RRFFQ69G5STALE2","note_id":"#
            .to_string()
            + &did
            + r#","kind":"comment","by":"user","anchor":{"exact":"Everyone hates parking","prefix":"","suffix":"","start":0,"end":22},"title":"t","body":"written to the old place","confidence":"high","severity":"low","at":1797354342400}}"#
            + "\n";
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&disk_log)
                .unwrap();
            f.write_all(stale.as_bytes()).unwrap();
        }
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        sa.settle_move_records();
        let landed = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        assert!(
            landed.contains("01ARZ3NDEKTSV4RRFFQ69G5STALE1"),
            "the stale append settled into the new top: {landed}"
        );
        assert!(
            !disk_log.exists(),
            "and the old log cleared after verifying"
        );
    }

    /// A check that finishes after the move appends in the new top: the
    /// finish follows the move records by path (the note had no id yet)
    /// and registers the minted id with the vault.
    #[test]
    fn a_check_finishing_after_the_move_appends_in_the_new_top() {
        let root_a = delu_doc::test_dir::test_dir("delu-gate-a");
        let root_b = delu_doc::test_dir::test_dir("delu-gate-b");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        // The check reserved an id in memory (not yet in the file): feed
        // the reservation to the store before the move, so the move
        // records it. The finish then appends to A's own log and settle
        // carries the cards into B.
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        for (rel, did) in b.take_reservations() {
            let entry = sa
                .list()
                .into_iter()
                .find(|e| e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, &did);
        }
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        b.finish(run, result).unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        let a_log = std::fs::read_to_string(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap_or_default();
        let b_log = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        let created = |t: &str| {
            delu_annot::parse_jsonl(t)
                .events
                .iter()
                .filter(|e| matches!(e, delu_annot::Event::Created { .. }))
                .count()
        };
        assert!(
            created(&a_log) >= 1,
            "the finish appended to its own top's log at once: {a_log}"
        );
        assert!(
            created(&b_log) >= 1,
            "and settle carried it into the new top: {b_log}"
        );
        // The settle at A's next open clears A's log (verified in B).
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        sa.settle_move_records();
        assert!(
            !root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl"))
                .exists(),
            "A's log cleared once B holds everything"
        );
    }

    /// Check started on A, note moved A -> B -> C, finish lands in C:
    /// the finish follows the record chain hop by hop.
    #[test]
    fn a_check_started_on_a_moved_a_to_b_to_c_finishes_in_c() {
        let root = |n: &str| delu_doc::test_dir::test_dir(&format!("delu-chain-{n}"));
        let (root_a, root_b, root_c) = (root("a"), root("b"), root("c"));
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let reservations = b.take_reservations();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        let mut sc = delu_doc::store::Store::open_at(root_c.clone()).unwrap();
        for (rel, did) in &reservations {
            let entry = sa
                .list()
                .into_iter()
                .find(|e| &e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, did);
        }
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        let entry = sb
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sb.move_across(&mut sc, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        b.finish(run, result).unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        let created = |root: &std::path::Path| {
            let text = std::fs::read_to_string(
                root.join(".delu/annotations").join(format!("{did}.jsonl")),
            )
            .unwrap_or_default();
            delu_annot::parse_jsonl(&text)
                .events
                .iter()
                .filter(|e| matches!(e, delu_annot::Event::Created { .. }))
                .count()
        };
        assert!(created(&root_c) >= 1, "settle carried the check into C");
        assert!(
            created(&root_a) >= 1,
            "the finish appended to A's own log first"
        );
        assert_eq!(created(&root_b), 0, "nothing stopped in B");
    }

    /// Move A -> B, undo (B -> A), then the check finishes: the newest
    /// records point home, so the appends land in A again.
    #[test]
    fn undo_then_finish_appends_at_home() {
        let root = |n: &str| delu_doc::test_dir::test_dir(&format!("delu-undo-{n}"));
        let (root_a, root_b) = (root("a"), root("b"));
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        for (from, to) in [(&root_a, &root_b), (&root_b, &root_a)] {
            let mut sf = delu_doc::store::Store::open_at(from.clone()).unwrap();
            let mut st = delu_doc::store::Store::open_at(to.clone()).unwrap();
            let entry = sf
                .list()
                .into_iter()
                .find(|e| e.meta.rel == "Cars.md")
                .unwrap()
                .id;
            sf.move_across(&mut st, &entry, None, delu_doc::store::Place::Before(None))
                .unwrap();
        }
        b.finish(run, result).unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        let created = |root: &std::path::Path| {
            let text = std::fs::read_to_string(
                root.join(".delu/annotations").join(format!("{did}.jsonl")),
            )
            .unwrap_or_default();
            delu_annot::parse_jsonl(&text)
                .events
                .iter()
                .filter(|e| matches!(e, delu_annot::Event::Created { .. }))
                .count()
        };
        assert!(created(&root_a) >= 1, "the check landed back home in A");
        assert_eq!(created(&root_b), 0, "nothing stayed in B");
    }

    /// Blocking 1 (round 5): a new note at a moved-away path has nothing
    /// to do with the old note. The old note had no id and no reservation,
    /// so its move wrote no record; the new note's comments stay in A.
    #[test]
    fn a_new_note_at_a_moved_away_path_keeps_its_own_comments() {
        let root_a = delu_doc::test_dir::test_dir("delu-b1-a");
        let root_b = delu_doc::test_dir::test_dir("delu-b1-b");
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        // A new note at the old path in A, commented on through A's bridge.
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "mine",
        )
        .unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        assert!(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl"))
                .exists(),
            "the new note's log is in A"
        );
        assert!(
            !root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl"))
                .exists(),
            "and nowhere near the old note's top"
        );
    }

    /// Blocking 3 (round 5): a record naming a top this device does not
    /// have creates nothing there. The append lands in A's own log; settle
    /// does nothing without the target.
    #[test]
    fn a_record_naming_a_missing_top_creates_nothing_there() {
        let root_a = delu_doc::test_dir::test_dir("delu-b3-a");
        let missing = delu_doc::test_dir::test_dir("delu-b3").join("missing");
        let did = "01M9XPQR080009Q59WX2PSCK49";
        std::fs::create_dir_all(root_a.join(".delu/annotations")).unwrap();
        let record = format!(
            "{{\"token\":\"t1\",\"did\":\"{did}\",\"path\":\"Cars.md\",\"dst_path\":\"Cars.md\",\"target\":{},\"at\":1}}\n",
            serde_json::to_string(&missing.to_string_lossy().into_owned()).unwrap()
        );
        std::fs::write(root_a.join(".delu/move-records.jsonl"), record).unwrap();
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", did);
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), held)],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "while B is away",
        )
        .unwrap();
        assert!(!missing.exists(), "no shell top was created for the append");
        let log = std::fs::read_to_string(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        assert!(
            log.contains("while B is away"),
            "the event is in A's log: {log}"
        );
    }

    /// The panel path: a check finishes after the move; settle carries its
    /// cards into the new top's log, and the open bridge there refreshes
    /// and syncs — the cards show without a restart.
    #[test]
    fn a_finish_after_the_move_shows_in_the_open_note_in_the_new_top() {
        let root_a = delu_doc::test_dir::test_dir("delu-panel-a");
        let root_b = delu_doc::test_dir::test_dir("delu-panel-b");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let reservations = b.take_reservations();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        for (rel, did) in &reservations {
            let entry = sa
                .list()
                .into_iter()
                .find(|e| &e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, did);
        }
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        // The note stands open in B (its bridge synced the moved file).
        let moved_text = std::fs::read_to_string(root_b.join("Cars.md")).unwrap();
        let mut bb = with_mock(
            Bridge::open(
                &[("Cars.md".into(), moved_text.clone())],
                Some(root_b.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        bb.sync_note("Cars.md", &moved_text).unwrap();
        assert!(bb.annotations("Cars.md").is_empty(), "nothing there yet");
        b.finish(run, result).unwrap();
        let did = b.note_id_at("Cars.md").unwrap();
        // The save that follows (the id splice reaches the file in B):
        let saved =
            b.ws.text(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .to_owned();
        std::fs::write(root_b.join("Cars.md"), &saved).unwrap();
        // What glue does after a finish in another top:
        bb.refresh_log(&did);
        bb.sync_note("Cars.md", &saved).unwrap();
        assert!(
            !bb.annotations("Cars.md").is_empty(),
            "the finished cards show in the open note at once"
        );
    }

    /// Numbers (round 5): 30 appends on a ~230-event log with a 500-line
    /// records file present. Appends are one write at the end of the file;
    /// settle after each appends only the new line to the target.
    #[test]
    fn thirty_appends_with_records_present_are_cheap() {
        let root_a = delu_doc::test_dir::test_dir("delu-num-a");
        let root_b = delu_doc::test_dir::test_dir("delu-num-b");
        let did = "01M9XPQR080009Q59WX2PSCK49";
        std::fs::create_dir_all(root_a.join(".delu/annotations")).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();
        let mut log = String::new();
        for i in 0..230 {
            log.push_str(&format!(
                "{{\"type\":\"created\",\"event_id\":\"EV{i:024}\",\"at\":1797354342308,\"annotation\":{{\"id\":\"EV{i:024}Q\",\"note_id\":\"{did}\",\"kind\":\"comment\",\"by\":\"user\",\"anchor\":{{\"exact\":\"Everyone hates parking\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":22}},\"title\":\"t\",\"body\":\"b{i}\",\"confidence\":\"high\",\"severity\":\"low\",\"at\":1797354342308}}}}\n"
            ));
        }
        std::fs::write(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
            &log,
        )
        .unwrap();
        let mut records = String::new();
        for i in 0..500 {
            records.push_str(&format!(
                "{{\"token\":\"t{i}\",\"did\":\"{did}\",\"path\":\"Cars.md\",\"dst_path\":\"Cars.md\",\"target\":{},\"at\":{}}}\n",
                serde_json::to_string(&root_b.to_string_lossy().into_owned()).unwrap(),
                1_700_000_000_000i64 + i
            ));
        }
        std::fs::write(root_a.join(".delu/move-records.jsonl"), &records).unwrap();
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", did);
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), held)],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        // One warm-up append primes the caches (the parsed records, the
        // log's own mirror), then 30 appends are counted, not timed: a
        // loaded machine multiplies milliseconds, never this work.
        b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "warm",
        )
        .unwrap();
        let id = b.note_id_at("Cars.md").expect("its id");
        let log_path = VaultPath::new(format!(".delu/annotations/{id}.jsonl")).unwrap();
        let before = b.vault.work_counts();
        let before_len = drive(delu_ports::Vault::read(&b.vault, &log_path))
            .unwrap()
            .unwrap()
            .len();
        for i in 0..30 {
            b.annotate_user(
                "Cars.md",
                Kind::Comment,
                "Everyone hates parking",
                "",
                "",
                &format!("n{i}"),
            )
            .unwrap();
        }
        let after = b.vault.work_counts();
        let after_len = drive(delu_ports::Vault::read(&b.vault, &log_path))
            .unwrap()
            .unwrap()
            .len();
        let delta = |f: fn(&super::super::vault::WorkCounts) -> u64| f(&after) - f(&before);
        assert_eq!(delta(|c| c.append_writes), 30, "one write per append");
        assert!(
            delta(|c| c.records_reads) <= 1,
            "the move records are parsed at most once: {}",
            delta(|c| c.records_reads)
        );
        assert_eq!(
            delta(|c| c.log_reads),
            30,
            "one read-back per append, never per event"
        );
        assert!(
            delta(|c| c.settle_source_reads) <= 30,
            "settle reads the source at most once per append: {}",
            delta(|c| c.settle_source_reads)
        );
        assert_eq!(
            delta(|c| c.bytes_written),
            (after_len - before_len) as u64,
            "exactly the appended lines are written"
        );
    }

    /// Blocking 1 (round 6): check starts (id reserved), the note is
    /// renamed in the same top by typing its title, then moved; the
    /// finish's cards still arrive in the new top. The reservation is
    /// keyed by entry, so the rename needs no rekeying.
    #[test]
    fn a_renamed_note_with_a_running_check_settles_after_the_move() {
        let root_a = delu_doc::test_dir::test_dir("delu-rn-a");
        let root_b = delu_doc::test_dir::test_dir("delu-rn-b");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let reservations = b.take_reservations();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        for (rel, did) in &reservations {
            // Glue resolves the path to its entry here.
            let entry = sa
                .list()
                .into_iter()
                .find(|e| &e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, did);
        }
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        // Title typed during the check: the store renames the file, the
        // bridge follows. The reservation (by entry) is untouched.
        sa.rename(&entry, "My New Title").unwrap();
        b.rename("Cars.md", "My New Title.md").unwrap();
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        b.finish(run, result).unwrap();
        let did = b.note_id_at("My New Title.md").unwrap();
        let b_log = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap_or_default();
        assert!(
            delu_annot::parse_jsonl(&b_log)
                .events
                .iter()
                .any(|e| matches!(e, delu_annot::Event::Created { .. })),
            "the finished cards settled into B: {b_log}"
        );
    }

    /// Rename, move, undo, then finish: the note is home again and the
    /// cards land in A's own log.
    #[test]
    fn rename_move_undo_then_finish_lands_home() {
        let root_a = delu_doc::test_dir::test_dir("delu-ru-a");
        let root_b = delu_doc::test_dir::test_dir("delu-ru-b");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let reservations = b.take_reservations();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        for (rel, did) in &reservations {
            let entry = sa
                .list()
                .into_iter()
                .find(|e| &e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, did);
        }
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.rename(&entry, "Cars Two").unwrap();
        b.rename("Cars.md", "Cars Two.md").unwrap();
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        sb.move_across(&mut sa, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        b.finish(run, result).unwrap();
        let did = b.note_id_at("Cars Two.md").unwrap();
        let a_log = std::fs::read_to_string(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        assert!(
            delu_annot::parse_jsonl(&a_log)
                .events
                .iter()
                .any(|e| matches!(e, delu_annot::Event::Created { .. })),
            "the cards are home in A: {a_log}"
        );
        let b_log = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap_or_default();
        assert_eq!(
            delu_annot::parse_jsonl(&b_log)
                .events
                .iter()
                .filter(|e| matches!(e, delu_annot::Event::Created { .. }))
                .count(),
            0,
            "nothing was left in B"
        );
    }

    /// Two copies with one `delu-id` and equal texts, as a move between folders leaves them: the
    /// one it moved has its comments under a new id, found by that log's home.
    #[test]
    fn a_copy_moved_beside_a_namesake_shows_its_own_comments() {
        let line = "00000000000009515GDCKH559V";
        let copy = "01M9XPQR080009Q59WX2PSCK77";
        let md = delu_md::frontmatter_set(ESSAY, "delu-id", line);
        let notes = [
            ("Cars.md".to_owned(), md.clone()),
            ("Cars (2).md".to_owned(), md.clone()),
        ];
        // A log made of `line`'s comments, saying its note is at `home`.
        let log_of = |words: &str, home: &str| {
            let mut b = Bridge::open(&notes[..1], None, ReaderSettings::default()).unwrap();
            b.annotate_user(
                "Cars.md",
                Kind::Comment,
                "Everyone hates parking",
                "",
                "",
                words,
            )
            .unwrap();
            let log = b
                .log_snapshots()
                .into_iter()
                .find(|l| l.id.as_str() == line);
            let home = delu_annot::Event::Home {
                event_id: format!("H{words}").into(),
                // after the home the comment itself recorded, as a move's is
                at: i64::try_from(now_ms()).unwrap() + 1,
                path: home.to_owned(),
            };
            log.unwrap().text + &delu_annot::to_jsonl(&[home]).unwrap()
        };
        let root = delu_doc::test_dir::test_dir("delu-copy");
        std::fs::create_dir_all(root.join(".delu/annotations")).unwrap();
        for (path, text) in &notes {
            std::fs::write(root.join(path), text).unwrap();
        }
        for (id, log) in [
            (line, log_of("mine", "Cars.md")),
            (copy, log_of("theirs", "Cars (2).md")),
        ] {
            std::fs::write(root.join(format!(".delu/annotations/{id}.jsonl")), log).unwrap();
        }
        let mut b = Bridge::open(&notes, Some(root), ReaderSettings::default()).unwrap();
        let shown = |b: &Bridge, path: &str| {
            let bodies: Vec<String> = b.annotations(path).into_iter().map(|a| a.body).collect();
            (b.note_id_at(path), bodies)
        };
        for _ in 0..2 {
            assert_eq!(
                shown(&b, "Cars.md"),
                (Some(line.to_owned()), vec!["mine".to_owned()])
            );
            assert_eq!(
                shown(&b, "Cars (2).md"),
                (Some(copy.to_owned()), vec!["theirs".to_owned()])
            );
            b.sync_note("Cars (2).md", &md).unwrap();
        }
    }

    /// Two notes swap names during a check on one of them: the check's
    /// cards follow its note (by entry reservation), the other note's
    /// log is untouched.
    #[test]
    fn two_notes_swapping_names_keep_their_own_comments() {
        let root_a = delu_doc::test_dir::test_dir("delu-sw-a");
        let root_b = delu_doc::test_dir::test_dir("delu-sw-b");
        let other_id = "01M9XPQR080009Q59WX2PSCK77";
        let other_text = delu_md::frontmatter_set(ESSAY, "delu-id", other_id);
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), ESSAY).unwrap();
        std::fs::write(root_a.join("Boats.md"), &other_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), ESSAY.into()),
                    ("Boats.md".into(), other_text.clone()),
                ],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Boats.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "boats own words",
        )
        .unwrap();
        let run = b.check_me("Cars.md").unwrap();
        let reservations = b.take_reservations();
        let result = {
            let client = b.client();
            drive(run.call(&*client)).unwrap()
        };
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        for (rel, did) in &reservations {
            let entry = sa
                .list()
                .into_iter()
                .find(|e| &e.meta.rel == rel)
                .unwrap()
                .id;
            sa.reserve_note_id(&entry, did);
        }
        let by_rel = |s: &mut delu_doc::store::Store, rel: &str| {
            s.list().into_iter().find(|e| e.meta.rel == rel).unwrap().id
        };
        let (x, y) = (by_rel(&mut sa, "Cars.md"), by_rel(&mut sa, "Boats.md"));
        // The swap: Cars -> Temp, Boats -> Cars, Temp -> Boats.
        sa.rename(&x, "Temp").unwrap();
        b.rename("Cars.md", "Temp.md").unwrap();
        sa.rename(&y, "Cars").unwrap();
        b.rename("Boats.md", "Cars.md").unwrap();
        sa.rename(&x, "Boats").unwrap();
        b.rename("Temp.md", "Boats.md").unwrap();
        // The checked note (now Boats.md) moves to B; finish lands there.
        sa.move_across(&mut sb, &x, None, delu_doc::store::Place::Before(None))
            .unwrap();
        drop((sa, sb));
        b.finish(run, result).unwrap();
        let did_x = b.note_id_at("Boats.md").unwrap();
        assert_ne!(did_x, other_id);
        let b_log = std::fs::read_to_string(
            root_b
                .join(".delu/annotations")
                .join(format!("{did_x}.jsonl")),
        )
        .unwrap_or_default();
        assert!(
            delu_annot::parse_jsonl(&b_log)
                .events
                .iter()
                .any(|e| matches!(e, delu_annot::Event::Created { .. })),
            "the checked note's cards followed it to B: {b_log}"
        );
        let a_other = std::fs::read_to_string(
            root_a
                .join(".delu/annotations")
                .join(format!("{other_id}.jsonl")),
        )
        .unwrap();
        assert!(
            a_other.contains("boats own words"),
            "the other note's log is its own"
        );
        assert_eq!(
            delu_annot::parse_jsonl(&a_other)
                .events
                .iter()
                .filter(|e| matches!(e, delu_annot::Event::Created { .. }))
                .count(),
            1,
            "only its own comment crossed into its log (its home record \
             beside it is `.delu` identity, not a card): {a_other}"
        );
    }

    /// Disk full at the append: the error reaches the caller (glue turns
    /// it into the comment-could-not-be-saved dialog) and nothing is
    /// shown as saved — memory holds no trace of the comment. The
    /// caller's retry (same words submitted again) writes it exactly
    /// once, and the next comment lands beside it.
    #[test]
    fn a_failed_append_writes_nothing_and_the_retry_writes_once() {
        let root_a = delu_doc::test_dir::test_dir("delu-df-a");
        let did = "01M9XPQR080009Q59WX2PSCK49";
        std::fs::create_dir_all(root_a.join(".delu/annotations")).unwrap();
        std::fs::create_dir_all(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        let held = delu_md::frontmatter_set(ESSAY, "delu-id", did);
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), held)],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let r = b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "first words",
        );
        assert!(r.is_err(), "the failed append is returned, never swallowed");
        assert_eq!(
            b.annotations("Cars.md").len(),
            0,
            "nothing shows as saved: memory holds no trace of the comment"
        );
        std::fs::remove_dir_all(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        // The caller's retry: the same words submitted again.
        b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "first words",
        )
        .unwrap();
        b.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "second words",
        )
        .unwrap();
        let log = std::fs::read_to_string(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl")),
        )
        .unwrap();
        assert_eq!(
            log.matches("first words").count(),
            1,
            "the retried comment is in the file exactly once: {log}"
        );
        assert_eq!(
            log.matches("second words").count(),
            1,
            "and the second with it, once: {log}"
        );
    }

    /// A beta.2-shaped library: the log is named by the old path hash, the
    /// note file has no `delu-id:` line and the log has no Home. The first
    /// open's plan adopts the log by its quote, splices the id and records
    /// the home. Cost at 2,000 notes: one full-snapshot plan pass at first
    /// open (every note text read once, as any repair pass already does),
    /// at most one appended Home line per annotated log; later opens fold
    /// logs only.
    #[test]
    fn a_beta2_library_gains_a_home_for_every_annotated_note_at_first_open() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let log_dir = dir.join(".delu").join("annotations");
        std::fs::create_dir_all(&log_dir).unwrap();
        let stem = "00000000000009515GDCKH559V";
        let line = include_str!("test_fixtures/leak-after/00000000000009515GDCKH559V.jsonl")
            .lines()
            .next()
            .unwrap();
        std::fs::write(log_dir.join(format!("{stem}.jsonl")), format!("{line}\n")).unwrap();
        let text = "# Inbox\n\nInbox cmd line one and more words here.\n".to_string();
        let mut b = with_mock(
            Bridge::open(
                &[("Inbox cmd title.md".into(), text.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let mut texts = vec![("Inbox cmd title.md".to_owned(), text)];
        assert!(
            plan_once(&mut b, &mut texts),
            "the beta.2 log plans at first open"
        );
        assert_eq!(
            delu_md::own_line_id(&texts[0].1),
            None,
            "no note file changes at first open (Article 7): {:?}",
            texts[0].1
        );
        assert_eq!(
            b.note_id_at("Inbox cmd title.md").as_deref(),
            Some(stem),
            "the identity lives in .delu: the log plus its home record"
        );
        let after = std::fs::read_to_string(log_dir.join(format!("{stem}.jsonl"))).unwrap();
        assert_eq!(
            delu_annot::home_path(&delu_annot::parse_jsonl(&after).events),
            Some("Inbox cmd title.md"),
            "and its home recorded: {after}"
        );
        assert!(!plan_once(&mut b, &mut texts), "once only");
        // The line follows with the next own action in that note.
        b.annotate_user(
            "Inbox cmd title.md",
            Kind::Highlight,
            "Inbox cmd line one",
            "",
            "",
            "",
        )
        .unwrap();
        let writes = b.drain_id_writes();
        assert_eq!(
            writes,
            vec![("Inbox cmd title.md".to_owned(), Some(stem.to_owned()))],
            "one own comment queues exactly the one line: {writes:?}"
        );
    }

    /// The leak library after the quit (copied fixture, test text only):
    /// one log (`00000000000009515GDCKH559V`, the old Untitled path hash)
    /// holds the Inbox card, a wrongful Detached on it, and the Smallest
    /// case card. Opening splits it: the Inbox card stays and reattaches,
    /// the Smallest card moves to that note's own new id — by appended
    /// events only, and both splices are queued for the real files.
    #[test]
    fn a_log_holding_two_notes_cards_is_split_at_open() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let log_dir = dir.join(".delu").join("annotations");
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::write(
            log_dir.join("00000000000009515GDCKH559V.jsonl"),
            include_str!("test_fixtures/leak-after/00000000000009515GDCKH559V.jsonl"),
        )
        .unwrap();
        let inbox = include_str!("test_fixtures/leak-after/Inbox cmd title.md");
        let smallest = include_str!("test_fixtures/leak-after/Smallest case one.md");
        std::fs::write(dir.join("Inbox cmd title.md"), inbox).unwrap();
        std::fs::write(dir.join("Smallest case one.md"), smallest).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Inbox cmd title.md".into(), inbox.into()),
                    ("Smallest case one.md".into(), smallest.into()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note("Inbox cmd title.md", inbox).unwrap();
        b.sync_note("Smallest case one.md", smallest).unwrap();

        let inbox_anns = b.annotations("Inbox cmd title.md");
        assert_eq!(inbox_anns.len(), 1, "{inbox_anns:?}");
        assert_eq!(inbox_anns[0].state, State::Open, "wrong detach undone");
        assert!(inbox_anns[0].anchor.exact.contains("Inbox cmd line one"));
        let inbox_id = inbox_anns[0].note_id.as_str().to_owned();
        assert!(inbox_id.starts_with("mv-"), "{inbox_id}");
        assert_ne!(inbox_id, "00000000000009515GDCKH559V");

        let smallest_anns = b.annotations("Smallest case one.md");
        assert_eq!(smallest_anns.len(), 1, "{smallest_anns:?}");
        assert!(smallest_anns[0].anchor.exact.contains("ban cars"));
        assert_eq!(smallest_anns[0].state, State::Open);
        let smallest_id = smallest_anns[0].note_id.as_str().to_owned();
        assert_ne!(smallest_id, "00000000000009515GDCKH559V");

        // The split writes no line into any file (Article 7): both notes
        // carry their new ids in the mirror and their logs' homes.
        assert!(b.drain_id_writes().is_empty(), "repair queued a splice");
        assert_eq!(
            b.note_id_at("Inbox cmd title.md").as_deref(),
            Some(inbox_id.as_str())
        );
        assert_eq!(
            b.note_id_at("Smallest case one.md").as_deref(),
            Some(smallest_id.as_str())
        );
        // Append-only: the original three lines are still in the old log.
        let log_after =
            std::fs::read_to_string(log_dir.join("00000000000009515GDCKH559V.jsonl")).unwrap();
        for line in include_str!("test_fixtures/leak-after/00000000000009515GDCKH559V.jsonl")
            .lines()
            .filter(|l| !l.is_empty())
        {
            assert!(log_after.contains(line), "kept line: {line}");
        }
        // And no note file changed: opening and repairing wrote only .delu.
        assert_eq!(
            std::fs::read_to_string(dir.join("Inbox cmd title.md")).unwrap(),
            inbox
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Smallest case one.md")).unwrap(),
            smallest
        );
    }

    /// Round 2 counting test, real files: 5 000 notes and one unsolvable
    /// orphan log. After the first (remembering) pass, 1 000 simulated
    /// autosaves (changed files whose stamp matches our own save, so the
    /// glue seam reads nothing) never need a plan again, and nothing in
    /// `.delu` changes: no marker, no writes. A Finder copy made during
    /// the session still triggers a plan and is stripped.
    #[test]
    fn a_thousand_autosaves_plan_nothing_and_write_nothing() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let mut notes: Vec<(String, String)> = Vec::new();
        let mut delu_ids: Vec<Option<delu_annot::NoteId>> = Vec::new();
        for i in 0..5000u64 {
            let fm = if i % 10 == 0 {
                format!(
                    "---\ndelu-id: {}\n---\n",
                    delu_ports::ulid(0, u128::from(i + 1))
                )
            } else {
                String::new()
            };
            let text = format!("{fm}# Note {i}\n\nUnique words number {i} for searching.\n");
            std::fs::write(dir.join(format!("Note {i}.md")), &text).unwrap();
            delu_ids.push(delu_md::own_line_id(&text).map(delu_annot::NoteId::new));
            notes.push((format!("Note {i}.md"), text));
        }
        // One unsolvable orphan log: its quote lives in no note.
        let seed_dir = dir.join(".delu").join("annotations");
        std::fs::create_dir_all(&seed_dir).unwrap();
        let line = include_str!("test_fixtures/leak-after/00000000000009515GDCKH559V.jsonl")
            .lines()
            .next()
            .unwrap()
            .replace("Inbox cmd line one", "Unique wor");
        std::fs::write(
            seed_dir.join("00000000000009515GDCKH559V.jsonl"),
            format!("{line}\n"),
        )
        .unwrap();

        let mut b =
            with_mock(Bridge::open(&notes, Some(dir.clone()), ReaderSettings::default()).unwrap());
        let orphan = delu_annot::NoteId::new("00000000000009515GDCKH559V");
        let problems = Bridge::repair_problems(
            &b.log_states(),
            &delu_ids,
            &b.repair_remembered,
            &b.repair_planned,
            &[],
        );
        assert_eq!(problems, vec![orphan.clone()], "the orphan needs one pass");
        b.repair_now().unwrap();
        // Remember the unsolved orphan by its log content (what glue does
        // after applying a plan).
        let snapshots = b.log_snapshots();
        let notes_snap: Vec<delu_core::NoteSnapshot> =
            b.ws.notes()
                .map(|n| delu_core::NoteSnapshot {
                    path: n.path.clone(),
                    text: b.ws.text(&n.path).unwrap_or_default().to_owned(),
                    modified: 0,
                })
                .collect();
        let plan = delu_core::plan_repairs(&notes_snap, &snapshots);
        b.remember_unsolved(std::slice::from_ref(&orphan), &snapshots, &plan);

        let inventory = |dir: &std::path::Path| -> Vec<(String, u64, u64)> {
            let mut out = Vec::new();
            let mut stack = vec![dir.join(".delu")];
            while let Some(d) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else {
                    continue;
                };
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if let Ok(bytes) = std::fs::read(&p) {
                        out.push((
                            p.strip_prefix(dir).unwrap().to_string_lossy().into_owned(),
                            bytes.len() as u64,
                            fnv(std::str::from_utf8(&bytes).unwrap_or("")) as u64,
                        ));
                    }
                }
            }
            out.sort();
            out
        };
        let before = inventory(&dir);
        assert!(
            !dir.join(".delu").join("repair-checked.txt").exists(),
            "no marker file"
        );
        for _ in 0..1000 {
            // An autosave: the changed file's stamp matches our own save,
            // so glue reads nothing and the index delu-ids do not move.
            let problems = Bridge::repair_problems(
                &b.log_states(),
                &delu_ids,
                &b.repair_remembered,
                &b.repair_planned,
                &[],
            );
            assert!(problems.is_empty(), "autosaves never re-plan: {problems:?}");
        }
        assert_eq!(inventory(&dir), before, "nothing written in .delu");

        // A Finder copy during the session: same delu-id at a new path.
        let original = std::fs::read_to_string(dir.join("Note 0.md")).unwrap();
        std::fs::write(dir.join("Note 0 copy.md"), &original).unwrap();
        b.sync_note("Note 0 copy.md", &original).unwrap();
        let copied_id = delu_md::own_line_id(&original)
            .map(delu_annot::NoteId::new)
            .unwrap();
        let mut delu_ids2 = delu_ids.clone();
        delu_ids2.push(Some(copied_id.clone()));
        let problems = Bridge::repair_problems(
            &b.log_states(),
            &delu_ids2,
            &b.repair_remembered,
            &b.repair_planned,
            &[],
        );
        assert!(
            problems.contains(&copied_id),
            "the copy needs a plan: {problems:?}"
        );
        b.repair_now().unwrap();
        assert!(
            b.ws.note(&VaultPath::new("Note 0 copy.md").unwrap())
                .unwrap()
                .id
                .is_none(),
            "the copy is stripped by the plan"
        );
    }

    /// Glue-seam simulation for repair triggering: compute problems from
    /// the file texts (what the store cache holds), plan+apply+remember
    /// when there are any, and drain splices back into the texts.
    /// Returns true when a plan ran.
    fn plan_once(b: &mut Bridge, texts: &mut [(String, String)]) -> bool {
        let ids: Vec<Option<delu_annot::NoteId>> = texts
            .iter()
            .map(|(_, t)| delu_md::own_line_id(t).map(delu_annot::NoteId::new))
            .collect();
        // Stale homes, as glue computes them from the index.
        let stale: Vec<delu_annot::NoteId> = ids
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let id = id.as_ref()?;
                if ids.iter().flatten().filter(|x| *x == id).count() != 1 {
                    return None;
                }
                let home = b.home_of(id)?;
                (home.to_lowercase() != texts[i].0.to_lowercase()).then(|| id.clone())
            })
            .collect();
        let problems = Bridge::repair_problems(
            &b.log_states(),
            &ids,
            &b.repair_remembered,
            &b.repair_planned,
            &stale,
        );
        if problems.is_empty() {
            return false;
        }
        let snapshots = b.log_snapshots();
        let notes_snap: Vec<delu_core::NoteSnapshot> = texts
            .iter()
            .enumerate()
            .map(|(i, (p, t))| delu_core::NoteSnapshot {
                path: VaultPath::new(p).unwrap(),
                text: t.clone(),
                modified: i as u64,
            })
            .collect();
        let plan = delu_core::plan_repairs(&notes_snap, &snapshots);
        b.apply_repair_plan(&plan).unwrap();
        b.remember_unsolved(&problems, &snapshots, &plan);
        // Repairs splice nothing into files (Article 7), so the watcher
        // resyncs only files an own-action splice actually changed.
        let mut changed: Vec<(String, String)> = vec![];
        for (path, id) in b.drain_id_writes() {
            if let Some((_, text)) = texts.iter_mut().find(|(p, _)| *p == path) {
                *text = match id {
                    Some(id) => delu_md::frontmatter_set(text, "delu-id", &id),
                    None => delu_md::frontmatter_remove(text, "delu-id"),
                };
                changed.push((path.clone(), text.clone()));
            }
        }
        for (path, text) in &changed {
            b.sync_note(path, text).unwrap();
        }
        true
    }

    /// Round 3 probe: copies arriving one after another each trigger a
    /// plan for the shared id — no once-per-open cap for duplicates.
    #[test]
    fn two_copies_arriving_one_after_another_are_each_repaired() {
        let k = "00000000000009515GDCKH559V";
        let md = delu_md::frontmatter_set(ESSAY, "delu-id", k);
        let mut texts = vec![("Cars.md".to_owned(), md.clone())];
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), md.clone())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        // The original holds a card under the shared id, with its home
        // recorded — the keeper every copy is measured against.
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        for copy in ["Cars copy.md", "Cars copy 2.md"] {
            b.sync_note(copy, &md).unwrap();
            texts.push((copy.to_owned(), md.clone()));
            assert!(
                plan_once(&mut b, &mut texts),
                "the arriving copy triggers a plan ({copy})"
            );
            assert!(
                b.ws.note(&VaultPath::new(copy).unwrap())
                    .unwrap()
                    .id
                    .is_none(),
                "the copy is stripped ({copy})"
            );
            assert_eq!(
                b.ws.note(&VaultPath::new("Cars.md").unwrap())
                    .unwrap()
                    .id
                    .as_ref()
                    .map(delu_annot::NoteId::as_str),
                Some(k),
                "the original keeps the id"
            );
        }
    }

    /// Round 3 probe, three copies: the third arrival still plans.
    #[test]
    fn three_copies_arriving_one_after_another_are_each_repaired() {
        let k = "00000000000009515GDCKH559V";
        let md = delu_md::frontmatter_set(ESSAY, "delu-id", k);
        let mut texts = vec![("Cars.md".to_owned(), md.clone())];
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), md.clone())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        for copy in ["Cars copy.md", "Cars copy 2.md", "Cars copy 3.md"] {
            b.sync_note(copy, &md).unwrap();
            texts.push((copy.to_owned(), md.clone()));
            assert!(
                plan_once(&mut b, &mut texts),
                "the arriving copy triggers a plan ({copy})"
            );
            assert!(
                b.ws.note(&VaultPath::new(copy).unwrap())
                    .unwrap()
                    .id
                    .is_none(),
                "the copy is stripped ({copy})"
            );
        }
        assert_eq!(
            b.ws.note(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .id
                .as_ref()
                .map(delu_annot::NoteId::as_str),
            Some(k)
        );
    }

    /// A copy that gets a card before the repair has run must not file it
    /// under the shared id: it counts as a note without an id and mints
    /// its own; the shared log is untouched by the copy's card.
    #[test]
    fn a_copy_getting_a_card_before_repair_never_files_under_the_shared_id() {
        let k = "00000000000009515GDCKH559V";
        let md = delu_md::frontmatter_set(ESSAY, "delu-id", k);
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), md.clone())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        let log_before = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id.as_str() == k)
            .unwrap()
            .text;
        // Finder copy arrives; before any plan runs, it gets a highlight.
        b.sync_note("Cars copy.md", &md).unwrap();
        b.annotate_user(
            "Cars copy.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let copy_anns = b.annotations("Cars copy.md");
        assert_eq!(copy_anns.len(), 1);
        assert_ne!(
            copy_anns[0].note_id.as_str(),
            k,
            "the copy's card is not filed under the shared id"
        );
        let log_after = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id.as_str() == k)
            .unwrap()
            .text;
        assert!(
            log_after.starts_with(&log_before),
            "the shared log grew by no card of the copy's"
        );
        assert!(
            !log_after.contains(copy_anns[0].id.as_str()),
            "the copy's card is not in the shared log"
        );
        // The plan then settles ownership: original keeps its card.
        let mut texts = vec![
            ("Cars.md".to_owned(), md.clone()),
            ("Cars copy.md".to_owned(), md.clone()),
        ];
        assert!(plan_once(&mut b, &mut texts));
        assert_eq!(b.annotations("Cars.md").len(), 1);
        // The copy's own highlight stays in its own (minted) log and
        // shows there: the person made it in the copy, under the copy's
        // own id, never under the shared one. The shared log's card
        // stays with the original above.
        assert_eq!(b.annotations("Cars copy.md").len(), 1);
        let mint_id = copy_anns[0].note_id.clone();
        assert!(
            b.log_snapshots().iter().any(|l| l.id == mint_id),
            "the copy's log is preserved"
        );
        let ids_after: Vec<Option<delu_annot::NoteId>> = texts
            .iter()
            .map(|(p, _)| b.note_id_at(p).map(delu_annot::NoteId::new))
            .collect();
        assert!(
            Bridge::repair_problems(
                &b.log_states(),
                &ids_after,
                &b.repair_remembered,
                &b.repair_planned,
                &[],
            )
            .is_empty(),
            "remembered: no further plan until something moves"
        );
    }

    /// The real-app case: the original (with a question) is copied twice
    /// with times preserved (`cp -p` equalizes them here; Finder may or
    /// may not). The original must keep the id and its card, byte for
    /// byte, and stripping the copies in the mirror must write no log
    /// events (no false stale).
    #[test]
    fn finder_copies_with_equal_times_never_take_the_originals_id_or_card() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let text = "---\ndelu-id: 01M9XPQR080009Q59WX2PSCK49\n---\n# Inbox test three\n\nShops should open on Sundays.\n";
        std::fs::write(dir.join("Inbox test three.md"), text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Inbox test three.md".into(), text.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Inbox test three.md",
            Kind::Question,
            "Shops should open on Sundays.",
            "",
            "",
            "",
        )
        .unwrap();
        assert_eq!(b.annotations("Inbox test three.md").len(), 1);
        let log_before = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id.as_str() == "01M9XPQR080009Q59WX2PSCK49")
            .unwrap()
            .text;
        // Two copies arrive (equal mtimes stand in for cp -p/Finder).
        for copy in ["Inbox test three copy.md", "Inbox test three copy 2.md"] {
            std::fs::write(dir.join(copy), text).unwrap();
            b.sync_note(copy, text).unwrap();
        }
        // Stripping the copies in the mirror wrote no log events and
        // marked nothing stale.
        let log_after_sync = b
            .log_snapshots()
            .into_iter()
            .find(|l| l.id.as_str() == "01M9XPQR080009Q59WX2PSCK49")
            .unwrap()
            .text;
        assert_eq!(
            log_after_sync, log_before,
            "no events from id-line stripping"
        );
        // Plan over equal-modified snapshots, copies first.
        let snapshots = b.log_snapshots();
        let notes_snap: Vec<delu_core::NoteSnapshot> = [
            "Inbox test three copy 2.md",
            "Inbox test three copy.md",
            "Inbox test three.md",
        ]
        .iter()
        .map(|p| delu_core::NoteSnapshot {
            path: VaultPath::new(p).unwrap(),
            text: text.to_string(),
            modified: 100,
        })
        .collect();
        let plan = delu_core::plan_repairs(&notes_snap, &snapshots);
        b.apply_repair_plan(&plan).unwrap();
        let mut texts: Vec<(String, String)> = [
            "Inbox test three copy 2.md",
            "Inbox test three copy.md",
            "Inbox test three.md",
        ]
        .iter()
        .map(|p| (p.to_string(), text.to_string()))
        .collect();
        for (path, id) in b.drain_id_writes() {
            if let Some((_, t)) = texts.iter_mut().find(|(pp, _)| *pp == path) {
                *t = match id {
                    Some(id) => delu_md::frontmatter_set(t, "delu-id", &id),
                    None => delu_md::frontmatter_remove(t, "delu-id"),
                };
            }
        }
        for (path, t) in texts.iter() {
            b.sync_note(path, t).unwrap();
        }
        assert_eq!(
            b.annotations("Inbox test three.md").len(),
            1,
            "the original keeps its card"
        );
        assert_eq!(
            b.ws.note(&VaultPath::new("Inbox test three.md").unwrap())
                .unwrap()
                .id
                .as_ref()
                .map(delu_annot::NoteId::as_str),
            Some("01M9XPQR080009Q59WX2PSCK49")
        );
        assert!(b.annotations("Inbox test three copy.md").is_empty());
        assert!(b.annotations("Inbox test three copy 2.md").is_empty());
        // The original file on disk is byte for byte what it was.
        assert_eq!(
            std::fs::read_to_string(dir.join("Inbox test three.md")).unwrap(),
            text
        );
    }

    /// Moving an annotated note to another top folder carries its log with
    /// it: the note's comments (the question and the owner's own comment)
    /// are read back in the new top, and the old top's log is gone.
    #[test]
    fn moving_a_note_to_another_top_folder_keeps_its_comments() {
        let root_a = delu_doc::test_dir::test_dir("delu-bridge-a");
        let root_b = delu_doc::test_dir::test_dir("delu-bridge-b");
        let mut a = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(root_a.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        a.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let spliced = delu_md::frontmatter_set(
            ESSAY,
            "delu-id",
            a.ws.note(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .id
                .as_ref()
                .unwrap()
                .as_str(),
        );
        a.annotate_user(
            "Cars.md",
            Kind::Comment,
            "Everyone hates parking",
            "",
            "",
            "I disagree, see the survey on page two",
        )
        .unwrap();
        assert_eq!(a.annotations("Cars.md").len(), 2);
        let did = delu_md::frontmatter_get(&spliced, "delu-id")
            .unwrap()
            .to_string();
        drop(a);
        // The saved note (with its delu-id line) is in the old top; the app's
        // cross-top move (`Store::move_across`) takes it to the new top.
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::write(root_a.join("Cars.md"), &spliced).unwrap();
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        let mut sb = delu_doc::store::Store::open_at(root_b.clone()).unwrap();
        let entry = sa
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .unwrap()
            .id;
        sa.move_across(&mut sb, &entry, None, delu_doc::store::Place::Before(None))
            .unwrap();
        assert!(
            root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl"))
                .exists(),
            "the move never deletes: the old log stays until a later open clears it"
        );
        drop((sa, sb));
        let mut sa = delu_doc::store::Store::open_at(root_a.clone()).unwrap();
        sa.settle_move_records();
        assert!(
            !root_a
                .join(".delu/annotations")
                .join(format!("{did}.jsonl"))
                .exists(),
            "and the settle at that open cleared it, verified in the target"
        );
        let moved_text = std::fs::read_to_string(root_b.join("Cars.md")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), moved_text.clone())],
                Some(root_b.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.sync_note("Cars.md", &moved_text).unwrap();
        let cards = b.annotations("Cars.md");
        assert_eq!(cards.len(), 2, "both comments read back in the new top");
        assert!(
            cards
                .iter()
                .any(|c| c.body == "I disagree, see the survey on page two"),
            "{cards:?}"
        );
    }

    /// The line is written when a note gets its first comment, the
    /// person's or Delu's (owner's rule): a stored automatic card
    /// queues exactly that one line through the same queue; a second
    /// card and the person's own comment after it queue nothing more.
    #[test]
    fn a_first_card_writes_the_line_once() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let id = b.note_id_at("Cars.md").expect("a minted id");
        let writes = b.drain_id_writes();
        assert_eq!(
            writes,
            vec![("Cars.md".to_owned(), Some(id.clone()))],
            "the first stored card queues exactly the one line: {writes:?}"
        );
        assert_eq!(
            delu_md::frontmatter_get(
                b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
                "delu-id"
            )
            .unwrap(),
            id
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        assert!(
            b.drain_id_writes().is_empty(),
            "the person's comment after the first card queues nothing more"
        );
        // A second check with another stored card queues nothing either.
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        assert!(
            b.drain_id_writes().is_empty(),
            "a second card adds no second write"
        );
        // Syncing again (the file now carries it) queues nothing more.
        b.sync_note("Cars.md", &delu_md::frontmatter_set(ESSAY, "delu-id", &id))
            .unwrap();
        assert!(b.drain_id_writes().is_empty());
    }

    /// Trash and restore: the note leaves the mirror, then the same file
    /// (id in its frontmatter) comes back — its cards come with it, and a
    /// different note at the same path while it was gone got none of them.
    #[test]
    fn a_restored_note_gets_its_cards_back() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let with_id_text =
            b.ws.text(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .to_owned();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        b.remove_note("Cars.md").unwrap();
        assert!(b.annotations("Cars.md").is_empty());
        b.sync_note("Cars.md", &with_id_text).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1, "restored with its card");
    }

    /// A rename outside the app (the watcher reports a create at the new
    /// path, the removal after): the file carries no delu-id yet, so the
    /// mirror shows nothing at the new path until the repair plan (run
    /// here directly) adopts the orphan log by its quote; the removal of
    /// the old path does not take the card with it.
    #[test]
    fn a_rename_outside_the_app_is_recovered_by_the_plan() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        b.sync_note("Autos.md", ESSAY).unwrap();
        b.remove_note("Cars.md").unwrap();
        assert!(
            b.annotations("Autos.md").is_empty(),
            "not adopted by text: a same-text recreate must look the same"
        );
        b.repair_now().unwrap();
        b.sync_note("Autos.md", ESSAY).unwrap();
        assert_eq!(
            b.annotations("Autos.md").len(),
            1,
            "the plan adopts the orphan log at the new path"
        );
        assert!(b.annotations("Cars.md").is_empty());
    }

    /// Article 7, byte for byte: starting, opening every note, an
    /// automatic check, syncing, quitting and restarting change no
    /// note file (bytes and modification time). The card's identity
    /// lives in `.delu` (log plus home record); the person's first own
    /// comment then adds exactly the one `delu-id:` line.
    #[test]
    fn starting_opening_checking_and_quitting_change_no_note_file() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let other = "# Other\n\nSome other words entirely here.\n";
        std::fs::write(dir.join("Cars.md"), ESSAY).unwrap();
        std::fs::write(dir.join("Other.md"), other).unwrap();
        let stamp =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for name in ["Cars.md", "Other.md"] {
            std::fs::File::options()
                .write(true)
                .open(dir.join(name))
                .unwrap()
                .set_modified(stamp)
                .unwrap();
        }
        let snapshot = |dir: &std::path::Path| -> Vec<(String, Vec<u8>, std::time::SystemTime)> {
            ["Cars.md", "Other.md"]
                .iter()
                .map(|n| {
                    let p = dir.join(n);
                    (
                        n.to_string(),
                        std::fs::read(&p).unwrap(),
                        std::fs::metadata(&p).unwrap().modified().unwrap(),
                    )
                })
                .collect()
        };
        let before = snapshot(&dir);
        {
            let mut b = with_mock(
                Bridge::open(
                    &[
                        ("Cars.md".into(), ESSAY.into()),
                        ("Other.md".into(), other.into()),
                    ],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
            b.sync_note("Other.md", other).unwrap();
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            assert_eq!(b.annotations("Cars.md").len(), 1, "the card landed");
            // The first stored card queues exactly the one line; neither
            // start, open nor sync queued anything.
            let writes = b.drain_id_writes();
            assert_eq!(writes.len(), 1, "{writes:?}");
            assert_eq!(writes[0].0, "Cars.md");
            assert!(writes[0].1.is_some());
            // Quit and restart (the queued splice was never applied).
        }
        {
            let mut b = with_mock(
                Bridge::open(
                    &[
                        ("Cars.md".into(), ESSAY.into()),
                        ("Other.md".into(), other.into()),
                    ],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            assert_eq!(
                b.annotations("Cars.md").len(),
                1,
                "after the restart the card is found by its .delu identity"
            );
            assert!(b.drain_id_writes().is_empty(), "opening queues nothing");
        }
        assert_eq!(
            snapshot(&dir),
            before,
            "bytes and modification times unchanged until the splice (Article 7)"
        );
        // The person's own comment queues the same one line (the restart
        // bridge above dropped the queued splice with the session).
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), ESSAY.into()),
                    ("Other.md".into(), other.into()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        let writes = b.drain_id_writes();
        assert_eq!(writes.len(), 1, "{writes:?}");
        let (path, id) = &writes[0];
        assert_eq!(path, "Cars.md");
        let id = id.as_deref().expect("the note id");
        // Apply it as glue does, through the store.
        let mut store = delu_doc::store::Store::open_at(dir.clone()).unwrap();
        let entry = store
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .expect("the entry");
        assert!(store.set_note_id(&entry.id, Some(id)).unwrap());
        drop(store);
        let after = std::fs::read_to_string(dir.join("Cars.md")).unwrap();
        assert_eq!(
            after,
            delu_md::frontmatter_set(ESSAY, "delu-id", id),
            "exactly the one line added, the rest byte for byte"
        );
        assert_eq!(after.matches("delu-id:").count(), 1);
        // The line alone does not make the note look edited: its
        // modification time is the one from before the splice.
        let mtime = std::fs::metadata(dir.join("Cars.md"))
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(mtime, 1_700_000_000, "the splice restored the file time");
        drop(b);
    }

    /// Blocking case (review P2, at restart): a note with the person's
    /// comment is deleted outside the app and a different note takes its
    /// path. The old log must not show on the new note — a path alone
    /// proves nothing — and the person's first action on the new note
    /// mints a new id; the old log stays untouched on disk.
    #[test]
    fn path_reuse_after_restart_shows_nothing_and_mints_a_new_id() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let a_text = "# A\n\nA OWNER BODY words here.\n";
        std::fs::write(dir.join("Cars.md"), a_text).unwrap();
        let a_id;
        {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), a_text.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.annotate_user("Cars.md", Kind::Highlight, "A OWNER BODY", "", "", "")
                .unwrap();
            a_id = b.note_id_at("Cars.md").unwrap();
            assert_eq!(b.annotations("Cars.md").len(), 1);
        }
        let a_log = std::fs::read(dir.join(format!(".delu/annotations/{a_id}.jsonl"))).unwrap();
        // A is deleted outside the app; B takes the path, no line.
        let b_text = "# B\n\nTotally different note.\n";
        std::fs::remove_file(dir.join("Cars.md")).unwrap();
        std::fs::write(dir.join("Cars.md"), b_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), b_text.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        assert_eq!(
            b.annotations("Cars.md").len(),
            0,
            "nothing of the old log shows on the new note"
        );
        assert_eq!(b.note_id_at("Cars.md"), None);
        b.annotate_user("Cars.md", Kind::Highlight, "Totally different", "", "", "")
            .unwrap();
        let writes = b.drain_id_writes();
        assert_eq!(writes.len(), 1, "{writes:?}");
        assert_eq!(writes[0].0, "Cars.md");
        assert_ne!(
            writes[0].1.as_deref(),
            Some(a_id.as_str()),
            "the first action on the new note mints a new id"
        );
        assert_eq!(
            std::fs::read(dir.join("Cars.md")).unwrap(),
            b_text.as_bytes(),
            "the file itself is untouched until the splice is applied"
        );
        assert_eq!(
            std::fs::read(dir.join(format!(".delu/annotations/{a_id}.jsonl"))).unwrap(),
            a_log,
            "the old log is untouched on disk"
        );
        drop(b);
    }

    /// Review P2 while running: the path is reused under the open app.
    /// The watcher sync must evict the old identity at once — the cards
    /// must not wait for a restart to (wrongly) appear.
    #[test]
    fn path_reuse_while_running_evicts_the_old_identity_at_sync() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let a_text = "# A\n\nA OWNER BODY words here.\n";
        std::fs::write(dir.join("Cars.md"), a_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), a_text.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user("Cars.md", Kind::Highlight, "A OWNER BODY", "", "", "")
            .unwrap();
        let a_id = b.note_id_at("Cars.md").unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        // Deleted and replaced outside the app; the watcher syncs B.
        let b_text = "# B\n\nTotally different note.\n";
        std::fs::remove_file(dir.join("Cars.md")).unwrap();
        std::fs::write(dir.join("Cars.md"), b_text).unwrap();
        b.sync_note("Cars.md", b_text).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            0,
            "the old cards vanish at sync, not at restart"
        );
        assert_eq!(b.note_id_at("Cars.md"), None);
        b.annotate_user("Cars.md", Kind::Highlight, "Totally different", "", "", "")
            .unwrap();
        let writes = b.drain_id_writes();
        assert!(
            writes
                .iter()
                .any(|(p, i)| p == "Cars.md" && i.as_deref() != Some(a_id.as_str()) && i.is_some()),
            "a new id is minted for the new note: {writes:?}"
        );
        drop(b);
    }

    /// Review probe: a 12+ character template line shared across the
    /// library must not carry a deleted note's log to a different note
    /// — at a different path a quote never counts, and at the same
    /// path a boilerplate quote (also in another note) does not count
    /// either. Later, when it is the only note carrying the line, the
    /// surviving 40-character quote is evidence again (a shorter one
    /// would not be: see `adoption_quote_ok`).
    #[test]
    fn a_template_quote_never_carries_a_log_inside_the_library() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let template = "Pack my box with five dozen liquor jugs.";
        let a_text = format!("# A\n\n{template}\nThe rest is A's own.\n");
        let c_text = format!("# C\n\n{template}\nC has the same boilerplate.\n");
        let c_clean = "# C\n\nC without the template line.\n";
        let b_text = format!("# B\n\n{template}\nB is a different note.\n");
        for (name, text) in [
            ("Cars.md", &a_text),
            ("Other.md", &c_text),
            ("Autos.md", &b_text),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let a_id;
        {
            let mut b = with_mock(
                Bridge::open(
                    &[
                        ("Cars.md".into(), a_text.clone()),
                        ("Other.md".into(), c_text.clone()),
                        ("Autos.md".into(), b_text.clone()),
                    ],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.annotate_user("Cars.md", Kind::Highlight, template, "", "", "")
                .unwrap();
            a_id = b.note_id_at("Cars.md").unwrap();
            assert_eq!(b.annotations("Cars.md").len(), 1);
        }
        let a_log = std::fs::read(dir.join(format!(".delu/annotations/{a_id}.jsonl"))).unwrap();
        // Restart: B at another path and C at its own path must not
        // inherit A's log through the shared template sentence.
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), a_text.clone()),
                    ("Other.md".into(), c_text.clone()),
                    ("Autos.md".into(), b_text.clone()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        assert_eq!(b.annotations("Cars.md").len(), 1, "A keeps its log");
        assert_eq!(b.annotations("Autos.md").len(), 0, "B inherits nothing");
        assert_eq!(b.annotations("Other.md").len(), 0, "C inherits nothing");
        // Same path, replaced while running: the template is boilerplate
        // (C has it too), so it proves nothing — and the eviction writes
        // nothing to A's old log.
        let b2_text = format!("# B2\n\n{template}\nA new note at A's path.\n");
        std::fs::write(dir.join(".tmp-b2"), &b2_text).unwrap();
        std::fs::rename(dir.join(".tmp-b2"), dir.join("Cars.md")).unwrap();
        b.sync_note("Cars.md", &b2_text).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            0,
            "boilerplate at the same path proves nothing"
        );
        assert_eq!(
            std::fs::read(dir.join(format!(".delu/annotations/{a_id}.jsonl"))).unwrap(),
            a_log,
            "the evicted log is byte-identical: no detached event, no marker"
        );
        // Once no other note carries the line, the surviving quote (40
        // characters, unique) is evidence again.
        std::fs::write(dir.join("Other.md"), c_clean).unwrap();
        b.sync_note("Other.md", c_clean).unwrap();
        let b_clean = "# B\n\nB without the template line either.\n";
        std::fs::write(dir.join("Autos.md"), b_clean).unwrap();
        b.sync_note("Autos.md", b_clean).unwrap();
        b.sync_note("Cars.md", &b2_text).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            1,
            "a 40-character unique quote at the same path re-ties the log"
        );
        // Re-adoption is the note proving itself again, so its own
        // session maintenance may reanchor (the mirror line shifts
        // offsets) — but nothing new is authored into the log: every
        // added event is a reanchor of an existing card.
        let after_log =
            std::fs::read_to_string(dir.join(format!(".delu/annotations/{a_id}.jsonl"))).unwrap();
        let before_ids: std::collections::HashSet<String> =
            delu_annot::parse_jsonl(&String::from_utf8_lossy(&a_log))
                .events
                .iter()
                .map(|e| e.event_id().to_string())
                .collect();
        for e in delu_annot::parse_jsonl(&after_log).events {
            if !before_ids.contains(e.event_id().as_str()) {
                assert!(
                    matches!(e, delu_annot::Event::Reanchored { .. }),
                    "only reanchors were appended on re-adoption: {e:?}"
                );
            }
        }
        drop(b);
    }

    /// TMPL-S (round 9): a note is deleted while the app runs and a new note
    /// is made at its path from the same template, carrying only the long
    /// template quote. Uniqueness at that moment is not evidence (the other
    /// copy is gone), so nothing may be shown and the old log stays
    /// untouched; the exact note restored at the path gets its card back by
    /// its whole text, never by the quote.
    #[test]
    fn a_template_at_a_deleted_notes_path_never_adopts_by_quote() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let template = "Please add agenda items below, with owners and due dates.";
        let old_text = format!("# Standup\n\n{template}\n\nYesterday: shipped the parser.\n");
        std::fs::write(dir.join("Standup.md"), &old_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Standup.md".into(), old_text.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user("Standup.md", Kind::Highlight, template, "", "", "")
            .unwrap();
        let id = b.note_id_at("Standup.md").expect("its id");
        assert_eq!(b.annotations("Standup.md").len(), 1);
        let log = std::fs::read(dir.join(format!(".delu/annotations/{id}.jsonl"))).unwrap();
        // Deleted (or trashed) while the app runs.
        b.remove_note("Standup.md").unwrap();
        assert!(b.annotations("Standup.md").is_empty());
        assert!(
            b.gone_ids.contains(&NoteId::new(id.as_str())),
            "the removal is remembered: {:?}",
            b.gone_ids
        );
        let new_text = format!("# Standup\n\n{template}\n\nToday: nothing yet.\n");
        // A new file, as a recreated note is (a truncating write would keep
        // the old file identity and prove the old note by it).
        std::fs::remove_file(dir.join("Standup.md")).unwrap();
        std::fs::write(dir.join("Standup.md"), &new_text).unwrap();
        b.sync_note("Standup.md", &new_text).unwrap();
        assert!(
            b.annotations("Standup.md").is_empty(),
            "a long template quote alone adopts nothing for a note seen gone"
        );
        b.repair_now().unwrap();
        b.sync_note("Standup.md", &new_text).unwrap();
        assert!(
            b.annotations("Standup.md").is_empty(),
            "and repair moves nothing there either"
        );
        assert_eq!(
            std::fs::read(dir.join(format!(".delu/annotations/{id}.jsonl"))).unwrap(),
            log,
            "the old log is untouched"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Standup.md")).unwrap(),
            new_text,
            "the new note file is untouched"
        );
        // The exact note comes back at the path: same whole text.
        std::fs::write(dir.join("Standup.md"), &old_text).unwrap();
        b.sync_note("Standup.md", &old_text).unwrap();
        assert_eq!(
            b.annotations("Standup.md").len(),
            1,
            "the restored note (same whole text) gets its card back"
        );
        assert_eq!(b.note_id_at("Standup.md").as_deref(), Some(id.as_str()));
        assert_eq!(
            std::fs::read_to_string(dir.join("Standup.md")).unwrap(),
            old_text,
            "restoring wrote no note file"
        );
        drop(b);
    }

    /// One surviving long quote is not enough when the log has another open
    /// card: adoption must hold every open card's quote that can be judged.
    #[test]
    fn adoption_needs_every_open_cards_quote() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let q1 = "The tram line on Fourth Street should run every ten minutes.";
        let q2 = "Parking minimums make every new building wider than its street.";
        let old_text = format!("# Transit\n\n{q1}\n\n{q2}\n");
        std::fs::write(dir.join("Transit.md"), &old_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Transit.md".into(), old_text.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user("Transit.md", Kind::Highlight, q1, "", "", "")
            .unwrap();
        b.annotate_user("Transit.md", Kind::Highlight, q2, "", "", "")
            .unwrap();
        let id = b.note_id_at("Transit.md").expect("its id");
        assert_eq!(b.annotations("Transit.md").len(), 2);
        b.remove_note("Transit.md").unwrap();
        // Only the long, unique first quote survives.
        let partial = format!("# Transit\n\n{q1}\n\nA different second paragraph.\n");
        std::fs::remove_file(dir.join("Transit.md")).unwrap();
        std::fs::write(dir.join("Transit.md"), &partial).unwrap();
        b.sync_note("Transit.md", &partial).unwrap();
        assert!(
            b.annotations("Transit.md").is_empty(),
            "a missing open quote blocks adoption, however unique the survivor"
        );
        // Both are back: the whole open set is there.
        std::fs::write(dir.join("Transit.md"), &old_text).unwrap();
        b.sync_note("Transit.md", &old_text).unwrap();
        assert_eq!(b.annotations("Transit.md").len(), 2);
        assert_eq!(b.note_id_at("Transit.md").as_deref(), Some(id.as_str()));
        drop(b);
    }

    /// Evidence holds across the shapes a note legitimately changes in:
    /// edited in place by another editor (same file), replaced by a
    /// safe-save editor (new file, quote survives), renamed in Finder
    /// (same file, new path), case-only rename, and a git checkout
    /// there and back. The cards stay; no file changes.
    #[test]
    fn evidence_holds_across_edit_replace_rename_and_checkout() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let a_text = "# A\n\nA OWNER BODY words here.\n";
        std::fs::write(dir.join("Cars.md"), a_text).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), a_text.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.annotate_user("Cars.md", Kind::Highlight, "A OWNER BODY", "", "", "")
            .unwrap();
        let a_id = b.note_id_at("Cars.md").unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        // Edited in place by another editor (same file identity).
        let edited = "# A\n\nA OWNER BODY words here, plus more.\n";
        std::fs::write(dir.join("Cars.md"), edited).unwrap();
        b.sync_note("Cars.md", edited).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1, "same file: kept");
        assert_eq!(b.note_id_at("Cars.md").as_deref(), Some(a_id.as_str()));
        // Safe-save replace (new file) with the quote surviving.
        let replaced = "# A\n\nA OWNER BODY words here, rewritten.\n";
        std::fs::write(dir.join(".tmp-save"), replaced).unwrap();
        std::fs::rename(dir.join(".tmp-save"), dir.join("Cars.md")).unwrap();
        b.sync_note("Cars.md", replaced).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1, "quote evidence: kept");
        // Git checkout away (different text, replaced file) and back.
        let other = "# Other branch\n\nWords from another version.\n";
        std::fs::write(dir.join(".tmp-co"), other).unwrap();
        std::fs::rename(dir.join(".tmp-co"), dir.join("Cars.md")).unwrap();
        b.sync_note("Cars.md", other).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            0,
            "the other version shows nothing of the log"
        );
        std::fs::write(dir.join(".tmp-co"), replaced).unwrap();
        std::fs::rename(dir.join(".tmp-co"), dir.join("Cars.md")).unwrap();
        b.sync_note("Cars.md", replaced).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            1,
            "checkout back: the fingerprint (or quote) re-ties it"
        );
        // Finder rename (same file), then case-only rename. The watcher
        // removes the old path and syncs the new one.
        std::fs::rename(dir.join("Cars.md"), dir.join("Autos.md")).unwrap();
        let _ = b.remove_note("Cars.md");
        b.sync_note("Autos.md", replaced).unwrap();
        assert_eq!(b.annotations("Autos.md").len(), 1, "renamed: kept");
        assert_eq!(b.note_id_at("Autos.md").as_deref(), Some(a_id.as_str()));
        // Renamed and edited outside the app, the file identity kept
        // (edited in place): still the same note by its file.
        let renamed_edited = format!("{replaced}An outside edit, same file.\n");
        std::fs::write(dir.join("Autos.md"), &renamed_edited).unwrap();
        b.sync_note("Autos.md", &renamed_edited).unwrap();
        assert_eq!(
            b.annotations("Autos.md").len(),
            1,
            "renamed and edited, same file: kept by file identity"
        );
        std::fs::rename(dir.join("Autos.md"), dir.join("autos.md")).unwrap();
        let _ = b.remove_note("Autos.md");
        b.sync_note("autos.md", &renamed_edited).unwrap();
        assert_eq!(b.annotations("autos.md").len(), 1, "case-only rename: kept");
        assert_eq!(
            std::fs::read_to_string(dir.join("autos.md")).unwrap(),
            renamed_edited,
            "no file was written by any of this"
        );
        assert!(
            b.drain_id_writes().is_empty() || {
                // Own-action queue from the first annotate may still hold the
                // original splice; it names the original path, never a write
                // beyond the one line.
                let w = b.drain_id_writes();
                w.iter().all(|(p, _)| p == "Cars.md") && w.len() == 1
            }
        );
        drop(b);
    }

    /// A check that stores no card (the note went away while it ran)
    /// queues no line and changes no file.
    #[test]
    fn a_check_with_no_card_leaves_bytes_and_queue_untouched() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        std::fs::write(dir.join("Cars.md"), ESSAY).unwrap();
        let stamp =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(dir.join("Cars.md"))
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.remove_note("Cars.md").unwrap();
        let out = b.finish(run, result).unwrap();
        assert!(out.created().is_empty(), "nothing was stored");
        assert!(b.drain_id_writes().is_empty(), "no line queued");
        assert_eq!(std::fs::read_to_string(dir.join("Cars.md")).unwrap(), ESSAY);
        let mtime = std::fs::metadata(dir.join("Cars.md"))
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(mtime, 1_700_000_000, "the file time is untouched");
        drop(b);
    }

    /// Typing while a check runs: the first stored card queues the line,
    /// and the splice lands on the current file with the typed words
    /// intact — never mid-keystroke disturbance, exactly one line.
    /// After the splice, watcher syncs and editor undo of typing leave
    /// the card and the single line alone.
    #[test]
    fn typing_during_a_check_keeps_the_words_and_adds_one_line() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        std::fs::write(dir.join("Cars.md"), ESSAY).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        // The person types (autosaved) while the check is out: a new
        // paragraph at the end (the checked paragraphs stand).
        let edited = format!("{ESSAY}\nAnd a brand-new typed paragraph.\n");
        std::fs::write(dir.join("Cars.md"), &edited).unwrap();
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        let before_splice_mtime = std::fs::metadata(dir.join("Cars.md"))
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        b.finish(run, result).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1, "the card landed");
        let writes = b.drain_id_writes();
        assert_eq!(writes.len(), 1, "{writes:?}");
        let id = writes[0].1.clone().expect("the note id");
        let mut store = delu_doc::store::Store::open_at(dir.clone()).unwrap();
        let entry = store
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "Cars.md")
            .expect("the entry");
        assert!(store.set_note_id(&entry.id, Some(&id)).unwrap());
        drop(store);
        let after = std::fs::read_to_string(dir.join("Cars.md")).unwrap();
        assert_eq!(
            after,
            delu_md::frontmatter_set(&edited, "delu-id", &id),
            "typed words intact, exactly the one line added"
        );
        let mtime = std::fs::metadata(dir.join("Cars.md"))
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(mtime, before_splice_mtime, "the splice restored the time");
        // The watcher syncs the spliced file: nothing changes, nothing
        // is queued, the card stays.
        b.sync_note("Cars.md", &after).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        assert!(b.drain_id_writes().is_empty());
        // Editor undo of the typing (the buffer again lacks the line):
        // the mirror keeps exactly the one line and the card.
        std::fs::write(dir.join("Cars.md"), ESSAY).unwrap();
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1, "undo keeps the card");
        let mirror = b.text_of("Cars.md").unwrap();
        assert_eq!(mirror.matches("delu-id:").count(), 1);
        assert!(b.drain_id_writes().is_empty());
        drop(b);
    }

    /// The owner's closed list of moments that may add the one `delu-id:`
    /// line: the note's first comment (the person's or Delu's) and the
    /// person answering, keeping (Fair point) or dismissing a comment.
    /// Every other action on a beta.2 note still works and leaves the
    /// note's bytes and time alone.
    #[test]
    fn only_the_owner_listed_actions_queue_the_id_line() {
        const LEGACY: &str = "01M9XPQR080009Q59WX2PSCK01";
        /// A fresh beta.2 note (legacy `id:` line, a log named by it with
        /// the person's comment and one Delu card), opened and synced.
        fn fixture() -> (std::path::PathBuf, Bridge, AnnotationId, AnnotationId) {
            let dir = delu_doc::test_dir::test_dir("delu-bridge");
            std::fs::create_dir_all(dir.join(".delu/annotations")).unwrap();
            let text = format!("---\nid: {LEGACY}\n---\n{ESSAY}");
            std::fs::write(dir.join("Cars.md"), &text).unwrap();
            let stamp =
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
            std::fs::File::options()
                .write(true)
                .open(dir.join("Cars.md"))
                .unwrap()
                .set_modified(stamp)
                .unwrap();
            let event = |id: &str, kind: &str, by: &str, exact: &str, extra: &str| {
                format!(
                    "{{\"type\":\"created\",\"event_id\":\"EV{id}\",\"at\":10,\"annotation\":{{\"id\":\"{id}\",\"note_id\":\"{LEGACY}\",\"kind\":\"{kind}\",\"by\":\"{by}\",\"anchor\":{{\"exact\":\"{exact}\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":{}}},\"title\":\"t\",\"body\":\"b\",\"confidence\":\"high\",\"severity\":\"low\"{extra},\"at\":10}}}}\n",
                    exact.len()
                )
            };
            let log = event(
                "AOWN000000000000000001",
                "comment",
                "user",
                "Everyone hates parking",
                "",
            ) + &event(
                "AAIX000000000000000002",
                "assumption",
                "ai",
                "nobody has ever shown otherwise",
                ",\"state\":\"open\",\"model\":\"mock\"",
            );
            std::fs::write(dir.join(format!(".delu/annotations/{LEGACY}.jsonl")), log).unwrap();
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), text.clone())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.sync_note("Cars.md", &text).unwrap();
            let anns = b.annotations("Cars.md");
            let user = anns
                .iter()
                .find(|a| a.author == delu_annot::Author::User)
                .expect("the person's comment")
                .id
                .clone();
            let ai = anns
                .iter()
                .find(|a| a.author != delu_annot::Author::User)
                .expect("Delu's card")
                .id
                .clone();
            (dir, b, user, ai)
        }
        type Step = fn(&mut Bridge, &AnnotationId, &AnnotationId);
        // (name, the person's or Delu's action, does it queue the line?)
        let rows: &[(&str, Step, bool)] = &[
            (
                "comment",
                |b, _, _| {
                    b.annotate_user(
                        "Cars.md",
                        Kind::Comment,
                        "the argument is over now",
                        "",
                        "",
                        "new words",
                    )
                    .unwrap();
                },
                true,
            ),
            (
                "Delu's card",
                |b, _, _| {
                    let run = b.check_me("Cars.md").unwrap();
                    let client = b.client();
                    let result = drive(run.call(&*client)).unwrap();
                    b.finish(run, result).unwrap();
                },
                true,
            ),
            (
                "answer",
                |b, _, ai| {
                    b.start_reply("Cars.md", ai, "why?").unwrap();
                },
                true,
            ),
            (
                "keep (Fair point)",
                |b, _, ai| {
                    b.act("Cars.md", ai, Action::Accept).unwrap();
                },
                true,
            ),
            (
                "dismiss",
                |b, _, ai| {
                    b.act("Cars.md", ai, Action::Dismiss).unwrap();
                },
                true,
            ),
            (
                "pin",
                |b, _, ai| {
                    b.act("Cars.md", ai, Action::Pin).unwrap();
                },
                false,
            ),
            (
                "unpin",
                |b, _, ai| {
                    b.act("Cars.md", ai, Action::Unpin).unwrap();
                },
                false,
            ),
            (
                "keep here",
                |b, _, ai| {
                    b.act("Cars.md", ai, Action::KeepHere).unwrap();
                },
                false,
            ),
            (
                "edit",
                |b, user, _| {
                    b.edit("Cars.md", user, "changed").unwrap();
                },
                false,
            ),
            (
                "remove",
                |b, user, _| {
                    b.remove("Cars.md", user).unwrap();
                },
                false,
            ),
            (
                "reopen",
                |b, _, ai| {
                    b.reopen("Cars.md", ai).unwrap();
                },
                false,
            ),
            (
                "reattach",
                |b, user, _| {
                    b.reattach("Cars.md", user, "Everyone hates parking", "", "")
                        .unwrap();
                },
                false,
            ),
        ];
        for (name, step, queues) in rows {
            let (dir, mut b, user, ai) = fixture();
            let note = dir.join("Cars.md");
            let before = std::fs::read(&note).unwrap();
            let before_time = std::fs::metadata(&note).unwrap().modified().unwrap();
            step(&mut b, &user, &ai);
            let writes = b.drain_id_writes();
            if *queues {
                assert_eq!(writes.len(), 1, "{name}: {writes:?}");
                assert_eq!(writes[0].0, "Cars.md", "{name}");
                assert_eq!(
                    writes[0].1.as_deref(),
                    Some(LEGACY),
                    "{name}: the file's own id is the one queued"
                );
            } else {
                assert!(writes.is_empty(), "{name} queued a line: {writes:?}");
                assert_eq!(
                    std::fs::read(&note).unwrap(),
                    before,
                    "{name}: the note's bytes are untouched"
                );
                assert_eq!(
                    std::fs::metadata(&note).unwrap().modified().unwrap(),
                    before_time,
                    "{name}: the note's time is untouched"
                );
            }
            // Restart: the note keeps every card it had (the removed one
            // stays removed), the log is still found by the file's own id.
            let cards = |b: &Bridge| {
                let mut v: Vec<_> = b
                    .annotations("Cars.md")
                    .into_iter()
                    .map(|a| {
                        (
                            a.id.to_string(),
                            format!("{:?}", a.state),
                            a.body,
                            a.anchor.exact,
                            a.replies.iter().map(|r| r.body.clone()).collect::<Vec<_>>(),
                        )
                    })
                    .collect();
                v.sort_by(|x, y| x.0.cmp(&y.0));
                v
            };
            let in_session = cards(&b);
            drop(b);
            let text = std::fs::read_to_string(&note).unwrap();
            let mut again = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), text.clone())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            again.sync_note("Cars.md", &text).unwrap();
            assert_eq!(cards(&again), in_session, "{name}: cards after restart");
            assert!(!in_session.is_empty(), "{name}: the note keeps its log");
            if !*queues {
                assert_eq!(
                    std::fs::read(&note).unwrap(),
                    before,
                    "{name}: the note's bytes are untouched after restart"
                );
                assert_eq!(
                    std::fs::metadata(&note).unwrap().modified().unwrap(),
                    before_time,
                    "{name}: the note's time is untouched after restart"
                );
            }
            drop(again);
        }
    }

    /// A beta.2 library as that build wrote it: notes carrying `id:`
    /// lines (its identity key), logs named by those ids holding
    /// Delu's contradiction card, the person's own comment and a
    /// reply; a source note with an `id:` and no log; a third note
    /// never opened since. Opening it must lose nothing — cards,
    /// tensions and sources all resolve — and change no file.
    #[test]
    fn a_beta2_library_keeps_everything_and_changes_no_file() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let self_text = "---\nid: 01M9XPQR080009Q59WX2PSCK01\n---\n# Defence\n\nPick the dull tool and keep it for ten years. See [[Why I quit]].\n";
        let src_text = "---\nid: 01M9XPQR080009Q59WX2PSCK02\ncreated: 2026-09-19\n---\n# Why I quit\n\nI kept the tool for six weeks.\n";
        let third_text = "---\nid: 01M9XPQR080009Q59WX2PSCK03\n---\n# Third\n\nEveryone hates parking here too.\n";
        for (name, text) in [
            ("Defence.md", self_text),
            ("Why I quit.md", src_text),
            ("Third.md", third_text),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let stamp =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for name in ["Defence.md", "Why I quit.md", "Third.md"] {
            std::fs::File::options()
                .write(true)
                .open(dir.join(name))
                .unwrap()
                .set_modified(stamp)
                .unwrap();
        }
        let log = "\
{\"type\":\"created\",\"event_id\":\"EVOWN0000000000000001\",\"at\":10,\"annotation\":{\"id\":\"AOWN000000000000000001\",\"note_id\":\"01M9XPQR080009Q59WX2PSCK01\",\"kind\":\"comment\",\"by\":\"user\",\"anchor\":{\"exact\":\"Pick the dull tool and keep it for ten years.\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":44},\"title\":\"mine\",\"body\":\"my own words\",\"confidence\":\"high\",\"severity\":\"low\",\"at\":10}}\n\
{\"type\":\"created\",\"event_id\":\"EVAIX0000000000000002\",\"at\":11,\"annotation\":{\"id\":\"AAIX000000000000000002\",\"note_id\":\"01M9XPQR080009Q59WX2PSCK01\",\"kind\":\"contradiction\",\"by\":\"ai\",\"anchor\":{\"exact\":\"Pick the dull tool and keep it for ten years.\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":44},\"title\":\"Contradicts an earlier note\",\"body\":\"Both can be true.\",\"severity\":\"medium\",\"state\":\"open\",\"at\":11,\"model\":\"mock\",\"sources\":[{\"note_id\":\"01M9XPQR080009Q59WX2PSCK02\",\"block_id\":\"b1\",\"quote\":\"I kept the tool for six weeks.\"}]}}\n\
{\"type\":\"replied\",\"event_id\":\"EVREP0000000000000003\",\"at\":12,\"id\":\"AAIX000000000000000002\",\"reply\":{\"id\":\"AREP000000000000000003\",\"by\":\"user\",\"body\":\"my reply words\",\"at\":12}}\n";
        std::fs::create_dir_all(dir.join(".delu/annotations")).unwrap();
        std::fs::write(
            dir.join(".delu/annotations/01M9XPQR080009Q59WX2PSCK01.jsonl"),
            log,
        )
        .unwrap();
        let third_log = "{\"type\":\"created\",\"event_id\":\"EVTHR0000000000000004\",\"at\":13,\"annotation\":{\"id\":\"ATHR000000000000000004\",\"note_id\":\"01M9XPQR080009Q59WX2PSCK03\",\"kind\":\"comment\",\"by\":\"user\",\"anchor\":{\"exact\":\"Everyone hates parking here too.\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":34},\"title\":\"third mine\",\"body\":\"third words\",\"confidence\":\"high\",\"severity\":\"low\",\"at\":13}}\n";
        std::fs::write(
            dir.join(".delu/annotations/01M9XPQR080009Q59WX2PSCK03.jsonl"),
            third_log,
        )
        .unwrap();
        let texts: Vec<(String, String)> = [
            ("Defence.md", self_text),
            ("Why I quit.md", src_text),
            ("Third.md", third_text),
        ]
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
        .collect();
        let mut b =
            with_mock(Bridge::open(&texts, Some(dir.clone()), ReaderSettings::default()).unwrap());
        for (p, t) in &texts {
            b.sync_note(p, t).unwrap();
        }
        let anns = b.annotations("Defence.md");
        assert_eq!(anns.len(), 2, "own and Delu's cards there: {anns:?}");
        let contra = anns
            .iter()
            .find(|a| a.kind == delu_annot::Kind::Contradiction)
            .expect("the contradiction card is there");
        assert_eq!(contra.replies.len(), 1, "and the person's reply on it");
        assert_eq!(contra.replies[0].body, "my reply words");
        assert_eq!(
            b.annotations("Third.md").len(),
            1,
            "the never-opened note's own comment is there"
        );
        let (contras, keys) = b.contradictions();
        assert_eq!(contras.len(), 1, "one tension for the graph");
        assert_eq!(
            keys.get("01M9XPQR080009Q59WX2PSCK01").map(|k| k.as_str()),
            Some("Defence.md")
        );
        assert_eq!(
            keys.get("01M9XPQR080009Q59WX2PSCK02").map(|k| k.as_str()),
            Some("Why I quit.md"),
            "the source note resolves for the tension"
        );
        assert_eq!(
            b.note_title(&delu_annot::NoteId::new("01M9XPQR080009Q59WX2PSCK02")),
            Some(("Why I quit".to_owned(), Some("19 Sep".to_owned())))
        );
        for (name, _) in &texts {
            let p = dir.join(name);
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                texts.iter().find(|(n, _)| n == name).unwrap().1,
                "{name} unchanged"
            );
            let secs = std::fs::metadata(&p)
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            assert_eq!(secs, 1_700_000_000, "{name} time unchanged");
        }
        assert!(b.drain_id_writes().is_empty(), "opening queued no splice");
        // The person's next own action writes the modern line beside
        // the legacy one; the legacy line itself is never touched.
        b.annotate_user(
            "Defence.md",
            Kind::Highlight,
            "Pick the dull tool and keep it for ten years.",
            "",
            "",
            "",
        )
        .unwrap();
        let writes = b.drain_id_writes();
        assert_eq!(
            writes,
            vec![(
                "Defence.md".to_owned(),
                Some("01M9XPQR080009Q59WX2PSCK01".to_owned())
            )],
            "one own action queues the delu-id line: {writes:?}"
        );
        drop(b);
    }

    /// Blocking 1 (round 9): a beta.2 log whose note carries the legacy
    /// `id:` line, holding one card whose quote another note shares and one
    /// unique card. Before the planner read the same identity as the index,
    /// the log looked ownerless; adoption failed on the shared card, and the
    /// first repair moved the unique card into a minted `mv-` log (then the
    /// card stayed invisible). Two repairs must leave both cards on the note.
    #[test]
    fn a_beta2_log_keeps_its_cards_through_two_repairs() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        std::fs::create_dir_all(dir.join(".delu/annotations")).unwrap();
        let id = "01M9XPQR080009Q59WX2PSCK01";
        let shared = "Everyone hates parking in this town.";
        let unique = "Parking quotas are the reason trams lose.";
        let cars = format!("---\nid: {id}\n---\n# Cars\n\n{shared}\n\n{unique}\n");
        let other = "---\nid: 01M9XPQR080009Q59WX2PSCK02\n---\n# Other\n\nEveryone hates parking in this town.\n";
        std::fs::write(dir.join("Cars.md"), &cars).unwrap();
        std::fs::write(dir.join("Other.md"), other).unwrap();
        let event = |n: u32, kind: &str, by: &str, exact: &str| {
            format!(
                r#"{{"type":"created","event_id":"EV{n:02}","at":{n},"annotation":{{"id":"AN{n:02}","note_id":"{id}","kind":"{kind}","by":"{by}","model":"mock","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":0,"end":{len}}},"title":"t","body":"b","severity":"low","state":"open","replies":[],"at":{n},"updated_at":{n}}}}}"#,
                len = exact.chars().count()
            )
        };
        let log = format!(
            "{}\n{}\n",
            event(1, "comment", "user", shared),
            event(2, "contradiction", "ai", unique)
        );
        std::fs::write(dir.join(format!(".delu/annotations/{id}.jsonl")), log).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cars.md".into(), cars.clone()),
                    ("Other.md".into(), other.into()),
                ],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.sync_note("Cars.md", &cars).unwrap();
        b.sync_note("Other.md", other).unwrap();
        for round in 1..=2 {
            b.repair_now().unwrap();
            b.sync_note("Cars.md", &cars).unwrap();
            let anns = b.annotations("Cars.md");
            assert_eq!(anns.len(), 2, "round {round}: both cards stay: {anns:?}");
            assert!(
                anns.iter().any(|a| a.anchor.exact == unique),
                "round {round}: the unique card is not moved away"
            );
            assert!(
                anns.iter().any(|a| a.anchor.exact == shared),
                "round {round}: the shared card stays"
            );
        }
        // No mv- log was minted for this note.
        assert!(
            !std::fs::read_dir(dir.join(".delu/annotations"))
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("mv-")),
            "no card was moved into a minted log"
        );
    }

    /// A Finder rename before the person's first own action (automatic
    /// cards only, no line in the file, home naming the old path): the
    /// repair re-ties the cards by their quoted words at the new path —
    /// nothing is lost, the file is untouched.
    #[test]
    fn a_finder_rename_before_any_own_action_keeps_the_cards_by_repair() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        std::fs::write(dir.join("Cars.md"), ESSAY).unwrap();
        {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            assert_eq!(b.annotations("Cars.md").len(), 1);
        }
        std::fs::rename(dir.join("Cars.md"), dir.join("Autos.md")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Autos.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note("Autos.md", ESSAY).unwrap();
        assert_eq!(
            b.annotations("Autos.md").len(),
            1,
            "the card is re-tied by its quote at the renamed path"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Autos.md")).unwrap(),
            ESSAY,
            "the renamed file is byte for byte untouched"
        );
        assert!(b.drain_id_writes().is_empty());
    }

    /// The healthy case end to end at the mirror: a card is stored, the
    /// app splices the minted id into the file (simulated by syncing the
    /// spliced text), the app quits, and on reopen the card is there with
    /// nothing left to splice.
    #[test]
    fn a_healthy_card_survives_quit_and_reopen() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let spliced = {
            let mut b = with_mock(
                Bridge::open(
                    &[("Cars.md".into(), ESSAY.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            let run = b.check_me("Cars.md").unwrap();
            let client = b.client();
            let result = drive(run.call(&*client)).unwrap();
            b.finish(run, result).unwrap();
            // The first stored card queues the line (the owner's rule);
            // the id is minted under it in the mirror and in `.delu`.
            let minted = b.note_id_at("Cars.md").expect("mirror id minted");
            assert_eq!(
                b.drain_id_writes(),
                vec![("Cars.md".to_owned(), Some(minted.clone()))],
                "the first card queues exactly the one line"
            );
            let md =
                b.ws.text(&VaultPath::new("Cars.md").unwrap())
                    .unwrap()
                    .to_owned();
            assert!(md.contains(&format!("delu-id: {minted}")));
            md
        };
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), spliced.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        assert!(
            b.drain_id_writes().is_empty(),
            "nothing to splice after a clean quit"
        );
        b.sync_note("Cars.md", &spliced).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(anns.len(), 1);
        assert_eq!(anns[0].state, State::Open);
    }

    /// An author's own `id:` is never read as ours, changed, or removed:
    /// the first question mints a `delu-id:` beside it, and syncing the
    /// file as the author has it keeps the card reachable.
    #[test]
    fn an_authors_own_id_is_never_touched() {
        let md = delu_md::frontmatter_set(ESSAY, "id", "project-x");
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), md.clone())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        assert_eq!(
            b.ws.note(&VaultPath::new("Cars.md").unwrap()).unwrap().id,
            None
        );
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "Everyone hates parking",
            "",
            "",
            "",
        )
        .unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        let mirror = b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap();
        assert!(mirror.contains("\nid: project-x\n"), "{mirror:?}");
        let ours = delu_md::frontmatter_get(mirror, "delu-id").expect("beside it");
        assert!(delu_md::is_safe_note_id(&ours), "{ours}");
        let writes = b.drain_id_writes();
        assert_eq!(writes, vec![("Cars.md".to_owned(), Some(ours.clone()))]);
        // The file as the author still has it (no splice landed yet):
        // syncing it keeps the card reachable under the mirror's delu-id.
        b.sync_note("Cars.md", &md).unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
    }

    #[test]
    fn one_restored_text_restores_the_annotation_anchor() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let vp = VaultPath::new("Cars.md").unwrap();
        let original = b.ws.text(&vp).unwrap().to_owned();
        let before = b.annotations("Cars.md").into_iter().next().unwrap();
        let expected_anchor = on_quote(&original, &before).expect("the quote is in the text");
        assert_eq!(before.state, State::Open);

        let moved = original
            .replace("Everyone hates", "hates")
            .replace("argument is over now.", "argument is over now. Everyone");
        assert!(b.sync_note("Cars.md", &moved).unwrap());
        assert_ne!(
            b.annotations("Cars.md").into_iter().next().unwrap().state,
            State::Open,
            "the edit detached the annotation"
        );
        assert_eq!(
            b.history["Cars.md"].ring.len(),
            1,
            "one edit, one history entry"
        );

        assert!(b.sync_note("Cars.md", &original).unwrap());
        let after = b.annotations("Cars.md").into_iter().next().unwrap();
        assert_eq!(after.id, before.id);
        assert_eq!(after.state, State::Open, "one restore re-anchored it");
        assert_eq!(
            on_quote(&original, &after),
            Some(expected_anchor),
            "one restore re-anchored the same words"
        );
    }

    /// A sync that wrote the mirror but could not take the text in leaves it
    /// pending: the retry finds the text already there (the unchanged branch)
    /// and lands the missed anchor work instead of skipping it; closing the
    /// note tries it once more.
    #[test]
    fn a_pending_text_change_lands_on_the_next_sync_or_close() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let vp = VaultPath::new("Cars.md").unwrap();
        let text = b.ws.text(&vp).unwrap().to_owned();
        let id = b.annotations("Cars.md")[0].id.clone();
        let pending = |b: &mut Bridge| {
            b.pending_changes.insert(
                "Cars.md".to_owned(),
                PendingChange {
                    text: text_hash(&text),
                    before: None,
                    moves: Vec::new(),
                },
            );
        };
        // The log says detached while its words are still there, as an undone
        // edit leaves it: the restore by quote has real work to do.
        drive(b.ws.set_state(&vp, &id, State::Detached))
            .unwrap()
            .unwrap();
        pending(&mut b);
        assert!(
            !b.sync_note("Cars.md", &text).unwrap(),
            "the mirror already held the text"
        );
        assert!(
            b.pending_changes.is_empty(),
            "the retry landed the pending work"
        );
        assert_eq!(
            b.annotations("Cars.md")[0].state,
            State::Open,
            "the comment is back on its words"
        );
        // Closing the note is the last try: no sync, the pending entry lands.
        drive(b.ws.set_state(&vp, &id, State::Detached))
            .unwrap()
            .unwrap();
        pending(&mut b);
        b.flush_pending_changes();
        assert!(b.pending_changes.is_empty(), "the close landed it");
        assert_eq!(b.annotations("Cars.md")[0].state, State::Open);
    }

    #[test]
    fn dismissing_twice_offers_fewer_like_this() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        let made = b.finish(run, result).unwrap();
        let a = &made.created()[0];
        b.act("Cars.md", &a.id, Action::Dismiss).unwrap();
        assert!(!b.suggest_fewer(a.kind));
        b.reopen("Cars.md", &a.id).unwrap();
        b.act("Cars.md", &a.id, Action::Dismiss).unwrap();
        assert!(b.suggest_fewer(a.kind));
    }

    #[test]
    fn highlights_and_notes_go_to_the_sidecar_and_never_the_text() {
        let mut b = bridge();
        let before =
            b.ws.text(&VaultPath::new("Cars.md").unwrap())
                .unwrap()
                .to_owned();
        let h = b
            .annotate_user(
                "Cars.md",
                Kind::Highlight,
                "nobody has ever shown otherwise",
                "in any town, so the matter ",
                "",
                "",
            )
            .unwrap();
        let n = b
            .annotate_user(
                "Cars.md",
                Kind::Comment,
                "Everyone hates parking",
                "",
                " and nobody",
                "Not me.",
            )
            .unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(anns.len(), 2);
        assert!(anns.iter().all(|a| a.author == delu_annot::Author::User));
        assert_eq!(anns.iter().find(|a| a.id == n).unwrap().body, "Not me.");
        // the text gained only the minted id line (queued for the file):
        // not one author word changed
        assert_eq!(
            delu_md::frontmatter_remove(
                b.ws.text(&VaultPath::new("Cars.md").unwrap()).unwrap(),
                "delu-id"
            ),
            before
        );
        b.edit("Cars.md", &n, "Actually yes.").unwrap();
        b.remove("Cars.md", &h).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!((anns.len(), anns[0].body.as_str()), (1, "Actually yes."));
    }

    #[test]
    fn a_selection_with_formatting_is_refused_and_a_ai_note_cannot_be_edited() {
        let mut b = bridge();
        assert!(matches!(
            b.annotate_user("Cars.md", Kind::Highlight, "not in the note", "", "", ""),
            Err(BridgeError::NotFound)
        ));
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        let made = b.finish(run, result).unwrap();
        assert!(matches!(
            b.edit("Cars.md", &made.created()[0].id, "mine"),
            Err(BridgeError::Core(delu_core::Error::NotYours(_)))
        ));
    }

    #[test]
    fn a_highlight_detaches_when_its_text_goes_and_can_be_reattached() {
        let mut b = bridge();
        let h = b
            .annotate_user(
                "Cars.md",
                Kind::Highlight,
                "nobody has ever shown otherwise",
                "",
                "",
                "",
            )
            .unwrap();
        b.sync_note_with_map(
            "Cars.md",
            &ESSAY.replace("nobody has ever shown otherwise", "it is plain"),
            &[],
        )
        .unwrap();
        assert_eq!(b.annotations("Cars.md")[0].state, State::Detached);
        b.reattach("Cars.md", &h, "it is plain", "", "").unwrap();
        let a = &b.annotations("Cars.md")[0];
        assert_eq!(
            (a.state, a.anchor.exact.as_str()),
            (State::Open, "it is plain")
        );
    }

    #[test]
    fn undo_brings_the_anchors_back_with_the_text() {
        let mut b = bridge();
        let h = b
            .annotate_user(
                "Cars.md",
                Kind::Highlight,
                "nobody has ever shown otherwise",
                "",
                "",
                "",
            )
            .unwrap();
        let first = b.annotations("Cars.md")[0].anchor.clone();
        // typing into the phrase, a few keystrokes, so the anchor is rewritten or lost on the way
        let mut text = ESSAY.to_owned();
        for tail in [
            "nobody has ever shown",
            "nobody has ever",
            "nobody has",
            "gone",
        ] {
            text = ESSAY.replace("nobody has ever shown otherwise", tail);
            b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        }
        assert_ne!(b.annotations("Cars.md")[0].state, State::Open);
        // undo: the original text comes back
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        let a = &b.annotations("Cars.md")[0];
        assert_eq!(a.id, h);
        assert_eq!(a.state, State::Open);
        assert_eq!(
            (a.anchor.start, a.anchor.end, a.anchor.exact.as_str()),
            (first.start, first.end, "nobody has ever shown otherwise")
        );
        // redo: the typed text again, the highlight follows or waits, then undo again
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        assert_eq!(b.annotations("Cars.md")[0].state, State::Open);
    }

    #[test]
    fn undo_after_merging_a_paragraph_into_the_title_brings_the_anchors_back() {
        let mut b = bridge();
        let phrases = [
            "nobody has ever shown otherwise",
            "the argument is over now",
        ];
        for p in phrases {
            b.annotate_user("Cars.md", Kind::Highlight, p, "", "", "")
                .unwrap();
        }
        // and Delu's own margin notes
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        assert!(b.annotations("Cars.md").len() > 2);
        let before: Vec<_> = b
            .annotations("Cars.md")
            .iter()
            .map(|a| (a.id.clone(), a.anchor.start, a.anchor.end))
            .collect();
        // Backspace at the start of the paragraph: it joins the title
        let merged = ESSAY.replacen("# Cars\n\nEveryone", "# CarsEveryone", 1);
        b.sync_note_with_map("Cars.md", &merged, &[]).unwrap();
        // undo
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        let now = b.annotations("Cars.md");
        assert_eq!(now.len(), before.len());
        for a in &now {
            assert_eq!(a.state, State::Open, "{:?}", a.anchor.exact);
            assert!(before.contains(&(a.id.clone(), a.anchor.start, a.anchor.end)));
        }
    }

    #[test]
    fn a_sidecar_counted_from_the_body_never_rewrites_a_quote_on_undo() {
        // the seeded library's sidecars count from after the frontmatter: their spans name
        // other words in the mirror's text, and restoring them as they are would rewrite the quote
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let md = with_id(ESSAY, "Cars.md");
        let id = delu_md::frontmatter_get(&md, "delu-id").unwrap();
        let quote = "nobody has ever shown otherwise";
        let i = ESSAY.find(quote).unwrap();
        let event = format!(
            r#"{{"type":"created","event_id":"e1","at":1,"annotation":{{"id":"01JET5W3CQ8M2K4N6P7R9S0TZA","note_id":"{id}","kind":"contradiction","by":"ai","anchor":{{"exact":"{quote}","prefix":"","suffix":"","start":{i},"end":{}}},"title":"t","body":"b","severity":"medium","state":"open","replies":[],"at":1,"updated_at":1,"model":"m","sources":[]}}}}"#,
            i + quote.len()
        );
        let sidecar = dir.join(".delu/annotations");
        std::fs::create_dir_all(&sidecar).unwrap();
        std::fs::write(sidecar.join(format!("{id}.jsonl")), format!("{event}\n")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), ESSAY.into())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        assert_eq!(b.annotations("Cars.md").len(), 1);
        let merged = ESSAY.replacen("# Cars\n\nEveryone", "# CarsEveryone", 1);
        b.sync_note_with_map("Cars.md", &merged, &[]).unwrap();
        b.sync_note_with_map("Cars.md", ESSAY, &[]).unwrap();
        let now = b.annotations("Cars.md");
        assert_eq!(now[0].anchor.exact, quote);
        assert_eq!(now[0].state, State::Open);
    }

    /// QA log entry 21: "Detached (2)" whose quotes are the front matter (a selection mapped
    /// before it was counted). A quote is front matter only when a whole line of it is a whole
    /// line of the front matter. It is anchored again on the words after it; the reader's own
    /// notes without replies are deleted; whatever the author made or answered is detached,
    /// never deleted; the check is made once per note, kept in a sidecar.
    #[test]
    fn quotes_that_hold_the_front_matter_are_repaired_once() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let note = "---\ndelu-id: 01JET5W3CQ8M2K4N6P7R9S0TVX\nstatus: draft\ndraft: true\ntags:\n  - a\n  - cities\n---\n\nAlmost every new building arrives with a legal quota of parking spaces attached.\n\nSecond paragraph, which is fine.\n";
        let id = "01JET5W3CQ8M2K4N6P7R9S0TVX";
        let ev = |n: u32,
                  kind: &str,
                  by: &str,
                  exact: &str,
                  state: &str,
                  body: &str,
                  reply: bool| {
            let exact = exact.replace('\n', "\\n");
            let replies = if reply {
                r#"[{"id":"r1","by":"user","body":"yes","at":2}]"#
            } else {
                "[]"
            };
            format!(
                r#"{{"type":"created","event_id":"e{n}","at":{n},"annotation":{{"id":"01JET5W3CQ8M2K4N6P7R9S0TZ{n}","note_id":"{id}","kind":"{kind}","by":"{by}","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":3,"end":9}},"title":"t","body":"{body}","severity":"medium","state":"{state}","replies":{replies},"at":{n},"updated_at":{n},"model":"m","sources":[]}}}}"#
            )
        };
        let lines = [
            // the QA's: the end of the front matter into the body (AI, no reply)
            ev(
                1,
                "counterpoint",
                "ai",
                "S0TVX\nstatus: draft\ndraft: true\n---\n\nAlmost every new building arrives with a legal quota",
                "detached",
                "b",
                false,
            ),
            // the start of it, a user highlight: detached, never deleted
            ev(
                2,
                "highlight",
                "user",
                "---\nid: 01JET5W3CQ8M2K4N6P7R9S0TVX\nstatus:",
                "detached",
                "",
                false,
            ),
            // an author's margin note on it: kept
            ev(
                3,
                "comment",
                "user",
                "status: draft\ndraft: true",
                "open",
                "mine",
                false,
            ),
            // a quote of the body
            ev(
                4,
                "highlight",
                "user",
                "Second paragraph",
                "open",
                "",
                false,
            ),
            // an AI note with a reply of the author's, all front matter: detached, not deleted
            ev(
                5,
                "question",
                "ai",
                "id: 01JET5W3CQ8M2K4N6P7R9S0TVX\nstatus: draft",
                "open",
                "q",
                true,
            ),
            // an AI note with no reply, all front matter: deleted
            ev(
                6,
                "question",
                "ai",
                "id: 01JET5W3CQ8M2K4N6P7R9S0TVX\nstatus: draft",
                "open",
                "q",
                false,
            ),
            // stale quotes of the body that share only a piece of a line with the front matter
            ev(
                7,
                "assumption",
                "ai",
                "Parking is a tradeoff - a real one",
                "open",
                "q",
                false,
            ),
            ev(
                8,
                "assumption",
                "ai",
                "we keep draft: true until review",
                "open",
                "q",
                false,
            ),
        ];
        let sidecar = dir.join(".delu/annotations");
        std::fs::create_dir_all(&sidecar).unwrap();
        std::fs::write(sidecar.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        let open = || {
            with_mock(
                Bridge::open(
                    &[("Cars.md".into(), note.into())],
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            )
        };
        let mut b = open();
        assert_eq!(b.annotations("Cars.md").len(), 8);
        let stale: Vec<_> = b
            .annotations("Cars.md")
            .into_iter()
            .filter(|a| a.id.as_str().ends_with("Z7") || a.id.as_str().ends_with("Z8"))
            .collect();
        b.sync_note_with_map("Cars.md", note, &[]).unwrap();
        let now = b.annotations("Cars.md");
        let by = |n: u32| {
            now.iter()
                .find(|a| a.id.as_str().ends_with(&format!("Z{n}")))
                .cloned()
        };
        let a = by(1).expect("the one that reached into the body is kept");
        assert_eq!(
            a.anchor.exact,
            "Almost every new building arrives with a legal quota"
        );
        assert_eq!(a.state, State::Open);
        let h = by(2).expect("a user's highlight is never deleted");
        assert_eq!(h.state, State::Detached);
        let c = by(3).expect("an author's note is never deleted");
        assert_eq!((c.body.as_str(), c.state), ("mine", State::Detached));
        assert_eq!(by(4).unwrap().anchor.exact, "Second paragraph");
        let q = by(5).expect("an annotation with a reply is never deleted");
        assert_eq!((q.replies.len(), q.state), (1, State::Detached));
        assert!(by(6).is_none(), "the reader's own, with no reply, goes");
        // a line that only contains a piece of a front matter line is not front matter
        assert_eq!(by(7).as_ref(), Some(&stale[0]));
        assert_eq!(by(8).as_ref(), Some(&stale[1]));
        assert!(
            dir.join(".delu/repairs/front-quotes").join(id).exists(),
            "the check is kept in the sidecar"
        );
        // a new session: the mark is read, nothing is looked at, nothing is written
        drop(b);
        let log = sidecar.join(format!("{id}.jsonl"));
        let before_log = std::fs::read_to_string(&log).unwrap();
        // a quote of the same kind put in after the mark is not touched (once per note)
        let late = ev(
            9,
            "question",
            "ai",
            "id: 01JET5W3CQ8M2K4N6P7R9S0TVX\nstatus: draft",
            "open",
            "q",
            false,
        );
        std::fs::write(&log, format!("{before_log}{late}\n")).unwrap();
        let mut b = open();
        b.sync_note_with_map("Cars.md", note, &[]).unwrap();
        assert!(by_id(&b, 9).is_some(), "not checked again");
        assert!(past_front(note, "Second paragraph").is_none());
        assert!(
            past_front(note, "---").is_none(),
            "a rule alone is not front matter"
        );
        assert!(past_front(note, "status: draft\ndraft: true").is_some());
        let _ = std::fs::remove_dir_all(dir);

        fn by_id(b: &Bridge, n: u32) -> Option<Annotation> {
            b.annotations("Cars.md")
                .into_iter()
                .find(|a| a.id.as_str().ends_with(&format!("Z{n}")))
        }
    }

    #[test]
    fn quotes_find_their_text_again_when_no_history_remains() {
        let paras = [
            // One quote of 40+ characters: a note re-adopted after its text
            // went away needs one long unique quote among the open cards.
            "Alpha alpha alpha one, a sentence long enough to prove the note.",
            "Bravo bravo bravo two.",
            "Charlie charlie three.",
            "Delta delta delta four.",
            "Echo echo echo five.",
        ];
        let doc = format!("# Cars\n\n{}\n", paras.join("\n\n"));
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), doc.clone())],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        for p in paras {
            b.annotate_user("Cars.md", Kind::Highlight, p, "", "", "")
                .unwrap();
        }
        let merged = doc.replacen("# Cars\n\nAlpha", "# CarsAlpha", 1);
        b.sync_note_with_map("Cars.md", &merged, &[]).unwrap();
        b.sync_note_with_map("Cars.md", &merged, &[]).unwrap();
        // a longer detour whose earlier texts have no record of open notes
        b.sync_note("Cars.md", "# Cars\n\nGone.\n").unwrap();
        b.history.clear();
        b.sync_note("Cars.md", &doc).unwrap();
        let end = b.annotations("Cars.md");
        // Every quote found its text again. The Alpha note's block hash was
        // refreshed by the structural heading merge (spec I3), so this
        // no-history jump cut (delete everything, then restore) leaves it
        // Stale rather than Open; the sequential undo path recovers it
        // through the anchor history (the test above), and the other four
        // notes recover Open here.
        assert_eq!(end.len(), paras.len());
        for (ann, para) in end.iter().zip(paras) {
            assert_eq!(ann.anchor.exact, para, "the quote is anchored again");
        }
        assert_eq!(end[0].state, State::Stale);
        assert!(
            end[1..].iter().all(|a| a.state == State::Open),
            "{:?}",
            end.iter().map(|a| a.state).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_highlight_follows_an_edit_before_it() {
        let mut b = bridge();
        b.annotate_user(
            "Cars.md",
            Kind::Highlight,
            "nobody has ever shown otherwise",
            "",
            "",
            "",
        )
        .unwrap();
        let start = b.annotations("Cars.md")[0].anchor.start;
        b.sync_note("Cars.md", &ESSAY.replace("# Cars", "# Cars and more"))
            .unwrap();
        let a = &b.annotations("Cars.md")[0];
        assert_eq!(a.anchor.start, start + 9);
        assert_eq!(a.anchor.exact, "nobody has ever shown otherwise");
    }

    #[test]
    fn the_seed_library_has_a_contradiction_that_names_the_march_note() {
        let cars = include_str!("../../../../platforms/web/delu-library/Cities and cars.md");
        let march = include_str!("../../../../platforms/web/delu-library/Parking, March notes.md");
        let mut b = with_mock(
            Bridge::open(
                &[
                    ("Cities and cars.md".into(), cars.into()),
                    ("Parking, March notes.md".into(), march.into()),
                ],
                None,
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        let run = b.check_me("Cities and cars.md").unwrap();
        assert!(
            run.earlier().count() >= 1,
            "the March note is passed as an earlier block"
        );
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        let out = b.finish(run, result).unwrap();
        let c = out
            .created()
            .iter()
            .find(|a| a.kind == Kind::Contradiction)
            .expect("a contradiction");
        assert!(c.anchor.exact.contains("market will deliver"));
        let src = &c.sources[0];
        assert!(src.quote.contains("will not deliver"));
        assert_eq!(
            b.note_title(&src.note_id),
            Some(("Parking, March notes".to_owned(), Some("14 Mar".to_owned())))
        );
        assert_eq!(
            b.note_path(&src.note_id).as_deref(),
            Some("Parking, March notes.md")
        );
    }

    const PARA: &str = "Everyone hates parking and nobody has ever shown otherwise in any town, so the matter is settled for good and the argument is over now.";

    fn env(focused: bool, on_battery: bool, low_power: bool) -> EnvState {
        EnvState {
            focused,
            on_battery,
            low_power,
        }
    }

    const MORE: &str = "Meanwhile the evidence keeps piling up against that view. ";

    const PARA_A: &str = "Everyone hates parking and nobody has ever shown otherwise in any town so the matter is settled for good and the argument is over now for every street.";
    const PARA_B: &str = "The council voted to double every minimum beside the station last winter and the minutes say the mayor promised office rents would fall by spring for shoppers.";
    const PARA_C_EDITED: &str = "Shoppers keep circling the block three times before buying coffee because the prices on the corner garage rise every month and nobody posts the hourly rate in writing.";

    /// Three paragraphs under a heading, the last one edited and synced (dirty, not yet read):
    /// the paragraph a stale pre-sync index would read after B disappears.
    fn three_paras_edited() -> String {
        format!("# Cars\n\n{PARA_A}\n\n{PARA_B}\n\n{PARA_C_EDITED}\n")
    }

    /// Backspace at B's start merges B into A and the caret lands in the merged block. Leaving
    /// by B's pre-sync index must not read C at once; the finished text reads after the settle.
    #[test]
    fn merging_a_paragraph_does_not_read_the_next_one_at_once() {
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        b.sync_note("Cars.md", &three_paras_edited()).unwrap();
        let i = b
            .block_index_of("Cars.md", PARA_B)
            .expect("B before the merge");
        let merged = format!("# Cars\n\n{PARA_A}{PARA_B}\n\n{PARA_C_EDITED}\n");
        b.sync_note_with_map("Cars.md", &merged, &[]).unwrap();
        let now = now_ms();
        b.leave("Cars.md", Some(i), Some(PARA_B)).unwrap();
        assert!(
            b.tick_at(now, env(true, false, false)).is_empty(),
            "the merge must not read the next paragraph at once"
        );
        assert_eq!(
            b.tick_at(now + 20_000, env(true, false, false)).len(),
            1,
            "after the settle pause the finished text is read"
        );
    }

    /// Deleting the caret's paragraph puts the caret on the next block. Leaving by the deleted
    /// paragraph's index must not read that block at once; it reads after the settle.
    #[test]
    fn deleting_a_paragraph_does_not_read_the_next_one_at_once() {
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        b.sync_note("Cars.md", &three_paras_edited()).unwrap();
        let i = b
            .block_index_of("Cars.md", PARA_B)
            .expect("B before the delete");
        let without_b = format!("# Cars\n\n{PARA_A}\n\n{PARA_C_EDITED}\n");
        b.sync_note("Cars.md", &without_b).unwrap();
        let now = now_ms();
        b.leave("Cars.md", Some(i), Some(PARA_B)).unwrap();
        assert!(
            b.tick_at(now, env(true, false, false)).is_empty(),
            "the delete must not read the paragraph the caret landed on at once"
        );
        assert_eq!(
            b.tick_at(now + 20_000, env(true, false, false)).len(),
            1,
            "that paragraph reads after the settle pause"
        );
    }

    /// Undoing an Enter split merges the halves again. Leaving by the second half's pre-undo
    /// index must not read the next paragraph at once.
    #[test]
    fn undoing_a_split_does_not_read_the_next_one_at_once() {
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        let second = "minimum beside the station last winter and the minutes say the mayor promised office rents would fall by spring for shoppers.";
        let split = format!(
            "# Cars\n\n{PARA_A}\n\nThe council voted to double every\n\n{second}\n\n{PARA_C_EDITED}\n"
        );
        b.sync_note_with_map("Cars.md", &split, &[]).unwrap();
        let i = b
            .block_index_of("Cars.md", second)
            .expect("the second half before the undo");
        b.sync_note("Cars.md", &three_paras_edited()).unwrap();
        let now = now_ms();
        b.leave("Cars.md", Some(i), Some(second)).unwrap();
        assert!(
            b.tick_at(now, env(true, false, false)).is_empty(),
            "undoing a split must not read the next paragraph at once"
        );
        assert_eq!(
            b.tick_at(now + 20_000, env(true, false, false)).len(),
            1,
            "after the settle pause the finished text is read"
        );
    }

    /// The paragraph with `n` more sentences, as written into the note, and its text.
    fn written(b: &mut Bridge, n: usize) {
        b.sync_note("Cars.md", ESSAY).ok(); // opens the note as it was, so what follows counts as an edit
        let text = format!("{PARA} {}", MORE.repeat(n));
        b.sync_note("Cars.md", &ESSAY.replace(PARA, text.trim()))
            .unwrap();
        b.leave("Cars.md", None, Some(text.trim())).unwrap();
    }

    #[test]
    fn automatic_runs_wait_for_focus_and_power_and_check_me_does_not() {
        let mut b = bridge();
        let now = now_ms();
        written(&mut b, 1);
        assert!(
            b.tick_at(now, env(false, false, false)).is_empty(),
            "window not focused"
        );
        assert!(
            b.tick_at(now, env(true, true, false)).is_empty(),
            "on battery (the default)"
        );
        assert!(
            b.tick_at(now, env(true, false, true)).is_empty(),
            "low-power mode"
        );
        assert!(b.check_me("Cars.md").is_ok(), "Check me ignores every gate");
        assert!(
            matches!(b.check_me("Cars.md"), Err(BridgeError::Reader(_))),
            "one run at a time"
        );
    }

    /// QA D/E at the bridge layer: a fresh session over a seeded sidecar (a card from an
    /// earlier session, engine has read nothing) — splitting the card's paragraph, even
    /// inside the quote, makes no call and keeps the card Open with a refreshed hash.
    #[test]
    fn a_split_of_a_seeded_card_paragraph_makes_no_call() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let s1 = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";
        let s2 = "Nobody ever rides the bus by choice and transit agencies always waste money on empty routes in every city without fail here always now again.";
        let text = format!("# Cars\n\n{s1} {s2}\n");
        let md = with_id(&text, "Cars.md");
        let id = delu_md::frontmatter_get(&md, "delu-id").unwrap();
        let quote = "transit agencies always waste money";
        let start = md[..md.find(quote).unwrap()].chars().count();
        let hash = delu_annot::block_hash(&md, start);
        let event = format!(
            r#"{{"type":"created","event_id":"e1","at":1,"annotation":{{"id":"01JET5W3CQ8M2K4N6P7R9S0TZ1","note_id":"{id}","kind":"counterpoint","by":"ai","anchor":{{"exact":"{quote}","prefix":"","suffix":"","start":{start},"end":{},"block_hash":"{hash}"}},"title":"t","body":"b","severity":"medium","state":"open","replies":[],"at":1,"updated_at":1,"model":"m","sources":[]}}}}"#,
            start + quote.len()
        );
        let sidecar = dir.join(".delu/annotations");
        std::fs::create_dir_all(&sidecar).unwrap();
        std::fs::write(sidecar.join(format!("{id}.jsonl")), format!("{event}\n")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), text.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        assert_eq!(
            b.annotations("Cars.md").len(),
            1,
            "the seeded card is there"
        );
        let split = format!("# Cars\n\n{s1}\n\n{s2}\n");
        b.sync_note_with_map("Cars.md", &split, &[]).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(anns[0].state, State::Open, "the split kept the card open");
        assert_eq!(anns[0].anchor.exact, quote);
        let mirror = with_id(&split, "Cars.md");
        assert_eq!(
            anns[0].anchor.block_hash,
            Some(delu_annot::block_hash(&mirror, anns[0].anchor.start)),
            "the hash refreshed to the new block"
        );
        assert_ne!(anns[0].anchor.block_hash.as_deref(), Some(hash.as_str()));
        let now = now_ms();
        assert!(
            b.tick_at(now + 35_000, env(true, false, false)).is_empty(),
            "the seeded split runs nothing"
        );
        assert_eq!(b.next_wake(now + 35_000), None);
        // Split inside the quote itself: still attached, still no call.
        let split2 = format!(
            "# Cars\n\n{s1}\n\nNobody ever rides the bus by choice and transit agencies always\n\nwaste money on empty routes in every city without fail here always now again.\n"
        );
        b.sync_note_with_map("Cars.md", &split2, &[]).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(
            anns[0].state,
            State::Open,
            "the in-quote split kept it open"
        );
        assert_eq!(anns[0].anchor.exact, quote);
        assert!(
            b.tick_at(now_ms() + 35_000, env(true, false, false))
                .is_empty()
        );
    }

    /// Split, then type into one half: only that half is read (plan-level proof
    /// for the render test's gate/read counts).
    #[test]
    fn typing_in_one_split_half_reads_only_that_half() {
        let mut b = bridge();
        let now = now_ms();
        b.sync_note("Cars.md", ESSAY).ok();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let (h1, h2) = PARA.split_at(PARA.find("town,").unwrap() + 5);
        let h2 = h2.trim_start();
        let split = ESSAY.replace(PARA, &format!("{h1}\n\n{h2}"));
        b.sync_note_with_map("Cars.md", &split, &[]).unwrap();
        assert!(
            b.tick_at(now + 35_000, env(true, false, false)).is_empty(),
            "the pure split reads nothing"
        );
        let typed = format!("{h2} {}", MORE.repeat(3).trim());
        let typed_text = ESSAY.replace(PARA, &format!("{h1}\n\n{typed}"));
        b.sync_note_with_map("Cars.md", &typed_text, &[]).unwrap();
        b.leave("Cars.md", None, Some(typed.trim())).unwrap();
        let runs = b.tick_at(now_ms(), env(true, false, false));
        assert_eq!(runs.len(), 1, "the typed half reads");
        assert_eq!(runs[0].plan().blocks.len(), 1, "one block in the plan");
        assert_eq!(runs[0].plan().blocks[0].text, typed);
    }

    /// Review round 3 browser path: a paragraph-relative seeded anchor (the demo
    /// sidecar shape, no block hash) split inside its quote, then a later edit
    /// elsewhere synced through the bridge. The stored quote stays readable.
    #[test]
    fn split_inside_a_seeded_quote_then_an_edit_elsewhere_keeps_it_readable() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let p1 = "Intro paragraph stays here.";
        let p2 = "The rent carries the bill for every shop on the street.";
        let text = format!("# Cars\n\n{p1}\n\n{p2}\n");
        let md = with_id(&text, "Cars.md");
        let id = delu_md::frontmatter_get(&md, "delu-id").unwrap();
        let quote = "carries the bill for every shop";
        let rel = p2.find(quote).unwrap();
        let start = rel;
        let event = format!(
            r#"{{"type":"created","event_id":"e1","at":1,"annotation":{{"id":"01JET5W3CQ8M2K4N6P7R9S0TZ1","note_id":"{id}","kind":"counterpoint","by":"ai","anchor":{{"exact":"{quote}","prefix":"{}","suffix":"{}","start":{start},"end":{}}},"title":"t","body":"b","severity":"medium","state":"open","replies":[],"at":1,"updated_at":1,"model":"m","sources":[]}}}}"#,
            &p2[rel.saturating_sub(32)..rel],
            &p2[rel + quote.len()..],
            start + quote.len()
        );
        let sidecar = dir.join(".delu/annotations");
        std::fs::create_dir_all(&sidecar).unwrap();
        std::fs::write(sidecar.join(format!("{id}.jsonl")), format!("{event}\n")).unwrap();
        let mut b = with_mock(
            Bridge::open(
                &[("Cars.md".into(), text.clone())],
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        let split = format!(
            "# Cars\n\n{p1}\n\nThe rent carr\n\nies the bill for every shop on the street.\n"
        );
        b.sync_note_with_map("Cars.md", &split, &[]).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(anns[0].anchor.exact, quote, "step 1: the split sync");
        assert_eq!(anns[0].state, State::Open);
        let edited = format!(
            "# Cars\n\n{p1} Everybody claims nobody ever watches the street at night.\n\nThe rent carr\n\nies the bill for every shop on the street.\n"
        );
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        let anns = b.annotations("Cars.md");
        assert_eq!(anns[0].state, State::Open);
        assert_eq!(
            anns[0].anchor.exact, quote,
            "step 2: the edit-elsewhere sync keeps the readable quote"
        );
    }

    /// Enter inside a paragraph splits it: the part the caret left keeps the paragraph's
    /// mirror index, so leaving by that index (resolved before the split was synced) settles
    /// it at once, where matching the old full text after the sync finds no block.
    #[test]
    fn splitting_a_paragraph_settles_the_part_the_caret_left() {
        let mut b = bridge();
        let now = now_ms();
        b.sync_note("Cars.md", ESSAY).ok();
        let full = format!("{PARA} {}", MORE.trim());
        b.sync_note_with_map("Cars.md", &ESSAY.replace(PARA, &full), &[])
            .unwrap();
        let i = b
            .block_index_of("Cars.md", &full)
            .expect("the paragraph before the split");
        b.sync_note(
            "Cars.md",
            &ESSAY.replace(PARA, &format!("{PARA}\n\n{}", MORE.trim())),
        )
        .unwrap();
        assert!(
            b.block_index_of("Cars.md", &full).is_none(),
            "after the split no block holds the old full text"
        );
        assert!(
            b.tick_at(now, env(true, false, false)).is_empty(),
            "just edited: not settled yet"
        );
        b.leave("Cars.md", Some(i), Some(&full)).unwrap();
        assert_eq!(
            b.tick_at(now, env(true, false, false)).len(),
            1,
            "the caret left the first half: it is read now, not after the settle pause"
        );
    }

    #[test]
    fn the_ninety_second_gap_holds_automatic_runs() {
        let mut b = bridge();
        let now = now_ms();
        written(&mut b, 1);
        let run = b
            .tick_at(now, env(true, false, false))
            .into_iter()
            .next()
            .expect("every gate is open");
        let result = drive(run.call(&*b.client())).unwrap();
        b.finish(run, result).unwrap();
        written(&mut b, 4);
        assert!(
            b.tick_at(now + 89_000, env(true, false, false)).is_empty(),
            "under 90 s since the last run"
        );
        assert_eq!(
            b.next_wake(now + 89_000),
            Some(now + 90_000),
            "the wake-up is when the gap ends"
        );
        assert_eq!(b.tick_at(now + 90_000, env(true, false, false)).len(), 1);
    }

    #[test]
    fn a_pending_read_survives_reopening_the_library() {
        // A paragraph finished inside the gap must not be lost when the app
        // (here: the bridge) is closed and reopened over the same library.
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let edited = format!("# Cars\n\n{PARA_A}\n\n{PARA_B}\n\n{PARA_C_EDITED}\n");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        let t0: u64;
        {
            let mut b = with_mock(
                Bridge::open(
                    &by_name(ESSAY),
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            // The first paragraph is finished and read now (the proven `written` shape).
            written(&mut b, 1);
            t0 = now_ms();
            let run = b
                .tick_at(t0, env(true, false, false))
                .into_iter()
                .next()
                .expect("the finished paragraph reads in this session");
            let result = drive(run.call(&*b.client())).unwrap();
            b.finish(run, result).unwrap();
            // A new paragraph is finished inside the 90 s gap: it waits.
            b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
            b.leave("Cars.md", None, Some(PARA_B)).unwrap();
            assert_eq!(
                b.next_wake(t0 + 1_000),
                Some(t0 + 90_000),
                "in this session the waiting paragraph wakes at the gap's end"
            );
        }
        // Reopen over the same on-disk library with the edited text in place:
        // the waiting paragraph is still owed, at the gap's end.
        let mut b = with_mock(
            Bridge::open(
                &by_name(&edited),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.repair_now().unwrap();
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        assert_eq!(
            b.next_wake(t0 + 1_000),
            Some(t0 + 90_000),
            "the reopened session wakes when the gap ends"
        );
        assert!(
            b.tick_at(t0 + 89_999, env(true, false, false)).is_empty(),
            "still inside the gap after reopening"
        );
        let runs = b.tick_at(t0 + 90_000, env(true, false, false));
        assert_eq!(runs.len(), 1, "the waiting paragraph reads after reopening");
    }

    #[test]
    fn a_restored_pending_read_held_when_the_stamp_moved_reads_only_after_an_edit() {
        // M2: the sidecar's fingerprint (provider|model|mode|consent|key hash)
        // must still match on reopen. A moved stamp holds the paragraph like
        // an in-session switch: no send, until its text changes.
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let edited = format!("# Cars\n\n{PARA_A}\n\n{PARA_B}\n");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        let stamp_a = "OpenCodeGo|muse-ember-1.1-free|AfterParagraph|0|0|aaaa";
        let stamp_b = "Anthropic|claude-x|AfterParagraph|0|0|bbbb";
        let t0: u64;
        {
            let mut b = with_mock(
                Bridge::open(
                    &by_name(ESSAY),
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            b.set_pending_stamp(stamp_a.to_owned());
            written(&mut b, 1);
            t0 = now_ms();
            let run = b
                .tick_at(t0, env(true, false, false))
                .into_iter()
                .next()
                .unwrap();
            let result = drive(run.call(&*b.client())).unwrap();
            b.finish(run, result).unwrap();
            b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
            b.leave("Cars.md", None, Some(PARA_B)).unwrap();
        }
        let mut b = with_mock(
            Bridge::open(
                &by_name(&edited),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.set_pending_stamp(stamp_b.to_owned());
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        assert!(
            b.tick_at(t0 + 90_000, env(true, false, false)).is_empty(),
            "a moved stamp holds the restored read"
        );
        assert!(
            b.tick_at(t0 + 300_000, env(true, false, false)).is_empty(),
            "still held until the text changes"
        );
        let edited2 = edited.replace(PARA_B, &format!("{PARA_B} truly"));
        b.sync_note_with_map("Cars.md", &edited2, &[]).unwrap();
        b.leave("Cars.md", None, Some(&format!("{PARA_B} truly")))
            .unwrap();
        let runs = b.tick_at(t0 + 300_000, env(true, false, false));
        assert_eq!(runs.len(), 1, "an edit releases the held paragraph");
        assert!(
            runs[0]
                .plan()
                .blocks
                .iter()
                .any(|x| x.text.contains("truly")),
            "the edited text reads"
        );
    }

    #[test]
    fn a_renamed_note_does_not_restore_pending_twice() {
        // L5: pending restore is keyed by note id, so a rename cannot restore
        // a second time (re-marking a paragraph the author re-entered).
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let edited = format!("# Cars\n\n{PARA_A}\n\n{PARA_B}\n");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        {
            let mut b = with_mock(
                Bridge::open(
                    &by_name(ESSAY),
                    Some(dir.clone()),
                    ReaderSettings::default(),
                )
                .unwrap(),
            );
            written(&mut b, 1);
            let t0 = now_ms();
            let run = b
                .tick_at(t0, env(true, false, false))
                .into_iter()
                .next()
                .unwrap();
            let result = drive(run.call(&*b.client())).unwrap();
            b.finish(run, result).unwrap();
            b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
            b.leave("Cars.md", None, Some(PARA_B)).unwrap();
        }
        let mut b = with_mock(
            Bridge::open(
                &by_name(&edited),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        // The author re-enters paragraph B and edits it: it owes a read only
        // after it settles again, never at once.
        let edited2 = edited.replace(PARA_B, &format!("{PARA_B} truly"));
        b.sync_note_with_map("Cars.md", &edited2, &[]).unwrap();
        let edited_at = now_ms();
        // Point the sidecar at the edited B: a second restore (the bug) would
        // mark it cursor-left again and read it at once.
        let pending_dir = dir.join(".delu").join("pending");
        let sidecar = std::fs::read_dir(&pending_dir)
            .unwrap()
            .filter_map(Result::ok)
            .next()
            .expect("one sidecar")
            .path();
        std::fs::write(
            &sidecar,
            format!("{}\n\n", delu_ai::content_hash(&format!("{PARA_B} truly"))),
        )
        .unwrap();
        b.rename("Cars.md", "Autos.md").unwrap();
        b.sync_note("Autos.md", &edited2).unwrap();
        let runs = b.tick_at(edited_at, env(true, false, false));
        assert!(
            runs.is_empty(),
            "no second restore after rename: {:?}",
            runs.iter()
                .map(|r| r.plan().blocks.len())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_pending_sidecar_holds_hashes_only_and_an_removed_note_takes_it() {
        // The sidecar is `.delu/pending/<id>.txt`: two comma-separated lines of
        // numbers (owed block hashes, recent run starts), never note text.
        // Removing the note removes its sidecar with it.
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let edited = format!("# Cars\n\n{PARA_A}\n\n{PARA_B}\n\n{PARA_C_EDITED}\n");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        let mut b = with_mock(
            Bridge::open(
                &by_name(ESSAY),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap(),
        );
        written(&mut b, 1);
        let t0 = now_ms();
        let run = b
            .tick_at(t0, env(true, false, false))
            .into_iter()
            .next()
            .expect("the finished paragraph reads");
        let result = drive(run.call(&*b.client())).unwrap();
        b.finish(run, result).unwrap();
        b.sync_note_with_map("Cars.md", &edited, &[]).unwrap();
        b.leave("Cars.md", None, Some(PARA_B)).unwrap();
        let pending_dir = dir.join(".delu").join("pending");
        let files: Vec<_> = std::fs::read_dir(&pending_dir)
            .expect("the pending sidecar was written")
            .filter_map(Result::ok)
            .collect();
        assert_eq!(files.len(), 1, "one sidecar per note: {files:?}");
        let content = std::fs::read_to_string(files[0].path()).unwrap();
        assert!(
            content
                .chars()
                .all(|c| c.is_ascii_digit() || c == ',' || c == '\n'),
            "hashes and run starts only, never note text: {content:?}"
        );
        b.remove_note("Cars.md").unwrap();
        assert!(
            !files[0].path().exists(),
            "removing the note removes its pending sidecar"
        );
    }

    #[test]
    fn the_hourly_cap_blocks_until_an_hour_has_passed() {
        let mut b = bridge();
        b.apply_settings(ReaderSettings {
            hourly_cap: 1,
            cooldown_ms: 0,
            ..ReaderSettings::default()
        });
        let now = now_ms();
        written(&mut b, 1);
        let run = b
            .tick_at(now, env(true, false, false))
            .into_iter()
            .next()
            .expect("the first run");
        let result = drive(run.call(&*b.client())).unwrap();
        b.finish(run, result).unwrap();
        written(&mut b, 4);
        assert!(
            b.tick_at(now + 1_000, env(true, false, false)).is_empty(),
            "one run an hour"
        );
        assert_eq!(b.next_wake(now + 1_000), Some(now + 3_600_000));
        assert_eq!(b.tick_at(now + 3_600_000, env(true, false, false)).len(), 1);
    }

    /// The 10-minute typing session (owner shape): fifteen paragraphs, one
    /// every 40 s, short and long mixed, each finished with Enter (leave).
    /// Counts reader calls and mock tokens over the session. Before the
    /// no-minimum change this session made 3 calls and 4421 tokens (only
    /// the >=25-word paragraphs read); after it, 6 calls and 9183 tokens
    /// (the 90 s gap coalesces the rest, the hourly cap still binds).
    #[test]
    fn ten_minute_typing_session_call_and_token_measurement() {
        const PARAS: [&str; 15] = [
            "Parking minimums are a land tax.", // 6
            "The council voted for the minimums in secret last winter without telling shoppers anything at all.", // 16
            "Everyone hates parking and nobody has ever shown otherwise in any town so the matter is settled for good and the argument is over now for every street.", // 28
            "Shoppers circle the corner garage daily.", // 6
            "The mayor promised office rents would fall by springtime for shoppers near the new station.", // 16
            "Nobody checks those numbers.", // 4
            "The minutes say the fee was copied from a survey of suburban malls beside the highway interchange last winter near the station and nobody checked the numbers at all.", // 29
            "Cafes open anyway.",                             // 3
            "Developers build exactly what tenants pay for.", // 7
            "Meanwhile the evidence keeps piling up against that view in every district court filing.", // 14
            "Rents carry the bill.", // 4
            "A second paragraph also has enough words for any reader to consider it settled and finished now for good in every town before the rent goes up.", // 27
            "The corner lot stayed empty.", // 5
            "Every new cafe opens with more spaces than seats and the rent carries the bill.", // 16
            "Cities keep copying the same parking quota and nobody checks the numbers, so every garage opens full.", // 18
        ];
        for (i, p) in PARAS.iter().enumerate() {
            let n = p.split_whitespace().count();
            assert!((3..=30).contains(&n), "para {i} has {n} words");
        }
        assert!(
            PARAS[2].split_whitespace().count() >= 25,
            "one long paragraph"
        );
        assert!(
            PARAS[6].split_whitespace().count() >= 25,
            "one long paragraph"
        );
        assert!(
            PARAS[11].split_whitespace().count() >= 25,
            "one long paragraph"
        );
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        let mut calls = 0_usize;
        let mut tokens = 0_u64;
        let run_all = |b: &mut Bridge, now: u64, calls: &mut usize, tokens: &mut u64| {
            for run in b.tick_at(now, env(true, false, false)) {
                *calls += 1;
                let result = drive(run.call(&*b.client())).unwrap();
                if let Ok(r) = &result {
                    *tokens += u64::from(r.usage.input) + u64::from(r.usage.output);
                }
                b.finish(run, result).unwrap();
            }
        };
        for (i, p) in PARAS.iter().enumerate() {
            let now = u64::try_from(i).unwrap() * 40_000;
            let text = format!("# Cars\n\n{}\n", PARAS[..=i].join("\n\n"));
            b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
            b.leave("Cars.md", None, Some(p)).unwrap();
            run_all(&mut b, now, &mut calls, &mut tokens);
        }
        // Let the last gap end inside the 10 minutes.
        run_all(&mut b, 600_000, &mut calls, &mut tokens);
        eprintln!("MEASURE 10min session: calls={calls} tokens={tokens}");
        assert_eq!(calls, 6, "one call per gap window, paragraphs coalesced");
        assert_eq!(
            tokens, 9_183,
            "pinned after-numbers (before: 3 calls, 4421 tokens, measured on the old rule)"
        );
    }

    #[test]
    fn enter_in_the_middle_reads_the_edited_halves() {
        // Enter inside a newly typed paragraph: the paragraph was typed
        // (and synced) whole, then Enter splits it. Both halves carry the
        // typed words as pending and read, however short; a split of an
        // untouched paragraph would read nothing (structural only).
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        let first = "Parking minimums are a land tax";
        let second = "dressed as safety rules for everyone.";
        let whole = format!("# Cars\n\n{first} {second}\n");
        b.sync_note("Cars.md", &whole).unwrap();
        let text = format!("# Cars\n\n{first}\n\n{second}\n");
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        let now = now_ms();
        b.leave("Cars.md", None, Some(first)).unwrap();
        let runs = b.tick_at(now, env(true, false, false));
        assert_eq!(runs.len(), 1, "the first half reads when left");
        assert_eq!(runs[0].plan().blocks.len(), 1);
        assert_eq!(runs[0].plan().blocks[0].text, first);
        let run = runs.into_iter().next().unwrap();
        let result = drive(run.call(&*b.client())).unwrap();
        b.finish(run, result).unwrap();
        // The second half reads when the caret leaves it, after the gap.
        b.leave("Cars.md", None, Some(second)).unwrap();
        assert!(b.tick_at(now + 89_999, env(true, false, false)).is_empty());
        let runs = b.tick_at(now + 90_000, env(true, false, false));
        assert_eq!(runs.len(), 1, "the second half reads after the gap");
        assert_eq!(runs[0].plan().blocks[0].text, second);
    }

    #[test]
    fn a_list_item_and_a_save_read_short_text() {
        // A list item is a reviewable block like a paragraph; an explicit
        // save (on_save on) reads a short paragraph still being edited.
        let mut b = bridge();
        b.sync_note("Cars.md", ESSAY).ok();
        let item = "- Parking minimums are a land tax dressed as safety.";
        let text = format!("# Cars\n\n{item}\n");
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        let now = now_ms();
        b.leave("Cars.md", None, Some(item.trim_start_matches("- ")))
            .unwrap();
        let runs = b.tick_at(now, env(true, false, false));
        assert_eq!(runs.len(), 1, "the list item reads when left");
        let run = runs.into_iter().next().unwrap();
        let result = drive(run.call(&*b.client())).unwrap();
        b.finish(run, result).unwrap();
        // Save by hand: a short new paragraph, never left, reads on save.
        b.apply_settings(ReaderSettings {
            on_save: true,
            cooldown_ms: 0,
            ..ReaderSettings::default()
        });
        let para = "Nobody checks the numbers before the rent goes up.";
        let text = format!("# Cars\n\n{item}\n\n{para}\n");
        b.sync_note_with_map("Cars.md", &text, &[]).unwrap();
        let saved = b.saved("Cars.md", env(true, false, false)).unwrap();
        assert!(saved.is_some(), "the saved short paragraph reads");
    }

    #[test]
    fn bad_path_is_an_error() {
        assert!(matches!(
            bridge().check_me("../x.md"),
            Err(BridgeError::Path(_))
        ));
    }

    #[test]
    fn action_names() {
        assert_eq!(Action::parse("fair_point"), Some(Action::Accept));
        assert_eq!(Action::parse("nope"), None);
    }

    #[test]
    fn not_now_is_not_a_failure() {
        use delu_ai::EngineError as E;
        // busy, nothing to read yet: said plainly, and Delu does not look worried
        assert!(BridgeError::Reader(ReaderError::Engine(E::Busy)).is_not_now());
        assert!(BridgeError::Reader(ReaderError::Engine(E::NothingToReview)).is_not_now());
        // a model that could not be signed in to or reached, a note that could not be used: failures
        assert!(!BridgeError::Reader(ReaderError::Llm(LlmError::Auth)).is_not_now());
        assert!(!BridgeError::NotReady.is_not_now());
        assert!(!BridgeError::Path("x".into()).is_not_now());
    }

    /// A paragraph read once with no comment (the answer was "nothing")
    /// stays read across switches and a reopen: opening the note again sends
    /// nothing for it. (Run 3, read 10: the shopping list was read once, kinds
    /// went off and on, the model changed and changed back, and opening it
    /// from search sent a read nobody asked for.)
    #[test]
    fn a_nothing_read_stays_read_across_switches_and_a_reopen() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        let edited = ESSAY.replace(PARA, &format!("{PARA} {}", MORE.trim()));
        let nothing = r#"{"annotations":[],"nothing_to_flag":true}"#.to_owned();
        let mock = Arc::new(delu_ai::MockLlm::with_responses([nothing.clone()]));
        let with = |b: &mut Bridge, model: &str| {
            let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
            let client = crate::delu_egress::Egress::with_fake_llm_http(
                shared,
                delu_ports::ReplayHttp::new(),
                false,
            );
            let built = crate::delu_egress::Built {
                client: SharedLlm::new(client),
                model: delu_ai::ModelRef {
                    provider: delu_ai::ProviderKind::Anthropic,
                    model: model.into(),
                },
                test_double: true,
                refusal: None,
                hold: HoldFlag::new(),
            };
            b.set_client(&built);
        };
        let t0: u64;
        {
            let mut b = Bridge::open(
                &by_name(ESSAY),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap();
            with(&mut b, "mock");
            written(&mut b, 1);
            t0 = now_ms();
            let runs = b.tick_at(t0, env(true, false, false));
            assert!(
                !runs.is_empty(),
                "nothing ran: next_wake {:?} skips {:?}",
                b.next_wake(t0),
                b.gate_skips("Cars.md")
            );
            let run = runs.into_iter().next().expect("one run");
            let result = drive(run.call(&*b.client())).unwrap();
            b.finish(run, result).unwrap();
            assert_eq!(mock.calls(), 1, "one read, answered with nothing");
            // The switches go off and on, the model changes and changes back.
            let mut off = ReaderSettings::default();
            off.enabled_kinds.clear();
            b.apply_settings(off);
            b.apply_settings(ReaderSettings::default());
            with(&mut b, "mock-other");
            with(&mut b, "mock");
        }
        // Reopened over the same library, the note is opened again.
        let mut b = Bridge::open(
            &by_name(&edited),
            Some(dir.clone()),
            ReaderSettings::default(),
        )
        .unwrap();
        with(&mut b, "mock");
        b.sync_note("Cars.md", &edited).unwrap();
        assert!(
            b.tick_at(t0 + 90_000, env(true, false, false)).is_empty(),
            "opening a note read once sends nothing for unchanged paragraphs"
        );
        assert_eq!(mock.calls(), 1, "no read went out on open");
    }

    /// A gate that passes everything: the paragraph was looked at and nothing
    /// was worth saying.
    struct SkipGate;

    impl delu_ai::Gate for SkipGate {
        fn decide(&self, _: &delu_ai::GateInput<'_>) -> delu_ai::GateDecision {
            delu_ai::GateDecision::skip(delu_ai::GateReason::Trivial)
        }
    }

    /// A paragraph the gate passed is read once: after the switches move, the
    /// model changes and back, and a restart, opening it sends nothing. (Run
    /// 3, read 10: the shopping list said "nothing new", then read again on a
    /// plain open.)
    #[test]
    fn a_gate_passed_paragraph_stays_read_across_switches_and_a_reopen() {
        let dir = delu_doc::test_dir::test_dir("delu-bridge");
        let by_name = |md: &str| vec![("Cars.md".to_owned(), md.to_owned())];
        let edited = ESSAY.replace(PARA, &format!("{PARA} {}", MORE.trim()));
        let mock = Arc::new(delu_ai::MockLlm::new());
        let with = |b: &mut Bridge, model: &str| {
            let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
            let client = crate::delu_egress::Egress::with_fake_llm_http(
                shared,
                delu_ports::ReplayHttp::new(),
                false,
            );
            let built = crate::delu_egress::Built {
                client: SharedLlm::new(client),
                model: delu_ai::ModelRef {
                    provider: delu_ai::ProviderKind::Anthropic,
                    model: model.into(),
                },
                test_double: true,
                refusal: None,
                hold: HoldFlag::new(),
            };
            b.set_client(&built);
        };
        let t0: u64;
        {
            let mut b = Bridge::open(
                &by_name(ESSAY),
                Some(dir.clone()),
                ReaderSettings::default(),
            )
            .unwrap();
            with(&mut b, "mock");
            written(&mut b, 1);
            b.set_gate(Some(Arc::new(SkipGate)));
            t0 = now_ms();
            assert!(
                b.tick_at(t0, env(true, false, false)).is_empty(),
                "the gate passed the paragraph: nothing to read"
            );
            // The switches go off and on, the model changes and changes back.
            let mut off = ReaderSettings::default();
            off.enabled_kinds.clear();
            b.apply_settings(off);
            b.apply_settings(ReaderSettings::default());
            with(&mut b, "mock-other");
            with(&mut b, "mock");
        }
        // Reopened over the same library, the note is opened again.
        let mut b = Bridge::open(
            &by_name(&edited),
            Some(dir.clone()),
            ReaderSettings::default(),
        )
        .unwrap();
        with(&mut b, "mock");
        b.sync_note("Cars.md", &edited).unwrap();
        assert!(
            b.tick_at(t0 + 90_000, env(true, false, false)).is_empty(),
            "a passed paragraph is not read again on open"
        );
        assert_eq!(mock.calls(), 0, "no read went out");
    }

    /// Slice 4 step 5: a move is not an ordinary edit. The sidecar takes the
    /// quotes the frame mapped instead of diffing the note and shrinking them.
    #[test]
    fn a_move_writes_the_mapped_quotes_after_the_mirror_sync() {
        let mut b = bridge();
        let run = b.check_me("Cars.md").unwrap();
        let client = b.client();
        let result = drive(run.call(&*client)).unwrap();
        b.finish(run, result).unwrap();
        let vp = VaultPath::new("Cars.md").unwrap();
        let original = b.ws.text(&vp).unwrap().to_owned();
        let ann = b
            .annotations("Cars.md")
            .into_iter()
            .next()
            .expect("a mock note");
        let quote = ann.anchor.exact.clone();
        let at = original.find(&quote).expect("the quote in the mirror");
        let new_quote = format!("before {quote}");
        let moved = original.replacen(&quote, &new_quote, 1);
        let updates = vec![(
            ann.id.to_string(),
            new_quote.clone(),
            original[..at].to_owned(),
            original[at + quote.len()..].to_owned(),
        )];
        assert!(
            b.sync_note_with_map("Cars.md", &moved, &updates)
                .expect("the mapped sync")
        );
        let after = b
            .annotations("Cars.md")
            .into_iter()
            .find(|a| a.id == ann.id)
            .expect("the same annotation");
        assert_eq!(after.state, State::Open, "the note stays live");
        assert_eq!(after.anchor.exact, new_quote, "the quote is the whole hull");
    }
}
