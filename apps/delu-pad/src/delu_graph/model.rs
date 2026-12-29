//! The graph model: the one owner of the graph engine in a window.
//!
//! What it does, and when (CONSTITUTION articles 1, 2, 3 and 4):
//!
//! * Builds from the open library at start and updates when a note is saved, changed by the watcher,
//!   or decided on. A save that changed no bytes costs a hash. Edits are debounced, then one build
//!   runs with the vectors of unchanged notes reused.
//! * Heavy work (reading, parsing, similar notes, areas, layout) runs on the background executor on
//!   native and a step per idle slice on the web. Nothing runs on a timer: every wake-up is set by
//!   an event, and when nothing is pending the model holds no task.
//! * On battery or in low-power mode the first build is links-only, later updates wait until the
//!   Graph is opened (`ensure_fresh`) or a decision is made, and the layout runs only for Tidy, capped.
//! * Relation checks (Delu proposing relations) have their own hourly cap and spend
//!   from the shared daily dollar cap; they start only after a note changed, never while idle.
//!
//! The UI reads the API below; it never reaches into the engine's data.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_ai::{CompletionResponse, LlmClient, LlmError, ModelRef, SessionKey};
use delu_annot::Annotation;
use delu_embed::Embedder;
use delu_graph::{
    AreaView, EdgeId, EdgeType, GraphEngine, Hop, Layout, LayoutConfig, LayoutPlan, NoteKey,
    OutsideLink, Path as GraphPath, Point, Power, RelationGate, SimilarPassage, Tension,
    plan_layout,
};
use gpui::{App, AppContext as _, Context, Entity, EntityId, EventEmitter, Task, WeakEntity};

use super::build::{BuildJob, Built, Step, UpdateOutcome};
use super::checks::{self, Checked};
use super::core::{ActionError, GraphCore, PickUndo, Picked};
use super::prefs::GraphPrefs;
use super::rules::LinkRules;
use super::still;
use super::usage::{UsageLedger, UsageRecord};
use crate::delu_egress::Egress;
use crate::delu_reader::clock::{UlidIds, now_ms};
use crate::delu_reader::runtime::{Sensed, SharedSpend};
use crate::delu_settings::Cadence;
#[cfg(target_family = "wasm")]
use delu_graph::LayoutProgress;

/// A graph of at most this many notes is updated on the UI thread: the update is budgeted at 50 ms
/// there (CONSTITUTION article 4), and no frame ever sees the graph missing. Bigger ones update on the
/// background executor (native). On the web there is no background executor and an update is not
/// sliced, so a bigger graph takes a sliced full build instead (see `schedule_build`).
const INLINE_UPDATE_NOTES: usize = 2_500;
/// A save settles this long before the build starts, so a burst of saves is one build.
const DEBOUNCE: Duration = Duration::from_secs(3);
/// Every 5 minutes (When), for comparing: the reader's own sweep length.
const SWEEP: Duration = Duration::from_secs(5 * 60);
/// A decision (Confirm, Not related, Undo) refreshes the graph sooner.
const DECISION_DEBOUNCE: Duration = Duration::from_millis(600);
/// The vectors are written to the cache this long after the last build.
const CACHE_FLUSH: Duration = Duration::from_secs(60);
/// Passages a live query may return ("similar while you write" shows at most five).
const LIVE_QUERY_K: usize = 5;
/// Notes per step of a build off the main thread: a build that has to stop does so within one step.
#[cfg(not(target_family = "wasm"))]
const STEP: usize = 64;
/// Notes per step of a build on the web (at most about 5 ms), and the pause between slices.
#[cfg(target_family = "wasm")]
const WEB_SLICE: usize = 12;
#[cfg(target_family = "wasm")]
const WEB_PAUSE: Duration = Duration::from_millis(8);
/// Layout ticks per step on the web (about 6 ms at 2,000 notes), and the most ticks a layout runs.
#[cfg(target_family = "wasm")]
const WEB_TICKS: u32 = 12;
const MAX_TICKS: u32 = 1_000;
/// A slice on the web takes steps until this long has gone. A pause costs about 20 ms however short the step
/// before it was: a small library waited seconds for a tenth of a second's work.
#[cfg(any(target_family = "wasm", test))]
const WEB_BUDGET: Duration = Duration::from_millis(4);

/// One slice of work on the web: steps until one has the answer, or the slice's time is up.
#[cfg(any(target_family = "wasm", test))]
fn web_slice<T>(mut step: impl FnMut() -> Option<T>) -> Option<T> {
    let from = crate::clock::now();
    loop {
        let out = step();
        if out.is_some() || crate::clock::since(from) >= WEB_BUDGET {
            return out;
        }
    }
}

/// One slice of a build, off the main thread. `idle`: nobody waits for it.
#[cfg(not(target_family = "wasm"))]
async fn slice(mut job: BuildJob, idle: bool, cx: &gpui::AsyncApp) -> (BuildJob, Step) {
    let priority = if idle {
        gpui::Priority::Low
    } else {
        gpui::Priority::default()
    };
    cx.background_executor()
        .spawn_with_priority(priority, async move {
            let step = job.step(STEP);
            (job, step)
        })
        .await
}

/// One slice of a build in the browser, which has one thread.
#[cfg(target_family = "wasm")]
async fn slice(mut job: BuildJob, _idle: bool, _cx: &gpui::AsyncApp) -> (BuildJob, Step) {
    let (mut done, mut total) = (0, 0);
    let built = web_slice(|| match job.step(WEB_SLICE) {
        Step::More { done: d, total: t } => {
            (done, total) = (d, t);
            None
        }
        Step::Done(b) => Some(b),
    });
    (job, built.map_or(Step::More { done, total }, Step::Done))
}

/// What the model tells the rest of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GraphEvent {
    /// The graph, the proposals or the layout changed: redraw what shows them.
    Changed,
    /// Confirm or undo wrote this note (a path in the library): the editor reloads it, keeping the caret.
    NoteWritten(String),
    /// A manual relation check was asked for while the consent sheet is unanswered: the window
    /// that asked opens its sheet and the pass waits.
    Consent(EntityId),
    /// What the relation checks spent today changed: (day, micro-dollars, runs), to save with the reader's.
    Spend(u64, u64, u32),
    /// A check met a key store that did not answer. The hold is the key state's, already raised
    /// by the read; the window shows it and looks at what else waits on the key.
    KeyUnreachable,
    /// A changed note is due a comparison and the similar-notes files are not loaded.
    NeedSimilar,
    /// The look a person asked for found something among these pairs (paths in the library).
    Looked(Vec<(String, String)>),
}

/// Where the model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// No library is open.
    Off,
    /// Reading the saved decisions and the cache.
    Loading,
    /// Building; `done` of `total` in the current step.
    Building { done: usize, total: usize },
    /// Built and current as far as anyone knows.
    Ready,
}

/// The reader's provider as the relation checks use it.
#[derive(Clone)]
pub(crate) struct LlmHandle {
    pub(crate) client: delu_reader::SharedLlm<Egress>,
    pub(crate) model: ModelRef,
    pub(crate) test_double: bool,
    pub(crate) refusal: Option<String>,
    /// The consent sheet has not been answered for this provider: no check may send.
    pub(crate) disclosure_held: bool,
    /// The hold on the saved key the request reads: the key state's, the same fact the reader
    /// and the decision gate check. An automatic check waits while it stands.
    pub(crate) key_hold: crate::key_state::KeyHold,
}

/// What the status chip and the queue's status strip say.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GraphStatus {
    pub(crate) phase: Phase,
    pub(crate) notes: usize,
    pub(crate) areas: usize,
    pub(crate) proposed: usize,
    /// Updates are waiting for the Graph to be opened (battery) or the debounce.
    pub(crate) stale: bool,
    /// Why automatic relation checks are held ("" when none is).
    pub(crate) held: &'static str,
    pub(crate) pairs_used: u32,
    pub(crate) pairs_cap: u32,
    /// Spent today, shared with Delu, and its cap, micro-dollars.
    pub(crate) spent_micro: u64,
    pub(crate) cap_micro: u64,
    pub(crate) layout_hot: bool,
    /// The last failed relation check, in plain words ([`delu_reader::PlainFailure`]):
    /// what the UI shows. The raw provider error goes to the call log only.
    pub(crate) error: Option<delu_reader::PlainFailure>,
    /// A relation check is with the provider right now.
    pub(crate) checking: bool,
    /// A provider is connected for relation checks (the footer says which parts go where).
    pub(crate) provider: bool,
    /// When the installed graph or the last check landed, Unix ms (0: not yet).
    pub(crate) last_ms: i64,
    /// Relations are still to be checked under the current prompt and model
    /// (after a prompt change or before the first check): the footer must not
    /// claim "Up to date" (review Medium).
    pub(crate) pending_recheck: bool,
}

/// Every 5 minutes (When): what changed waits to be compared until its sweep is due.
enum Sweep {
    Idle,
    Waiting { _task: Task<()> },
    Due,
}

/// A kept library estimate and what it was counted for: the build, the billed checks, the model.
type EstimateKept = ((u64, usize, String), (usize, delu_ai::MicroUsd));

/// The graph of one window's library.
pub(crate) struct GraphModel {
    core: Option<GraphCore>,
    prefs: GraphPrefs,
    /// The open library's earlier-comparison traces were read (review
    /// H2): until then an unchosen relations choice holds its first
    /// automatic comparison rather than guessing from the flag alone.
    relations_traces_checked: bool,
    build_key: Option<(bool, bool, Vec<String>, usize)>,
    embedder: Option<(Arc<dyn Embedder>, String)>,
    annotations: (Vec<Annotation>, HashMap<String, NoteKey>),
    /// The links to and from other main folders.
    outside: Vec<OutsideLink>,
    /// The library and stamp `outside` was read for.
    outside_stamp: Option<(PathBuf, u64)>,
    phase: Phase,
    building: bool,
    /// The build that runs; it goes with the library it is for.
    build_task: Option<Task<()>>,
    /// The Graph or Connections was opened while a build runs: it does not stop for anything.
    awaited: bool,
    rebuild_again: bool,
    /// Notes saved or decided on since the last build: what an update reads.
    pending: HashSet<String>,
    /// Something a patch cannot follow changed (settings, the embedder, a removal, a rescan): the next
    /// build is a full one.
    full_next: bool,
    /// A rename, move or removal landed where nothing said which notes: the next build looks at the notes on
    /// disk first and is a full one when they are not the notes the graph has.
    check_paths: bool,
    /// Dev builds: the demo proposals were made.
    #[cfg(feature = "dev-seed")]
    seeded: bool,
    /// The installed graph has no vectors (the first build ran on battery), so it cannot be patched.
    links_only_engine: bool,
    /// Whether the update that is running was asked for past the battery rules.
    update_force: bool,
    force_next: bool,
    stale: bool,
    dirty: HashSet<String>,
    removed: HashSet<String>,
    debounce: Option<Task<()>>,
    flush: Option<Task<()>>,
    sensed: Sensed,
    llm: Option<LlmHandle>,
    spend: Option<SharedSpend>,
    battery_on_ask: bool,
    gate: RelationGate,
    checked: Checked,
    usage: UsageLedger,
    checking: bool,
    check_scope: HashSet<NoteKey>,
    library_pass: bool,
    /// The note the person just asked Delu to look at, until its one call leaves.
    asked: Option<NoteKey>,
    sweep: Sweep,
    estimate: std::cell::RefCell<Option<EstimateKept>>,
    held: &'static str,
    saved: HashMap<NoteKey, Point>,
    positions: Vec<(NoteKey, Point)>,
    layout_task: Option<Task<()>>,
    layout_hot: bool,
    /// The Graph asked for a layout before the index was there: it runs when the build lands.
    layout_pending: bool,
    /// Generation of the installed graph; a layout task made for an older one must
    /// not write its places (or saved) over the new graph's (review W1/B1 race).
    build_gen: u64,
    /// The shape (notes and visible lines) the last finished layout was made for: the same shape needs no
    /// new layout, so the notes stay where they are between visits.
    layout_shape: Option<u64>,
    /// The layout last written to the cache and the shape it was made for. A graph of that shape goes back to it
    /// as it is (a read from the cache is the first read's layout), whatever layouts of other shapes came between.
    kept: Option<(u64, HashMap<NoteKey, Point>)>,
    /// A finished layout the cache does not have yet.
    layout_unsaved: bool,
    /// A layout runs that the screen waits for: the scene on screen stays until it is done (a tidy shows its way).
    layout_holds_scene: bool,
    error: Option<delu_reader::PlainFailure>,
    /// When the installed graph or the last check landed, Unix ms (0: not yet): the panel footer's
    /// "checked … ago" reads it, and only a real landing moves it.
    last_ms: i64,
    /// Note paths whose cached Graph excerpt is stale (saved, changed, moved): drained
    /// by the canvas input on its next draw and dropped there. A set, so repeated
    /// saves of one note are one entry, and capped: past the cap the oldest pending
    /// drops are forgotten rather than growing for a session that never opens the Graph.
    excerpt_drops: std::collections::HashSet<String>,
}

impl EventEmitter<GraphEvent> for GraphModel {}

/// The models of the open libraries, by folder: peer windows on one library share one model, so the
/// graph, its vectors and its one background build exist once (CONSTITUTION article 1). Weak: a
/// model goes when its last window does.
#[derive(Default)]
struct SharedGraphs(HashMap<PathBuf, WeakEntity<GraphModel>>);

impl gpui::Global for SharedGraphs {}

/// The model for the library at `root`: the one another window already opened, else `own` (if it has no
/// library, or this one), else a new one. A window calls this when it opens a library and uses what
/// it returns from then on.
pub(crate) fn shared_for(
    root: &Path,
    own: &Entity<GraphModel>,
    cx: &mut App,
) -> Entity<GraphModel> {
    if let Some(live) = cx
        .try_global::<SharedGraphs>()
        .and_then(|g| g.0.get(root))
        .and_then(WeakEntity::upgrade)
    {
        return live;
    }
    let free = own.read(cx).library().is_none_or(|r| r == root);
    let model = if free {
        own.clone()
    } else {
        cx.new(|_| GraphModel::new())
    };
    let shared = cx.default_global::<SharedGraphs>();
    shared.0.retain(|_, w| w.upgrade().is_some());
    shared.0.insert(root.to_path_buf(), model.downgrade());
    model
}

/// A switch that decides links was pressed: `own` and every other open library's graph
/// take the settings now.
pub(crate) fn switches_changed(own: &Entity<GraphModel>, cx: &mut App) {
    let prefs = crate::settings::prefs().graph;
    let mut graphs: Vec<Entity<GraphModel>> = cx
        .try_global::<SharedGraphs>()
        .map(|g| g.0.values().filter_map(WeakEntity::upgrade).collect())
        .unwrap_or_default();
    if !graphs.contains(own) {
        graphs.push(own.clone());
    }
    for graph in graphs {
        let prefs = prefs.clone();
        graph.update(cx, |g, cx| g.set_prefs(prefs, cx));
    }
}

/// What a layout was made for: the notes, their lines and their areas. The same shape needs no new layout.
fn layout_shape(n: usize, edges: &[(u32, u32, f32)], area_of: &[Option<u32>]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    n.hash(&mut h);
    for (a, b, w) in edges {
        (a, b, w.to_bits()).hash(&mut h);
    }
    area_of.hash(&mut h);
    h.finish()
}

/// The first paragraph of a note: past its header and headings, up to the next blank line.
/// The sentence of `text` that holds `needle`, such as a link as it is written.
fn sentence_around<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    let at = text.find(needle)?;
    let from = text.get(..at)?.rfind('\n').map_or(0, |i| i + 1);
    let line = text.get(from..)?.lines().next()?;
    let at = at - from;
    const ENDS: [&str; 3] = [". ", "? ", "! "];
    let start = ENDS
        .iter()
        .filter_map(|m| line.get(..at)?.rfind(m).map(|i| i + m.len()))
        .max()
        .unwrap_or(0);
    let after = at + needle.len();
    let end = ENDS
        .iter()
        .filter_map(|m| line.get(after..)?.find(m).map(|i| after + i + 1))
        .min()
        .unwrap_or(line.len());
    line.get(start..end).map(str::trim)
}

/// The first paragraph of the note at `rel` under the folder `root`.
pub(crate) fn opening_at(root: &Path, rel: &str) -> String {
    super::library::read_note_head(root, rel, 4096)
        .map_or_else(String::new, |text| first_paragraph(&text))
}

fn first_paragraph(text: &str) -> String {
    let body = match text.strip_prefix("---\n") {
        Some(rest) => rest.split_once("\n---").map_or("", |(_, after)| after),
        None => text,
    };
    body.lines()
        .map(str::trim)
        .skip_while(|l| l.is_empty() || l.starts_with('#'))
        .take_while(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn now_i64() -> i64 {
    i64::try_from(now_ms()).unwrap_or(i64::MAX)
}

impl GraphModel {
    /// A model with no library. It holds no task and no data until one is opened.
    pub(crate) fn new() -> Self {
        let prefs = GraphPrefs::default();
        Self {
            gate: RelationGate::new(prefs.hourly_cap()),
            core: None,
            prefs,
            relations_traces_checked: false,
            build_key: None,
            embedder: None,
            annotations: (Vec::new(), HashMap::new()),
            outside: Vec::new(),
            outside_stamp: None,
            phase: Phase::Off,
            building: false,
            build_task: None,
            awaited: false,
            rebuild_again: false,
            pending: HashSet::new(),
            full_next: false,
            check_paths: false,
            #[cfg(feature = "dev-seed")]
            seeded: false,
            links_only_engine: false,
            update_force: false,
            force_next: false,
            stale: false,
            dirty: HashSet::new(),
            removed: HashSet::new(),
            debounce: None,
            flush: None,
            sensed: Sensed {
                focused: true,
                on_battery: None,
                low_power: None,
            },
            llm: None,
            spend: None,
            battery_on_ask: true,
            checked: Checked::default(),
            usage: UsageLedger::default(),
            checking: false,
            check_scope: HashSet::new(),
            library_pass: false,
            asked: None,
            sweep: Sweep::Idle,
            estimate: std::cell::RefCell::default(),
            held: "",
            saved: HashMap::new(),
            positions: Vec::new(),
            layout_task: None,
            layout_hot: false,
            layout_pending: false,
            build_gen: 0,
            layout_shape: None,
            kept: None,
            layout_unsaved: false,
            excerpt_drops: std::collections::HashSet::new(),
            layout_holds_scene: false,
            error: None,
            last_ms: 0,
        }
    }

    // ---- inputs

    /// The open library's earlier-comparison traces, when the choice is
    /// still unchosen and they were not read yet (review H2): `Some` is
    /// what the disk says, `None` in the result is unreadable (hold).
    pub(crate) fn relations_traces_if_needed(&self) -> Option<bool> {
        if self.prefs.ai_relations_decided || self.relations_traces_checked {
            return None;
        }
        self.core.as_ref().and_then(GraphCore::relations_traces)
    }

    /// The graph settings this model runs on (the section in Settings).
    pub(crate) fn prefs(&self) -> &GraphPrefs {
        &self.prefs
    }

    /// Marks the traces read and re-evaluates: an unchosen choice that
    /// was held for the read may compare now (review H2).
    pub(crate) fn mark_relations_traces_checked(&mut self, cx: &mut Context<Self>) {
        self.relations_traces_checked = true;
        self.evaluate_checks(cx);
    }

    /// The folder of the open library.
    pub(crate) fn library(&self) -> Option<&Path> {
        self.core.as_ref().map(GraphCore::root)
    }

    /// Opens the library at `root` (or does nothing if it is open): reads the log and the cache, and builds.
    pub(crate) fn open_library(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.core.as_ref().is_some_and(|c| c.root() == root) {
            return;
        }
        self.close_library(cx);
        let id = format!("{:016x}", delu_graph::content_hash(&root.to_string_lossy()));
        let cache_root = crate::store::Store::settings_dir();
        let mut core = GraphCore::new(root, cache_root, &id, Box::new(UlidIds));
        core.set_rules(LinkRules::of(&self.prefs));
        self.saved = core.load().positions;
        // the shape the saved places were made for: the same shape on the next load keeps them as they are
        self.layout_shape = core.read_state("layout-shape.txt").trim().parse().ok();
        self.kept = self.layout_shape.map(|s| (s, self.saved.clone()));
        self.checked = Checked::parse(&core.read_state("checked.txt"));
        self.last_ms = core.read_state("lastcheck.txt").trim().parse().unwrap_or(0);
        self.usage = UsageLedger::parse(&core.read_state("usage.jsonl"));
        // A restart does not open a fresh hour.
        let now = now_i64();
        for r in self.usage.records().filter(|r| !r.pressed) {
            self.gate.restore(now, r.at, u32::from(r.pairs));
        }
        self.core = Some(core);
        self.phase = Phase::Loading;
        self.schedule_build(false, cx);
    }

    /// Drops everything derived from the open library (its memory goes with it).
    pub(crate) fn close_library(&mut self, cx: &mut Context<Self>) {
        self.flush_cache();
        *self = Self {
            prefs: self.prefs.clone(),
            embedder: self.embedder.clone(),
            llm: self.llm.clone(),
            spend: self.spend.clone(),
            sensed: self.sensed,
            battery_on_ask: self.battery_on_ask,
            gate: self.gate.clone(),
            // The reader pushes its contradictions when a note opens, before the graph opens its library (which
            // lands here): they belong to the workspace, not to the library's model, so they stay. Dropped, the
            // first build had no tensions and the same push later looked unchanged.
            annotations: self.annotations.clone(),
            // set for the library that is about to open, before it does
            outside: self.outside.clone(),
            outside_stamp: self.outside_stamp.clone(),
            ..Self::new()
        };
        cx.notify();
    }

    /// The saved settings (the section in Settings). A change that alters what a build makes rebuilds.
    pub(crate) fn set_prefs(&mut self, prefs: GraphPrefs, cx: &mut Context<Self>) {
        // Keep the counted starts: a fresh gate would reopen a spent hour every
        // time the cap is stepped (A10-07).
        self.gate.set_cap(prefs.hourly_cap());
        let key = prefs.build_key();
        let rebuild = self.build_key.as_ref().is_some_and(|k| *k != key);
        self.prefs = prefs;
        // Find similar notes and the left-out folders take their links away now; the build
        // that follows brings back whatever is allowed again.
        let cut = self.cut_links(cx);
        if rebuild || cut {
            self.full_next = true;
            self.schedule_build(true, cx);
        }
        self.evaluate_checks(cx);
        cx.notify();
    }

    /// Cuts the installed graph to the switches as they stand, and lets go of a model handle
    /// that was switched off. Says whether anything changed; a build is then due.
    fn cut_links(&mut self, cx: &mut Context<Self>) -> bool {
        // A closed handle never embeds again: kept, the next one would look like the same model.
        let closed = self.embedder.as_ref().is_some_and(|(e, _)| !e.available());
        if closed {
            self.embedder = None;
        }
        let rules = LinkRules::of(&self.prefs);
        let cut = self.core.as_mut().is_some_and(|c| c.set_rules(rules));
        if cut {
            self.estimate = std::cell::RefCell::default();
            cx.emit(GraphEvent::Changed);
            cx.notify();
        }
        closed || cut
    }

    /// The local embedding model, once meaning search is on; `None` turns similar notes off and frees the vectors.
    pub(crate) fn set_embedder(
        &mut self,
        e: Option<(Arc<dyn Embedder>, String)>,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let same = match (&self.embedder, &e) {
            // Peer windows each hold their own handle to the one model; the id says it is the same one.
            // A closed handle is not that model any more: the new one takes its place.
            (Some((a, ia)), Some((b, ib))) => Arc::ptr_eq(a, b) || (ia == ib && a.available()),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.embedder = e;
        if self.core.is_some() {
            self.full_next = true;
            self.schedule_build(force, cx);
        }
    }

    /// The reader's provider and keys, and the ledger of the one daily cap.
    pub(crate) fn set_llm(
        &mut self,
        llm: Option<LlmHandle>,
        spend: SharedSpend,
        battery_on_ask: bool,
        cx: &mut Context<Self>,
    ) {
        // A check of the whole library was pressed with one provider and model, at the price
        // named for them: another one needs its own press.
        if self.llm.as_ref().map(|l| &l.model) != llm.as_ref().map(|l| &l.model) {
            self.library_pass = false;
        }
        self.llm = llm;
        self.spend = Some(spend);
        self.battery_on_ask = battery_on_ask;
        self.evaluate_checks(cx);
    }

    /// The consent sheet's answer changed (or the hold first became real).
    pub(crate) fn set_disclosure_held(&mut self, held: bool, cx: &mut Context<Self>) {
        let Some(llm) = &mut self.llm else { return };
        if llm.disclosure_held == held {
            return;
        }
        llm.disclosure_held = held;
        self.evaluate_checks(cx);
    }

    /// The reader's "on battery, read only when I ask" switch.
    pub(crate) fn set_battery_on_ask(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.battery_on_ask != on {
            self.battery_on_ask = on;
            self.evaluate_checks(cx);
        }
    }

    /// The ledger of the one daily cap, shared with Delu.
    pub(crate) fn set_spend(&mut self, spend: SharedSpend, _cx: &mut Context<Self>) {
        self.spend = Some(spend);
    }

    /// The reader's contradiction annotations, for tensions (applied at the next build).
    pub(crate) fn set_annotations(
        &mut self,
        annotations: Vec<Annotation>,
        keys: HashMap<String, NoteKey>,
        cx: &mut Context<Self>,
    ) {
        let changed = self.annotations.0 != annotations;
        self.annotations = (annotations, keys);
        if changed {
            // A new or changed contradiction is a tension edge a patch does not make: build again once.
            self.full_next = true;
            // Also while the first build runs: it began with the annotations it was given (none, when the reader
            // opens after the graph), so it is queued to run again; otherwise the note's tensions would wait
            // for the next edit or for the Graph to be opened.
            if self.core.is_some() {
                self.schedule_build(false, cx);
            }
        }
    }

    /// The links between the library at `root` and other main folders. Given before the library
    /// opens, or while it is open, when a change builds it again.
    pub(crate) fn set_outside(
        &mut self,
        root: &Path,
        stamp: u64,
        links: Vec<OutsideLink>,
        cx: &mut Context<Self>,
    ) {
        self.outside_stamp = Some((root.to_path_buf(), stamp));
        if self.outside == links {
            return;
        }
        self.outside = links;
        if self.core.as_ref().is_some_and(|c| c.root() == root) {
            // a patch reads only the changed notes: it cannot take a link away
            self.full_next = true;
            self.schedule_build(false, cx);
        }
    }

    /// Whether the links given last are the ones for `root` at `stamp`.
    pub(crate) fn has_outside(&self, root: &Path, stamp: u64) -> bool {
        matches!(&self.outside_stamp, Some((at, had)) if at == root && *had == stamp)
    }

    /// Dev builds only: the mockup's proposals, once per library (see `GraphCore::dev_seed`).
    #[cfg(feature = "dev-seed")]
    pub(crate) fn dev_seed(&mut self, cx: &mut Context<Self>) {
        if self.seeded || !self.core.as_ref().is_some_and(GraphCore::ready) {
            return;
        }
        self.seeded = true;
        if self
            .core
            .as_mut()
            .is_some_and(|c| c.dev_seed(now_i64()) > 0)
        {
            cx.emit(GraphEvent::Changed);
            cx.notify();
        }
    }

    /// Focus, battery or low-power changed. Plugging in runs the updates that were waiting.
    pub(crate) fn set_env(&mut self, sensed: Sensed, cx: &mut Context<Self>) {
        let was = self.power_saving();
        self.sensed = sensed;
        if was && !self.power_saving() && self.stale {
            self.schedule_build(false, cx);
        }
        self.evaluate_checks(cx);
    }

    fn power_saving(&self) -> bool {
        self.sensed.on_battery == Some(true) || self.sensed.low_power == Some(true)
    }

    // ---- change events

    /// Files changed (saved in the editor, or seen by the watcher). Paths are relative to the library.
    /// `rescan`: the watcher lost track, so look at everything.
    pub(crate) fn notes_changed(
        &mut self,
        changed: Vec<String>,
        removed: Vec<String>,
        rescan: bool,
        cx: &mut Context<Self>,
    ) {
        // Excerpts first, whatever the graph build decides: a saved note's cached
        // excerpt is stale even when the build needs no update for it.
        if self.excerpt_drops.len() > 4096 {
            self.excerpt_drops.clear();
        }
        self.excerpt_drops
            .extend(changed.iter().chain(removed.iter()).cloned());
        let Some(core) = &self.core else { return };
        if !rescan && !core.needs_update(&changed, &removed) {
            return;
        }
        self.full_next |= rescan || removed.iter().any(|p| p.to_lowercase().ends_with(".md"));
        for p in changed.iter().filter(|p| p.to_lowercase().ends_with(".md")) {
            self.dirty.insert(p.clone());
            self.pending.insert(p.clone());
            if let Ok(k) = NoteKey::new(p) {
                self.check_scope.insert(k);
            }
        }
        self.removed.extend(removed);
        self.arm(DEBOUNCE, false, cx);
    }

    /// The sidebar renamed or moved notes (old path, new path, relative to the library). The graph on screen takes the
    /// new paths at once, keeping its scene, areas, layout and vectors: nothing is half-built and nothing dips. The
    /// graph is then built again after the debounce, because other notes' links to these may have been rewritten, and
    /// it follows the old names so a link written with one still finds its note.
    pub(crate) fn paths_moved(&mut self, moves: Vec<(String, String)>, cx: &mut Context<Self>) {
        if self.excerpt_drops.len() > 4096 {
            self.excerpt_drops.clear();
        }
        self.excerpt_drops
            .extend(moves.iter().map(|(old, _)| old.clone()));
        let Some(core) = self.core.as_mut() else {
            return;
        };
        let known: HashMap<NoteKey, NoteKey> = core.moved(&moves).into_iter().collect();
        if !known.is_empty() {
            let to = |k: &NoteKey| known.get(k).cloned();
            for (k, _) in &mut self.positions {
                if let Some(n) = to(k) {
                    *k = n;
                }
            }
            self.saved = std::mem::take(&mut self.saved)
                .into_iter()
                .map(|(k, p)| (to(&k).unwrap_or(k), p))
                .collect();
            self.check_scope = std::mem::take(&mut self.check_scope)
                .into_iter()
                .map(|k| to(&k).unwrap_or(k))
                .collect();
        }
        self.full_next = true;
        self.arm(DEBOUNCE, false, cx);
        if !known.is_empty() {
            cx.emit(GraphEvent::Changed);
            cx.notify();
        }
    }

    /// A rename or a move of notes landed (the sidebar, a title edit): which notes there are may have changed. The
    /// graph looks once, after the debounce, and builds in full only if they differ, so renaming a note and renaming
    /// it back leave its connections as they were.
    pub(crate) fn paths_changed(&mut self, cx: &mut Context<Self>) {
        if self.core.is_none() {
            return;
        }
        self.check_paths = true;
        self.arm(DEBOUNCE, false, cx);
    }

    /// The editor saved `path`.
    pub(crate) fn note_saved(&mut self, path: String, cx: &mut Context<Self>) {
        self.notes_changed(vec![path], Vec::new(), false, cx);
    }

    fn arm(&mut self, after: Duration, force: bool, cx: &mut Context<Self>) {
        self.force_next |= force;
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |m, cx| {
                m.debounce = None;
                let force = std::mem::take(&mut m.force_next);
                m.dirty.clear();
                m.removed.clear();
                m.schedule_build(force, cx);
            });
        }));
    }

    /// The Graph (or the Connections panel) was opened: bring the graph up to date even on battery.
    pub(crate) fn ensure_fresh(&mut self, cx: &mut Context<Self>) {
        self.wait_for_build(cx);
        if self.stale || !self.dirty.is_empty() || !self.removed.is_empty() {
            self.debounce = None;
            self.dirty.clear();
            self.removed.clear();
            self.schedule_build(true, cx);
        }
    }

    /// "Rebuild the graph": deletes the cache and builds again. Decisions in `.delu/` are kept.
    pub(crate) fn rebuild(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.core {
            c.clear_cache();
        }
        self.full_next = true;
        self.saved.clear();
        self.positions.clear();
        self.layout_shape = None;
        self.kept = None;
        self.layout_unsaved = false;
        // The paid-for check results stay: rebuilding the graph does not make old
        // pairs worth re-asking the model about (A10-12).
        self.schedule_build(true, cx);
    }

    // ---- building

    fn schedule_build(&mut self, force: bool, cx: &mut Context<Self>) {
        let saving = self.power_saving();
        let Some(core) = self.core.as_mut() else {
            return;
        };
        if std::mem::take(&mut self.check_paths) && core.ready() && core.paths_differ() {
            self.full_next = true;
        }
        if self.building {
            self.rebuild_again = true;
            self.force_next |= force;
            return;
        }
        // A layout still running was made for the graph before this build: drop it
        // (and its task) so it can never write places or saved over the new graph.
        if self.layout_task.is_some() {
            self.layout_task = None;
            self.layout_hot = false;
            self.layout_holds_scene = false;
            self.layout_pending = true;
        }
        let first = !core.ready();
        if saving && !force && !first {
            self.stale = true;
            // The panel footer says the update is waiting: it must redraw now, not on the next edit.
            cx.emit(GraphEvent::Changed);
            cx.notify();
            return;
        }
        // One edit is patched in, not built again: the vectors of the other notes, the neighbour lists
        // and the edges stay, and the areas are found again only when enough edges changed. On the
        // web an update runs whole in one task (it is not sliced like a build), so past the inline
        // threshold it falls through to a sliced full build below.
        let wasm_heavy = cfg!(target_family = "wasm") && core.note_count() > INLINE_UPDATE_NOTES;
        core.outside.clone_from(&self.outside);
        if !self.full_next && !self.links_only_engine && !first && !wasm_heavy {
            let paths: Vec<String> = self.pending.drain().collect();
            let embedder = self.embedder.as_ref().map(|(e, _)| e.clone());
            if let Some(job) =
                core.begin_update(paths, &self.prefs, embedder, &self.annotations, now_i64())
            {
                let notes = core.note_count();
                self.stale = false;
                self.building = true;
                self.update_force = force;
                self.run_update(job, notes, cx);
                return;
            }
        }
        self.pending.clear();
        self.full_next = false;
        // On battery the first build has links, tags and sources only; the vectors wait for the Graph.
        let links_only = saving && !force;
        self.links_only_engine = links_only;
        self.stale = links_only;
        let embedder = if links_only {
            None
        } else {
            self.embedder.clone()
        };
        let spec = core.spec(
            &self.prefs,
            embedder.as_ref().map(|(e, id)| (e.clone(), id.as_str())),
            self.annotations.clone(),
            now_i64(),
        );
        self.build_key = Some(self.prefs.build_key());
        self.building = true;
        self.phase = Phase::Building {
            done: 0,
            total: spec.paths.len(),
        };
        cx.notify();
        let mut job = BuildJob::new(spec);
        // The index of a library just opened is made while the app is at rest, until somebody waits for it. A
        // later build follows something the person did.
        self.build_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let awaited =
                    |cx: &App| !first || this.upgrade().is_none_or(|m| m.read(cx).awaited);
                still::rest(cx, awaited).await;
                let idle = !cx.update(|cx| awaited(cx));
                let (next, step) = slice(job, idle, cx).await;
                job = next;
                let more = this.update(cx, |m, cx| match step {
                    Step::More { done, total } => {
                        m.phase = Phase::Building { done, total };
                        // Index progress is news to the panel footer, not only to the model. Off the
                        // main thread it is over before the words could be read.
                        #[cfg(target_family = "wasm")]
                        {
                            cx.emit(GraphEvent::Changed);
                            cx.notify();
                        }
                        true
                    }
                    Step::Done(built) => {
                        m.finish_build(*built, cx);
                        false
                    }
                });
                if !more.unwrap_or(false) {
                    break;
                }
                #[cfg(target_family = "wasm")]
                cx.background_executor().timer(WEB_PAUSE).await;
            }
        }));
    }

    /// Somebody looks at what a running build is making.
    fn wait_for_build(&mut self, cx: &mut Context<Self>) {
        if self.building {
            self.awaited = true;
            still::wake(cx);
        }
    }

    fn run_update(&mut self, job: super::build::UpdateJob, notes: usize, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if notes > INLINE_UPDATE_NOTES {
            cx.spawn(async move |this, cx| {
                let out = cx
                    .background_executor()
                    .spawn(async move { job.run() })
                    .await;
                let _ = this.update(cx, |m, cx| m.finish_update(out, cx));
            })
            .detach();
            return;
        }
        let _ = notes;
        let out = job.run();
        self.finish_update(out, cx);
    }

    fn finish_update(&mut self, out: UpdateOutcome, cx: &mut Context<Self>) {
        self.build_gen += 1;
        self.building = false;
        self.awaited = false;
        let Some(core) = self.core.as_mut() else {
            return;
        };
        if !core.finish_update(out) {
            // Something a patch cannot follow (a new note, a question): build in full.
            self.full_next = true;
            let force = self.update_force;
            self.schedule_build(force, cx);
            return;
        }
        self.after_install(cx);
    }

    fn finish_build(&mut self, built: Built, cx: &mut Context<Self>) {
        self.build_gen += 1;
        self.building = false;
        self.awaited = false;
        let Some(core) = self.core.as_mut() else {
            return;
        };
        core.install(built);
        self.after_install(cx);
    }

    fn after_install(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Ready;
        self.error = None;
        // A graph that was laid out is laid out again for what the build made (a note renamed or added, ties found
        // with the embedder): the same shape keeps its places, another is started afresh or from places that still
        // fit. Laying out is what draws the notes, so the scene on screen waits for it.
        // A layout still running was made for the graph before this build: it is dropped and started again, or it would
        // finish with places for ties and areas the graph no longer has.
        let relayout = self.layout_pending || self.layout_hot || !self.positions.is_empty();
        if relayout {
            self.request_layout(false, cx);
        }
        self.flush = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CACHE_FLUSH).await;
            let _ = this.update(cx, |m, _| {
                m.flush = None;
                m.flush_cache();
            });
        }));
        // The installed graph is the news, layout or not: the panel and the top bar read it now.
        // Holding the event for the layout's finish left a landed tension or proposal invisible
        // until the next keystroke whenever that layout deferred (no engine yet, a build in
        // flight, a plan that walks away) — the layout still emits when it lands.
        self.last_ms = now_i64();
        cx.emit(GraphEvent::Changed);
        cx.notify();
        if std::mem::take(&mut self.rebuild_again) {
            let force = std::mem::take(&mut self.force_next);
            self.schedule_build(force, cx);
        } else {
            self.evaluate_checks(cx);
        }
    }

    /// Writes what is due to the cache (also on quit).
    pub(crate) fn flush_cache(&mut self) {
        self.persist_layout();
        let id = self
            .embedder
            .as_ref()
            .map(|(_, id)| id.clone())
            .unwrap_or_default();
        if let Some(c) = &mut self.core {
            c.flush_cache(&id);
            c.write_state("checked.txt", &self.checked.to_text());
            c.write_state("usage.jsonl", &self.usage.to_text());
        }
    }
    /// A deferred layout asks again (the scene asks each frame while one is pending):
    /// cheap when it must defer again, and it lands the moment the blocker clears.
    pub(crate) fn retry_pending_layout(&mut self, cx: &mut Context<Self>) {
        if self.layout_pending {
            self.request_layout(false, cx);
        }
    }

    // ---- layout

    /// Every note is where it will stay: nothing is being built or laid out.
    pub(crate) fn placed(&self) -> bool {
        !self.building && !self.layout_hot && !self.layout_pending && !self.positions.is_empty()
    }

    /// Lays the graph out ahead of the Graph being opened, unless that is done or under way.
    pub(crate) fn place(&mut self, cx: &mut Context<Self>) {
        if !self.placed() && !self.layout_hot {
            self.request_layout(false, cx);
        }
    }

    /// Lays the graph out, as the Graph canvas asks when it opens. `tidy`: a fresh layout the person asked
    /// for. On battery nothing runs unless `tidy`, and then for a capped number of ticks.
    pub(crate) fn request_layout(&mut self, tidy: bool, cx: &mut Context<Self>) {
        // no index yet (the Graph opened first, as after a reload on it): lay out when it lands
        if self.core.as_ref().and_then(GraphCore::petgraph).is_none() {
            self.layout_pending = true;
            self.wait_for_build(cx);
            return;
        }
        // A build in flight, a links-only engine awaiting its full build, or the
        // embedder still to land (its build adds the similar ties) lays out nothing
        // yet: a layout made for a partial graph, then warmed into the full one,
        // lands somewhere a fresh load never goes. The install that follows
        // re-asks (`after_install`), so deferring only waits for the complete graph.
        // (An embedder still to land does not defer: its rebuild installs through
        // the same path, and the warm start carries the places over.)
        if !tidy && (self.building || self.links_only_engine) {
            self.layout_pending = true;
            return;
        }
        self.layout_pending = false;
        let Some(core) = &self.core else { return };
        let Some(pg) = core.petgraph() else { return };
        let data = pg.data();
        // Note-level layout rows (compact indexes): idea, tag and source nodes never enter
        // the layout, so ideas cannot move a note (graph-idea-nodes 4.1/4.5).
        let notes: Vec<(usize, NoteKey)> = data
            .note_nodes()
            .enumerate()
            .map(|(i, (_, n))| (i, n.key.clone()))
            .collect();
        let mut layout_data =
            delu_graph::layout_data_for(data, &|k| pg.area_of(k), &|k| self.saved.get(k).copied());
        let n = layout_data.n;
        let shape = layout_shape(n, &layout_data.edges, &layout_data.area_of);
        // The shape of the layout in the cache: its places are the answer, whatever was laid out since (a graph read
        // before its ties were found has another shape, and laying that out must not change what this one gets).
        let kept = if tidy {
            None
        } else {
            self.kept
                .as_ref()
                .filter(|(s, at)| *s == shape && notes.iter().all(|(_, k)| at.contains_key(k)))
                .map(|(_, at)| at)
        };
        if let Some(at) = kept {
            for (i, k) in &notes {
                if let Some(s) = layout_data.saved.get_mut(*i) {
                    *s = at.get(k).copied();
                }
            }
            self.layout_shape = Some(shape);
        } else if !delu_graph::saved_fit_areas(
            &layout_data.saved,
            &layout_data.area_of,
            &LayoutConfig::default(),
        ) {
            // Places saved for other areas (the graph was built with other ties since) are not started from: the
            // same library gives the same layout whatever came before.
            layout_data.saved = vec![None; n];
            self.layout_shape = None;
        }
        let fraction = if notes.is_empty() {
            0.0
        } else {
            notes
                .iter()
                .filter(|(i, _)| layout_data.saved.get(*i).is_some_and(Option::is_some))
                .count() as f32
                / notes.len() as f32
        };
        let power = if self.power_saving() && !self.prefs.layout_on_battery {
            Power::Battery
        } else {
            Power::Normal
        };
        let cfg = LayoutConfig::default();
        let input = layout_data.input();
        // every note has its place and the lines are the ones it was made for: nothing to settle
        let plan = if !tidy && fraction >= 1.0 && self.layout_shape == Some(shape) {
            LayoutPlan::Keep
        } else {
            plan_layout(power, fraction, tidy, &cfg)
        };
        self.layout_shape = Some(shape);
        let mut layout = Layout::start(&input, cfg);
        let cap = match plan {
            LayoutPlan::Keep => {
                // Saved places from before areas were packed apart: moved apart now, the same every load.
                layout.pack();
                self.positions = Self::collect(&notes, layout.positions());
                self.saved = self.positions.iter().cloned().collect();
                cx.emit(GraphEvent::Changed);
                cx.notify();
                return;
            }
            LayoutPlan::Warm { alpha } => {
                layout.reheat(alpha);
                MAX_TICKS
            }
            LayoutPlan::Fresh { max_ticks } => max_ticks.unwrap_or(MAX_TICKS),
            _ => return,
        };
        self.layout_hot = true;
        let task_gen = self.build_gen;
        self.layout_holds_scene = !tidy;
        cx.notify();
        #[cfg(not(target_family = "wasm"))]
        {
            self.layout_task = Some(cx.spawn(async move |this, cx| {
                let done = cx
                    .background_executor()
                    .spawn(async move {
                        layout.run(cap);
                        layout.pack();
                        layout
                    })
                    .await;
                let _ = this.update(cx, |m, cx| {
                    m.finish_layout(&notes, done.positions(), task_gen, cx)
                });
            }));
        }
        #[cfg(target_family = "wasm")]
        {
            self.layout_task = Some(cx.spawn(async move |this, cx| {
                let mut ticks = 0;
                loop {
                    let settled = web_slice(|| {
                        let progress = layout.step(WEB_TICKS);
                        ticks += WEB_TICKS;
                        (matches!(progress, LayoutProgress::Settled) || ticks >= cap).then_some(())
                    })
                    .is_some();
                    if settled {
                        layout.pack();
                    }
                    let stale = this
                        .update(cx, |m, cx| {
                            if task_gen != m.build_gen {
                                // Superseded by a newer build: stop without writing.
                                m.layout_hot = false;
                                m.layout_holds_scene = false;
                                m.layout_task = None;
                                return true;
                            }
                            if settled {
                                m.finish_layout(&notes, layout.positions(), task_gen, cx);
                            } else {
                                m.positions = Self::collect(&notes, layout.positions());
                                cx.emit(GraphEvent::Changed);
                            }
                            settled
                        })
                        .unwrap_or(true);
                    if settled || stale {
                        break;
                    }
                    cx.background_executor().timer(WEB_PAUSE).await;
                }
            }));
        }
    }

    fn collect(notes: &[(usize, NoteKey)], pos: &[Point]) -> Vec<(NoteKey, Point)> {
        notes
            .iter()
            .filter_map(|(i, k)| pos.get(*i).map(|p| (k.clone(), *p)))
            .collect()
    }

    /// Writes the layout on screen to the cache, with the shape it was made for.
    fn persist_layout(&mut self) {
        if !self.layout_unsaved || self.layout_hot {
            return;
        }
        let (Some(c), Some(shape)) = (&self.core, self.layout_shape) else {
            return;
        };
        c.save_layout(&self.positions);
        c.write_state("layout-shape.txt", &shape.to_string());
        self.kept = Some((shape, self.saved.clone()));
        self.layout_unsaved = false;
    }

    fn finish_layout(
        &mut self,
        notes: &[(usize, NoteKey)],
        pos: &[Point],
        task_gen: u64,
        cx: &mut Context<Self>,
    ) {
        if task_gen != self.build_gen {
            self.layout_hot = false;
            self.layout_holds_scene = false;
            self.layout_task = None;
            return;
        }
        self.positions = Self::collect(notes, pos);
        self.saved = self.positions.iter().cloned().collect();
        self.layout_hot = false;
        self.layout_holds_scene = false;
        self.layout_task = None;
        // The layout is written with the cache, a minute after the last build, not as each lands: a graph read before its
        // ties were found is laid out for now, and what the next read of this library starts from is the layout of
        // the graph that settled. With no write due (a layout the person asked for) it is written now.
        self.layout_unsaved = true;
        if self.flush.is_none() {
            self.persist_layout();
        }
        cx.emit(GraphEvent::Changed);
        cx.notify();
    }

    // ---- relation checks

    /// Whether relation checks owe the current consent sheet: the person
    /// answered yes to an older sheet that did not name the pairs (see
    /// `relations_consent_stale`). Ordinary reads are not held by this.
    fn relations_consent_stale(&self, cx: &mut App) -> bool {
        let prefs = crate::settings::prefs().reader;
        let choice = crate::delu_settings::reader_choice(cx);
        crate::delu_settings::relations_consent_stale(&prefs, Some(&choice))
    }

    /// Starts the next relation check if relations are on, a note changed, every gate allows it
    /// and there is something worth asking. Called after events; it never loops on a timer.
    pub(crate) fn evaluate_checks(&mut self, cx: &mut Context<Self>) {
        // A store that did not answer holds every automatic check until a person acts; the
        // person's own "Check the whole library once" asks it again.
        let key_held =
            !self.library_pass && self.llm.as_ref().is_some_and(|l| l.key_hold.held(now_ms()));
        let held = checks::held_reason(
            self.sensed,
            self.battery_on_ask,
            crate::settings::prefs().reader.tensions_row
                && self
                    .prefs
                    .ai_relations_may_run(self.relations_traces_checked),
            self.llm.as_ref().is_some_and(|l| l.disclosure_held)
                || self.relations_consent_stale(cx),
            self.llm.as_ref().and_then(|l| l.refusal.as_deref()),
            key_held,
        );
        if held != self.held {
            self.held = held;
            // The panel footer names the hold: a hold that lands while the panel is open must
            // redraw it, not wait for the next keystroke.
            cx.emit(GraphEvent::Changed);
            cx.notify();
        }
        // With Find similar notes off nothing is compared. What already waits is kept and
        // planned again when it is on: the switch is not an answer about those notes. A check
        // of the whole library ends: the press must not come back with the switch.
        let similar = LinkRules::of(&self.prefs).similar();
        if !similar || held == "off" {
            self.library_pass = false;
        }
        if !similar {
            return;
        }
        // A note asked about goes first, also when comparing waits for a press.
        let asked = self.asked.clone().filter(|_| !self.library_pass);
        if self.check_scope.is_empty() && !self.library_pass && asked.is_none() {
            self.sweep = Sweep::Idle;
            return;
        }
        if self.checking
            || self.building
            || !held.is_empty()
            || (asked.is_none() && !self.when_allows(cx))
        {
            return;
        }
        let (Some(core), Some(llm)) = (self.core.as_ref(), self.llm.clone()) else {
            return;
        };
        if !core.ready() {
            return;
        }
        // Pairs come from similar notes alone. With none loaded, ask for them and keep
        // what changed for when they are; on battery their vectors wait for the Graph.
        if self.embedder.is_none() && (self.prefs.similar || self.prefs.same_question) {
            if !self.power_saving() {
                cx.emit(GraphEvent::NeedSimilar);
            }
            return;
        }
        let session = SessionKey::derive(&["delu-graph", core.vault_id()]);
        let scope = match &asked {
            Some(note) => Some(HashSet::from([note.clone()])),
            None => (!self.library_pass).then(|| self.check_scope.clone()),
        };
        // what the person pressed is held by the day's limit alone
        let pressed = self.library_pass || asked.is_some();
        // One call carries as many pairs as the hour's limit lets it, and is not split to
        // fill what is left of an hour: the rules it sends cost the same for one pair as for five.
        // A pressed check is not held by the hour, so its calls are full.
        let most = if pressed {
            checks::MAX_PAIRS
        } else {
            checks::MAX_PAIRS.min(self.gate.cap() as usize)
        };
        let Some(mut plan) = checks::plan(
            core,
            &self.prefs,
            scope.as_ref(),
            &self.checked,
            &llm.model,
            Some(session),
            most,
        ) else {
            // nothing of the asked note is left to compare: what else waits goes on
            if asked.is_some() {
                self.asked = None;
                return self.evaluate_checks(cx);
            }
            self.check_scope.clear();
            self.library_pass = false;
            return;
        };
        plan.pressed = pressed;
        plan.asked = asked.is_some();
        let now = now_ms();
        let allowed = match &self.spend {
            Some(s) if plan.pressed => s.borrow().start_pressed_check(now),
            Some(s) => s.borrow().start_relation_check(
                &mut self.gate,
                now,
                u32::try_from(plan.pairs.len()).unwrap_or(u32::MAX),
            ),
            None => Ok(()),
        };
        // one call: asked or not, it is not tried again by itself
        self.asked = None;
        if let Err(d) = allowed {
            self.held = checks::denied_reason(d);
            cx.emit(GraphEvent::Changed);
            cx.notify();
            return;
        }
        self.checking = true;
        // Starting a check clears the old failure (review Medium): the footer
        // shows the run, and a fresh failure replaces the line if it fails too.
        self.error = None;
        // The footer switches to "checking now" at once, not when the reply lands.
        cx.emit(GraphEvent::Changed);
        cx.notify();
        let client = llm.client.clone();
        let mut req = plan.request.clone();
        let (mut model, test_double) = (llm.model.clone(), llm.test_double);
        // Relation checks run on the light tier where the provider has a tier map (delu_ai::AiTask).
        if let Some(t) = model
            .provider
            .tier_model_for(delu_ai::AiTask::RelationCheck.default_tier(), &model.model)
        {
            model.model.clone_from(&t.model);
            req.model = model.clone();
            req.thinking = t.thinking;
            req.max_output_tokens = req
                .max_output_tokens
                .map(|n| n + delu_ai::thinking_headroom(t.thinking));
        }
        let at = i64::try_from(now).unwrap_or(i64::MAX);
        cx.spawn(async move |this, cx| {
            // The switches may have moved since this was planned.
            if !this
                .update(cx, |m, cx| {
                    let send = m.may_still_send(&plan, at, cx);
                    if send {
                        m.note_sent(at, &plan, &model, test_double);
                    }
                    send
                })
                .unwrap_or(false)
            {
                return;
            }
            let t0 = web_time::Instant::now();
            #[cfg(not(target_family = "wasm"))]
            let result = {
                let c = client.clone();
                cx.background_executor()
                    .spawn(async move { c.complete(req).await })
                    .await
            };
            #[cfg(target_family = "wasm")]
            let result = client.complete(req).await;
            let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = this.update(cx, |m, cx| {
                m.finish_check(&plan, at, &model, test_double, result, ms, cx)
            });
        })
        .detach();
    }

    /// One look at this note's pairs that were not compared yet, because the person just asked: one call of at most 5 pairs, inside the day's limit, also
    /// when comparing otherwise waits for a press. It waits for similar notes where they are
    /// still on their way.
    pub(crate) fn look_at(&mut self, path: &str, cx: &mut Context<Self>) {
        let Ok(key) = NoteKey::new(path) else {
            return;
        };
        self.asked = Some(key);
        self.evaluate_checks(cx);
    }

    /// Comparing Delu starts by itself runs inside When: after each
    /// paragraph, at once; every 5 minutes, when the sweep comes due; only when I ask, never.
    /// A check of the whole library is the person asking, so When does not hold it.
    fn when_allows(&mut self, cx: &mut Context<Self>) -> bool {
        if self.library_pass {
            return true;
        }
        match crate::settings::prefs().reader.cadence {
            Cadence::Paragraph => true,
            Cadence::OnAsk => false,
            Cadence::FiveMinutes => match self.sweep {
                Sweep::Due => true,
                Sweep::Waiting { .. } => false,
                Sweep::Idle => {
                    let task = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SWEEP).await;
                        let _ = this.update(cx, |m, cx| {
                            m.sweep = Sweep::Due;
                            m.evaluate_checks(cx);
                        });
                    });
                    self.sweep = Sweep::Waiting { _task: task };
                    false
                }
            },
        }
    }

    /// Whether every pair of a planned check may still be compared. If not, nothing of it
    /// is sent and what is still allowed is planned again.
    fn may_still_send(&mut self, plan: &checks::Plan, at: i64, cx: &mut Context<Self>) -> bool {
        let rules = LinkRules::of(&self.prefs);
        if plan.pairs.iter().all(|p| rules.may_compare(&p.a, &p.b)) {
            return true;
        }
        self.gate.release(at);
        self.checking = false;
        cx.emit(GraphEvent::Changed);
        cx.notify();
        self.evaluate_checks(cx);
        false
    }

    /// Writes a call into the ledger as it leaves: the hourly limit is filled from it after
    /// a restart, whatever the call comes to.
    fn note_sent(&mut self, at: i64, plan: &checks::Plan, model: &ModelRef, test_double: bool) {
        let record = UsageRecord::new(
            at,
            &model.to_string(),
            &delu_ai::Usage::default(),
            0,
            0,
            plan.pairs.len(),
            0,
            test_double,
        );
        self.usage.push(record.pressed(plan.pressed));
        if let Some(c) = &self.core {
            c.write_state("usage.jsonl", &self.usage.to_text());
        }
    }

    fn finish_check(
        &mut self,
        plan: &checks::Plan,
        at: i64,
        model: &ModelRef,
        test_double: bool,
        result: Result<CompletionResponse, LlmError>,
        ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        let now = now_ms();
        // A fallback reply names the model that answered; log, spend and the proposal's
        // author line carry that model, never the requested one.
        let effective = delu_ai::ModelRef {
            provider: model.provider.clone(),
            model: result
                .as_ref()
                .ok()
                .and_then(|r| (!r.model.is_empty()).then(|| r.model.clone()))
                .unwrap_or_else(|| model.model.clone()),
        };
        let model = &effective;
        let name = model.to_string();
        if !test_double {
            let usage = result.as_ref().map(|r| r.usage).unwrap_or_default();
            let cost_micro = crate::delu_reader::runtime::logged_cost(
                &model.model,
                &usage,
                model.provider.is_local(),
            );
            crate::delu_reader::decide::log_call(crate::delu_reader::decide::Call {
                at_ms: now,
                task: "relation_check",
                model: model.model.clone(),
                ms,
                first_card_ms: None,
                usage,
                cost_micro,
                error: result.as_ref().err().map(ToString::to_string),
            });
        }
        match result {
            Ok(resp) => {
                let cost = match (&self.spend, test_double) {
                    (Some(s), false) => {
                        let mut s = s.borrow_mut();
                        let c = s.record(now, &model.model, &resp.usage, model.provider.is_local());
                        let (day, micro, runs) = s.snapshot(now);
                        cx.emit(GraphEvent::Spend(day, micro, runs));
                        c.0
                    }
                    _ => 0,
                };
                let answer = checks::answer_of(&resp.text, model.provider.is_local());
                let rules = LinkRules::of(&self.prefs);
                let applied = self.core.as_mut().map(|c| {
                    // A reply that lands after a switch moved is read under the new one.
                    c.set_rules(rules);
                    checks::apply_reply(c, plan, &answer, &name, i64::try_from(now).unwrap_or(0))
                });
                let proposed = match applied {
                    Some(Ok(o)) => {
                        for k in o.checked {
                            self.checked.add(k);
                        }
                        self.error = None;
                        o.proposed
                    }
                    Some(Err(e)) => {
                        // The reply's raw text (and the schema complaint inside it) goes
                        // to the log; the status carries the one plain line.
                        if !test_double {
                            crate::delu_reader::decide::log_call(
                                crate::delu_reader::decide::Call {
                                    at_ms: now,
                                    task: "relation_check",
                                    model: model.model.clone(),
                                    ms,
                                    first_card_ms: None,
                                    usage: resp.usage,
                                    cost_micro: 0,
                                    error: Some(e.clone()),
                                },
                            );
                        }
                        self.error = Some(delu_reader::plain_llm_failure(
                            &LlmError::InvalidResponse(String::new()),
                            now,
                            crate::delu_reader::env::tz_offset_ms(),
                        ));
                        self.check_scope.clear();
                        self.library_pass = false;
                        0
                    }
                    None => 0,
                };
                let record = UsageRecord::new(
                    at,
                    &name,
                    &resp.usage,
                    ms,
                    cost,
                    plan.pairs.len(),
                    proposed,
                    test_double,
                );
                self.usage.settle(record.pressed(plan.pressed));
                if let Some(c) = &self.core {
                    c.write_state("usage.jsonl", &self.usage.to_text());
                    c.write_state("checked.txt", &self.checked.to_text());
                }
                if plan.asked && proposed > 0 {
                    cx.emit(GraphEvent::Looked(
                        plan.pairs
                            .iter()
                            .map(|p| (p.a.as_str().to_owned(), p.b.as_str().to_owned()))
                            .collect(),
                    ));
                }
                // What is left to compare changed; the ledger's length did not.
                self.estimate.borrow_mut().take();
                self.last_ms = i64::try_from(now).unwrap_or(0);
                // The last check time is kept on this device (review Medium):
                // after a restart the footer still says when checks last landed.
                if let Some(c) = &self.core {
                    c.write_state("lastcheck.txt", &self.last_ms.to_string());
                }
                cx.emit(GraphEvent::Changed);
                cx.notify();
                self.evaluate_checks(cx);
            }
            Err(e) => {
                // One failed call is not retried by itself; the next change asks again.
                // The raw error is already in the call log (finish_check logs it before
                // this match); the status carries only the plain line.
                self.error = Some(delu_reader::plain_llm_failure(
                    &e,
                    now,
                    crate::delu_reader::env::tz_offset_ms(),
                ));
                self.check_scope.clear();
                self.library_pass = false;
                if matches!(e, LlmError::KeyUnreachable) {
                    cx.emit(GraphEvent::KeyUnreachable);
                }
                cx.emit(GraphEvent::Changed);
                cx.notify();
            }
        }
    }

    /// A fresh hourly allowance, for tests that send more than an hour allows.
    #[cfg(test)]
    pub(crate) fn reset_gate_for_test(&mut self) {
        self.gate = RelationGate::new(self.prefs.hourly_cap());
    }

    /// "Check the whole library once": how many pairs and about what it costs, before anything is sent.
    /// Counting the pairs walks the whole library, so the answer is kept until the graph is
    /// rebuilt, a check is billed or the model changes: the Tensions view asks on every frame.
    pub(crate) fn library_estimate(&self) -> (usize, delu_ai::MicroUsd) {
        let key = (
            self.build_gen,
            self.usage.records().count(),
            self.llm
                .as_ref()
                .map(|l| l.model.to_string())
                .unwrap_or_default(),
        );
        if let Some((k, v)) = self.estimate.borrow().as_ref()
            && *k == key
        {
            return *v;
        }
        let v = self.count_library();
        *self.estimate.borrow_mut() = Some((key, v));
        v
    }

    fn count_library(&self) -> (usize, delu_ai::MicroUsd) {
        let Some(core) = &self.core else {
            return (0, delu_ai::MicroUsd(0));
        };
        let model = self
            .llm
            .as_ref()
            .map(|l| l.model.to_string())
            .unwrap_or_default();
        let pairs =
            checks::candidates(core, &self.prefs, None, &self.checked, &model, usize::MAX).len();
        let calls = pairs.div_ceil(checks::MAX_PAIRS);
        // A model on this computer has no price to estimate with.
        let local = self
            .llm
            .as_ref()
            .is_some_and(|l| l.model.provider.is_local());
        let per = if local {
            0
        } else {
            self.usage
                .records()
                // A failed call cost nothing and says nothing about the next one.
                .filter(|r| !r.test_double && r.cost_micro > 0)
                .map(|r| r.cost_micro)
                .max()
                .unwrap_or(1_000)
        };
        // The person is told how many pairs; the money follows the calls, several pairs each.
        (pairs, delu_ai::MicroUsd(per * calls as u64))
    }

    /// Whether a check of the whole library is under way or waiting.
    pub(crate) fn library_pass_running(&self) -> bool {
        self.library_pass
    }

    /// Stop: no further call leaves. One already sent is paid for, so its answer is kept.
    pub(crate) fn stop_library_pass(&mut self, cx: &mut Context<Self>) {
        self.library_pass = false;
        cx.emit(GraphEvent::Changed);
        cx.notify();
    }

    /// Starts a check of the whole library, inside today's dollar cap.
    pub(crate) fn start_library_pass(&mut self, asked_by: EntityId, cx: &mut Context<Self>) {
        if self.llm.as_ref().is_some_and(|l| l.disclosure_held) || self.relations_consent_stale(cx)
        {
            cx.emit(GraphEvent::Consent(asked_by));
            return;
        }
        // Off, a press asks for nothing: it must not wait and leave when the switch comes back.
        if !LinkRules::of(&self.prefs).similar() {
            return;
        }
        self.library_pass = true;
        self.evaluate_checks(cx);
    }

    // ---- decisions: the person's actions

    fn after_decision(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.settle_decision(path, DECISION_DEBOUNCE, cx);
    }

    fn settle_decision(&mut self, path: Option<String>, wait: Duration, cx: &mut Context<Self>) {
        if let Some(p) = path {
            self.dirty.insert(p.clone());
            self.pending.insert(p);
        }
        self.arm(wait, true, cx);
        cx.emit(GraphEvent::Changed);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn found_edges(&self, path: Option<&str>) -> Vec<delu_graph::EdgeView> {
        self.core
            .as_ref()
            .map_or_else(Vec::new, |c| c.found_edges(path))
    }

    /// The first paragraph of the note at `rel`, as a card's passage.
    pub(crate) fn opening(&self, rel: &str) -> String {
        self.core
            .as_ref()
            .map_or_else(String::new, |core| opening_at(core.root(), rel))
    }

    /// The whole sentence of the note at `rel` around `quote`; `None` when it is not there.
    pub(crate) fn sentence_with(&self, rel: &str, quote: &str) -> Option<String> {
        let core = self.core.as_ref()?;
        let text = super::library::read_note_head(core.root(), rel, 64 * 1024)?;
        sentence_around(&text, quote).map(str::to_owned)
    }

    /// The cards of the note at `path`; `writable` is false for a note that cannot be changed.
    pub(crate) fn cards(&self, path: &str, writable: bool) -> Vec<delu_graph::Card> {
        self.core
            .as_ref()
            .map_or_else(Vec::new, |c| c.cards(path, writable))
    }

    /// `held` with `others` beside it and the lines between them, those `keep` keeps. None while
    /// there is no graph yet.
    pub(crate) fn note_lines(
        &self,
        held: &NoteKey,
        others: &[NoteKey],
        texts: &dyn delu_graph::NoteTexts,
        keep: &dyn Fn(&delu_graph::Edge) -> bool,
    ) -> Option<delu_graph::NoteLines> {
        let engine = self.core.as_ref()?.petgraph()?;
        Some(delu_graph::note_lines(held, others, engine, texts, keep))
    }

    /// One choice of a card's menu.
    pub(crate) fn pick(
        &mut self,
        card: &delu_graph::Card,
        pick: delu_graph::Pick,
        cx: &mut Context<Self>,
    ) -> Result<Picked, ActionError> {
        let core = self
            .core
            .as_mut()
            .ok_or_else(|| ActionError("No library is open.".into()))?;
        let done = core.pick(card, pick, now_i64())?;
        self.after_pick(done.written.as_ref(), cx);
        Ok(done)
    }

    /// Puts one choice back.
    pub(crate) fn undo_pick(
        &mut self,
        undo: &PickUndo,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        let core = self
            .core
            .as_mut()
            .ok_or_else(|| ActionError("No library is open.".into()))?;
        let written = core.undo_pick(undo, now_i64())?;
        self.after_pick(written.as_ref(), cx);
        Ok(())
    }

    fn after_pick(&mut self, written: Option<&NoteKey>, cx: &mut Context<Self>) {
        let path = written.map(|n| n.as_str().to_owned());
        if let Some(p) = &path {
            cx.emit(GraphEvent::NoteWritten(p.clone()));
        }
        // A patch of one note drops the lines the margin notes drew from it: build whole.
        self.full_next |= path.is_some();
        // The person just pressed: the card and the counts follow at once.
        self.settle_decision(path, Duration::ZERO, cx);
    }

    /// "Not related": nothing is written to any note.
    pub(crate) fn dismiss(
        &mut self,
        edge: &EdgeId,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        let core = self
            .core
            .as_mut()
            .ok_or_else(|| ActionError("No library is open.".into()))?;
        core.dismiss(edge, now_i64())?;
        self.after_decision(None, cx);
        Ok(())
    }

    /// "Not related" for a live passage hit: logs the passage-basis dismissal on the
    /// derived SimilarTo edge; nothing is written to any note.
    pub(crate) fn dismiss_passage(
        &mut self,
        a: &NoteKey,
        b: &NoteKey,
        basis: String,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        let core = self
            .core
            .as_mut()
            .ok_or_else(|| ActionError("No library is open.".into()))?;
        core.dismiss_passage(a, b, basis, now_i64())?;
        self.after_decision(None, cx);
        Ok(())
    }

    // ---- what the UI reads

    /// The engine, for anything the typed helpers below do not cover.
    pub(crate) fn engine(&self) -> Option<&dyn GraphEngine> {
        self.core.as_ref().and_then(GraphCore::engine)
    }

    /// Passages similar to `text` in the other notes, best first, at most five, using
    /// the embedder `set_embedder` handed to the model. Empty with no embedder, no
    /// library, an invalid `exclude_rel`, or before the similarity index is built.
    /// The caller filters passage-dismissed hits and grounds the quotes.
    pub(crate) fn live_query(&self, text: &str, exclude_rel: &str) -> Vec<SimilarPassage> {
        let (Some(core), Some((embedder, _))) = (&self.core, &self.embedder) else {
            return Vec::new();
        };
        let Ok(exclude) = NoteKey::new(exclude_rel) else {
            return Vec::new();
        };
        core.live_query(embedder.as_ref(), &exclude, text, LIVE_QUERY_K)
    }

    /// True once a build has installed a similarity index (the block table the live
    /// query reads); the live group shows its indexing state until then.
    pub(crate) fn similar_ready(&self) -> bool {
        self.core.as_ref().is_some_and(GraphCore::similar_ready)
    }

    /// The raw passage dismissals ((derived edge, basis) pairs) the live query filters
    /// by. Empty with no library. Read once per debounced query.
    pub(crate) fn passage_dismissals(&mut self) -> Vec<(delu_graph::EdgeId, String)> {
        self.core
            .as_mut()
            .map_or_else(Vec::new, GraphCore::passage_dismissals)
    }

    /// The current text of a few notes, for grounding live hits. Empty with no library.
    pub(crate) fn live_texts(
        &self,
        keys: &[&delu_graph::NoteKey],
    ) -> std::collections::HashMap<delu_graph::NoteKey, String> {
        self.core
            .as_ref()
            .map_or_else(std::collections::HashMap::new, |c| c.texts(keys))
    }

    /// The note paths whose cached excerpt went stale since the last drain (graph-zoom
    /// slice 1). The canvas drops them on its next draw.
    pub(crate) fn take_excerpt_drops(&mut self) -> Vec<String> {
        self.excerpt_drops.drain().collect()
    }

    /// Sources this note and another both cite, one row per source.
    pub(crate) fn shared_cites(&self, path: &str) -> Vec<crate::delu_graph::core::SharedCite> {
        self.core
            .as_ref()
            .map(|c| c.shared_cites(path))
            .unwrap_or_default()
    }

    /// Connections of a note, grouped by relation (backs up, expands on, pulls against, same question, ...).
    pub(crate) fn connections(&self, path: &str) -> Vec<(EdgeType, Vec<Hop>)> {
        self.core
            .as_ref()
            .map(|c| c.connections(path))
            .unwrap_or_default()
    }

    /// Tensions of a note, or of the library.
    pub(crate) fn tensions(&self, path: Option<&str>) -> Vec<Tension> {
        self.core
            .as_ref()
            .map(|c| c.tensions(path))
            .unwrap_or_default()
    }

    /// The cheapest chain of connections between two notes.
    pub(crate) fn path(&self, from: &str, to: &str) -> Option<GraphPath> {
        self.core.as_ref().and_then(|c| c.path(from, to))
    }

    /// The graph data, for the Graph canvas.
    pub(crate) fn data(&self) -> Option<&delu_graph::GraphData> {
        self.core
            .as_ref()
            .and_then(GraphCore::petgraph)
            .map(delu_graph::PetGraphEngine::data)
    }

    /// One card per pair of the graph [`Self::data`] gives.
    pub(crate) fn card_table(&self) -> Option<&delu_graph::Cards> {
        self.core.as_ref().map(GraphCore::card_table)
    }

    /// The area a note is in.
    pub(crate) fn area_of(&self, key: &NoteKey) -> Option<u32> {
        self.core.as_ref().and_then(|c| c.area_of(key))
    }

    /// A path that avoids some notes and leaves out the direct line between the two.
    pub(crate) fn path_avoiding(
        &self,
        from: &str,
        to: &str,
        avoid: &[String],
    ) -> Option<GraphPath> {
        self.core
            .as_ref()
            .and_then(|c| c.path_avoiding(from, to, avoid))
    }

    /// The areas with their labels, largest first.
    pub(crate) fn areas(&self) -> Vec<AreaView> {
        self.core.as_ref().map(GraphCore::areas).unwrap_or_default()
    }

    /// A layout is running for a graph that is already on screen: the scene shown now is kept until it is done.
    pub(crate) fn layout_holds_scene(&self) -> bool {
        self.layout_hot && self.layout_holds_scene
    }

    /// Where each note is drawn, once a layout has run.
    pub(crate) fn positions(&self) -> &[(NoteKey, Point)] {
        &self.positions
    }

    /// Lazy explanations of computed relations, asked for by the Table and the panel.
    pub(crate) fn why(&self, id: &delu_graph::EdgeId) -> Vec<delu_graph::QuoteView> {
        self.core.as_ref().map_or_else(Vec::new, |c| c.why(id))
    }

    /// The status for the chip and the queue's strip.
    pub(crate) fn status(&self) -> GraphStatus {
        let stats = self.engine().map(GraphEngine::stats);
        let now = now_ms();
        let (spent, cap) = self.spend.as_ref().map_or((0, 0), |s| {
            let s = s.borrow();
            (s.spent(now).0, s.cap().0)
        });
        GraphStatus {
            phase: self.phase,
            notes: stats.as_ref().map_or(0, |s| s.notes),
            areas: stats.as_ref().map_or(0, |s| s.areas),
            proposed: stats.as_ref().map_or(0, |s| s.proposed),
            stale: self.stale || !self.dirty.is_empty(),
            held: self.held,
            pairs_used: self.gate.used(i64::try_from(now).unwrap_or(0)),
            pairs_cap: self.gate.cap(),
            spent_micro: spent,
            cap_micro: cap,
            layout_hot: self.layout_hot,
            error: self.error.clone(),
            checking: self.checking,
            provider: self.llm.is_some(),
            last_ms: self.last_ms,
            // Only when I ask, no edit brings a check, so none is promised.
            pending_recheck: !self.checked.has_current_version()
                && crate::settings::prefs().reader.cadence != Cadence::OnAsk,
        }
    }

    /// Test hook: put the footer in a failure and/or checking state directly.
    #[cfg(test)]
    pub(crate) fn set_footer_state_for_test(&mut self, error: bool, checking: bool) {
        self.error = error.then(|| {
            delu_reader::plain_llm_failure(
                &LlmError::InvalidResponse(String::new()),
                now_ms(),
                crate::delu_reader::env::tz_offset_ms(),
            )
        });
        self.checking = checking;
    }

    /// The panel footer's "Try again" after a failed check: clear the failure and ask again
    /// through the same gates (a hold or a cap still answers for itself).
    pub(crate) fn retry_checks(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.evaluate_checks(cx);
        cx.emit(GraphEvent::Changed);
        cx.notify();
    }
}

#[cfg(test)]
mod slice_tests {
    use super::{WEB_BUDGET, web_slice};
    use std::time::Duration;

    /// Short steps share a slice: each took a pause of its own, and a small library waited for those.
    #[gpui::test]
    fn a_slice_takes_steps_until_its_time_is_up(_: &mut gpui::TestAppContext) {
        let mut steps = 0;
        let out = web_slice(|| {
            steps += 1;
            (steps == 40).then_some("done")
        });
        assert_eq!((out, steps), (Some("done"), 40));
        steps = 0;
        let out: Option<()> = web_slice(|| {
            steps += 1;
            crate::clock::advance(Duration::from_millis(1));
            None
        });
        assert_eq!((out, steps), (None, WEB_BUDGET.as_millis()));
    }
}

#[cfg(test)]
mod sentence_tests {
    use super::sentence_around;

    #[test]
    fn the_sentence_around_a_link_is_whole() {
        let text =
            "---\ntags: []\n---\nFirst. Start with [[Shops]] today. Then more.\nAnother line.\n";
        assert_eq!(
            sentence_around(text, "[[Shops]]"),
            Some("Start with [[Shops]] today.")
        );
        assert_eq!(
            sentence_around("See [[Shops]]", "[[Shops]]"),
            Some("See [[Shops]]")
        );
        assert_eq!(sentence_around("nothing here", "[[Shops]]"), None);
    }
}
