//! The graph's state and the actions on it, with no UI and no clock: the engine, the decision log, the
//! cache and Confirm with its undo. `GraphModel` (model.rs) wraps it and decides when things run.
//!
//! The notes are the truth. This holds the engine, the vectors (for the next build and for the cache), no
//! note text, and reads text from the library only when a quote is needed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use delu_annot::Annotation;
use delu_embed::Embedder;
use delu_graph::{
    AreaView, CACHE_FORMAT, Cards, Decisions, EdgeId, EdgeType, EmbeddedNote, GraphCache,
    GraphEngine, GraphStore, Hop, Manifest, NeighbourQuery, NoteKey, Path as GraphPath, PathQuery,
    PetGraphEngine, Places, Point, RelationEvent, Seen, SimilarPassage, Status, StemResolver,
    Tension, content_hash,
};
use delu_ports::IdGen;

use super::build::{BuildSpec, Built, UpdateJob, UpdateOutcome, UpdateSpec, basis};
use super::library::{list_notes, read_note};
use super::prefs::GraphPrefs;
use super::rules::LinkRules;
use super::vault::VfsVault;
use crate::delu_reader::bridge::drive;

#[cfg(test)]
mod pairs_tests;
mod picks;
pub(crate) use picks::{PickUndo, Picked};

/// Why an action did not happen, as one line for the toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActionError(pub(crate) String);

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What is read back from disk at start.
#[derive(Default)]
pub(crate) struct Persisted {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the load test asserts decisions survive a reload"
        )
    )]
    pub(crate) decisions: delu_graph::Decisions,
    pub(crate) positions: HashMap<NoteKey, Point>,
}

/// The order connections are listed in: what the person decided and wrote first, then what Delu found.
pub(crate) const GROUP_ORDER: [EdgeType; 10] = [
    EdgeType::Supports,
    EdgeType::ExpandsOn,
    EdgeType::PullsAgainst,
    EdgeType::SameQuestion,
    EdgeType::RelatesTo,
    EdgeType::LinksTo,
    EdgeType::Embeds,
    EdgeType::Cites,
    EdgeType::SimilarTo,
    EdgeType::Tagged,
];

/// The note-to-note relations `connections` lists for the panel (a tag or a
/// citation points at no note, so those never appear here; citations are
/// counted and drawn per shared source through `shared_cites`, proposals
/// through their cards).
pub(crate) const LISTED: [EdgeType; 8] = [
    EdgeType::Supports,
    EdgeType::ExpandsOn,
    EdgeType::PullsAgainst,
    EdgeType::SameQuestion,
    EdgeType::RelatesTo,
    EdgeType::LinksTo,
    EdgeType::Embeds,
    EdgeType::SimilarTo,
];

/// One other note citing a shared source, with its Cites edge to it (the
/// panel row's pick, opened at the citation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedCiteOther {
    pub other: NoteKey,
    pub edge: delu_graph::EdgeId,
}

/// One citation source this note shares with one or more other notes: the
/// panel shows one card per source, each sharing note as its own row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedCite {
    pub source: String,
    pub others: Vec<SharedCiteOther>,
}

/// The state of one library's graph.
pub(crate) struct GraphCore {
    root: PathBuf,
    vault: VfsVault,
    cache_vault: VfsVault,
    vault_id: String,
    ids: Box<dyn IdGen>,
    engine: Option<PetGraphEngine>,
    keys: Vec<NoteKey>,
    resolver: StemResolver,
    embedded: HashMap<NoteKey, EmbeddedNote>,
    /// Idea refs of the last build, beside `embedded`, for matching ids across edits.
    idea_refs: HashMap<NoteKey, Vec<delu_graph::IdeaRef>>,
    /// Hubness `r` per idea from the last build, beside `idea_refs`.
    idea_r: HashMap<delu_graph::IdeaId, f32>,
    cache_dirty: bool,
    /// Edge changes since the areas were found (an update finds them again past a threshold).
    churn: usize,
    /// Where notes the decisions are about have moved (`.delu/graph/places.json`), read once.
    places: Option<Places>,
    /// `places.json` is behind `places`: a write failed.
    places_unsaved: bool,
    /// Decisions logged while no engine was installed (an update or a build in
    /// flight took it away): appended to the log already, applied to the next
    /// installed engine by `apply_pending`. Bounded: past the cap the oldest are
    /// dropped here (the log still holds them, so the next build refolds them).
    pending: Vec<delu_graph::RelationEvent>,
    /// The switches the installed graph is cut to.
    rules: LinkRules,
    /// The edges the last cut took out of the drawing, with the status each had.
    hidden: HashMap<EdgeId, Status>,
    /// One card per pair of the installed graph, made by the last cut.
    cards: Cards,
}

impl GraphCore {
    /// A core for the library at `root`. `cache_root` is app data (never synced); `vault_id` names this
    /// library inside it.
    pub(crate) fn new(
        root: PathBuf,
        cache_root: PathBuf,
        vault_id: &str,
        ids: Box<dyn IdGen>,
    ) -> Self {
        Self {
            vault: VfsVault::new(&root),
            cache_vault: VfsVault::new(cache_root),
            root,
            vault_id: vault_id.to_owned(),
            ids,
            engine: None,
            keys: Vec::new(),
            resolver: StemResolver::new(std::iter::empty()),
            embedded: HashMap::new(),
            idea_refs: HashMap::new(),
            idea_r: HashMap::new(),
            cache_dirty: false,
            churn: 0,
            places: None,
            places_unsaved: false,
            pending: Vec::new(),
            rules: LinkRules::default(),
            hidden: HashMap::new(),
            cards: Cards::default(),
        }
    }

    /// The switches links exist under.
    pub(crate) fn rules(&self) -> &LinkRules {
        &self.rules
    }

    /// Takes new switches, and says whether they differ. What they no longer allow leaves the
    /// installed graph at once; what they allow again comes with the next build.
    pub(crate) fn set_rules(&mut self, rules: LinkRules) -> bool {
        if self.rules == rules {
            return false;
        }
        self.rules = rules;
        self.cut();
        true
    }

    /// The one place that decides which links exist: run after anything that puts edges into
    /// the installed graph (a build, an update, a decision or a reply).
    fn cut(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        // What the last cut changed comes back first, so each cut judges the graph as it
        // is, not as it was last drawn.
        let back: Vec<(EdgeId, Status)> = engine
            .data()
            .edges()
            .iter()
            .filter(|e| matches!(e.status, Status::Stale | Status::Live))
            .filter_map(|e| Some((e.id.clone(), *self.hidden.get(&e.id)?)))
            .collect();
        engine.set_statuses(&back);
        let data = engine.data();
        let gone: HashSet<EdgeId> = data
            .edges()
            .iter()
            .filter(|e| self.rules.hides(data, e))
            .map(|e| e.id.clone())
            .collect();
        // Live hits and pair passages are asked of the index, not of the edges.
        let index_goes = !self.rules.topic() && engine.similarity().is_some();
        engine.retain_edges(|e| !gone.contains(&e.id));
        if index_goes {
            engine.drop_similarity();
        }
        // One card per pair, from each edge's own status: every list, line and count reads
        // this table until the graph changes again.
        let data = engine.data();
        self.cards = Cards::new(
            data,
            engine.decisions(),
            self.rules.left_out(),
            Seen {
                finds: self.rules.finds(),
                saved_finds: self.rules.similar(),
            },
        );
        // Two notes have one line (§3): the other finds and marks stay in the log and in
        // the data, only out of the drawing.
        let hide: HashSet<EdgeId> = delu_graph::hidden_edges(data, &self.cards)
            .into_iter()
            .collect();
        // What Delu found counts at once (§5.1): an unanswered find from an earlier
        // build's log is drawn like any other.
        let changed: Vec<(EdgeId, Status, Status)> = data
            .edges()
            .iter()
            .filter_map(|e| {
                let to = if hide.contains(&e.id) {
                    Status::Stale
                } else if e.status == Status::Proposed {
                    Status::Live
                } else {
                    return None;
                };
                Some((e.id.clone(), e.status, to))
            })
            .collect();
        self.hidden = changed.iter().map(|c| (c.0.clone(), c.1)).collect();
        let drawn: Vec<(EdgeId, Status)> = changed.into_iter().map(|c| (c.0, c.2)).collect();
        engine.set_statuses(&drawn);
    }

    /// Where notes have moved, read from the library on first use.
    fn places(&mut self) -> Places {
        if self.places.is_none() {
            let p = drive(self.store().places())
                .and_then(Result::ok)
                .unwrap_or_default();
            self.places = Some(p);
        }
        self.places.clone().unwrap_or_default()
    }

    /// The one writer of `places.json`: the record of where notes are changes here and is
    /// filed as it changes, so quitting loses no move. A write that fails is logged, and
    /// the next build tries it again.
    fn keep_places(&mut self, places: Places) {
        if self.places.as_ref() != Some(&places) {
            // An empty record that nothing was read into is no reason to make the file.
            self.places_unsaved |= self.places.is_some() || places != Places::default();
            self.places = Some(places);
        }
        let Some(places) = self.places.as_ref().filter(|_| self.places_unsaved) else {
            return;
        };
        match drive(self.store().save_places(places)) {
            Some(Ok(())) => self.places_unsaved = false,
            Some(Err(e)) => log::warn!("graph: where notes moved to is not saved: {e}"),
            None => {}
        }
    }

    /// The decision log, folded, with the notes that moved named where they are now.
    fn followed_decisions(&mut self) -> Decisions {
        let places = self.places();
        drive(self.store().decisions())
            .and_then(Result::ok)
            .unwrap_or_default()
            .follow(&places)
    }

    /// Previous-build idea refs, seeded and carried over a rename (review M1): in-memory
    /// refs are re-keyed through `Places` to the note's path now, and on a fresh core
    /// (empty map, e.g. after a restart) refs named by log events seed the map, so an id
    /// kept by anchor before the restart is still found after it. Ids themselves do not
    /// change: matching pairs by text hash, so a renamed note's ideas keep their ids.
    fn seed_idea_refs(&mut self, decisions: &Decisions) {
        let places = self.places();
        if !places.is_empty() && !self.idea_refs.is_empty() {
            let taken = std::mem::take(&mut self.idea_refs);
            for (key, mut refs) in taken {
                let new_key =
                    NoteKey::new(places.resolve(key.as_str())).unwrap_or_else(|_| key.clone());
                if new_key != key {
                    for r in &mut refs {
                        if r.note == key {
                            r.note = new_key.clone();
                        }
                    }
                }
                self.idea_refs.entry(new_key).or_default().extend(refs);
            }
        }
        if self.idea_refs.is_empty() {
            let mut latest: std::collections::BTreeMap<
                (NoteKey, delu_graph::IdeaId),
                delu_graph::IdeaRef,
            > = std::collections::BTreeMap::new();
            for e in decisions.events() {
                for r in [e.a_idea(), e.b_idea()].into_iter().flatten() {
                    latest.insert((r.note.clone(), r.id.clone()), r.clone());
                }
            }
            for ((note, _), r) in latest {
                self.idea_refs.entry(note).or_default().push(r);
            }
        }
    }
    /// The library folder.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// True once a build has been installed.
    pub(crate) fn ready(&self) -> bool {
        self.engine.is_some()
    }

    /// The engine, for the UI and the reader's tools. Everything asks the graph through this trait.
    pub(crate) fn engine(&self) -> Option<&dyn GraphEngine> {
        self.engine.as_ref().map(|e| e as &dyn GraphEngine)
    }

    pub(crate) fn petgraph(&self) -> Option<&PetGraphEngine> {
        self.engine.as_ref()
    }

    fn cache(&self) -> GraphCache<'_, VfsVault> {
        GraphCache::new(&self.cache_vault, &self.vault_id)
    }

    fn store(&self) -> GraphStore<'_, VfsVault> {
        GraphStore::new(&self.vault)
    }

    /// Whether earlier comparison results are on disk: the decision log
    /// (`.delu/graph/relations.jsonl`) exists and is non-empty. `None`
    /// when it cannot be read, so the caller holds rather than guesses
    /// (review H2: the traces that separate a chosen off from the
    /// automatic `false` old builds wrote).
    pub(crate) fn relations_traces(&self) -> Option<bool> {
        let p = delu_ports::VaultPath::new(delu_graph::RELATIONS_PATH).ok()?;
        match drive(delu_ports::Vault::read(&self.vault, &p)) {
            Some(Ok(bytes)) => Some(!bytes.is_empty()),
            Some(Err(delu_ports::PortError::NotFound(_))) => Some(false),
            _ => None,
        }
    }

    // ---- persistence

    /// Reads the decision log and the saved layout. A missing or damaged file is just empty.
    pub(crate) fn load(&self) -> Persisted {
        let decisions = drive(self.store().decisions())
            .and_then(Result::ok)
            .unwrap_or_default();
        let positions = drive(self.cache().read_layout())
            .and_then(Result::ok)
            .unwrap_or_default();
        Persisted {
            decisions,
            positions,
        }
    }

    /// The vectors the cache holds for `embed_id`, if the cache was made with it.
    fn cached_vectors(&self, embed_id: &str) -> HashMap<NoteKey, EmbeddedNote> {
        let Some(Some(m)) = drive(self.cache().manifest()).and_then(Result::ok) else {
            return HashMap::new();
        };
        if m.model != embed_id || m.format != CACHE_FORMAT {
            return HashMap::new();
        }
        drive(self.cache().read_vectors(&m))
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    /// Writes the vectors to the cache when a build changed them. Cheap when nothing is due.
    pub(crate) fn flush_cache(&mut self, embed_id: &str) {
        if !self.cache_dirty {
            return;
        }
        let dim = self
            .embedded
            .values()
            .find_map(|e| (!e.vector.is_empty()).then_some(e.vector.len()));
        if let Some(dim) = dim {
            let m = Manifest {
                format: CACHE_FORMAT,
                model: embed_id.to_owned(),
                dim: u32::try_from(dim).unwrap_or(0),
            };
            let notes: Vec<EmbeddedNote> = self
                .keys
                .iter()
                .filter_map(|k| self.embedded.get(k).cloned())
                .collect();
            if drive(self.cache().write_vectors(&m, &notes)).is_some_and(|r| r.is_ok()) {
                self.cache_dirty = false;
            }
        } else {
            self.cache_dirty = false;
        }
    }

    /// A small state file in this library's cache folder (the relation-check results, the usage ledger).
    pub(crate) fn read_state(&self, name: &str) -> String {
        let Ok(p) = delu_ports::VaultPath::new(format!("graph/{}/{name}", self.vault_id)) else {
            return String::new();
        };
        drive(delu_ports::Vault::read(&self.cache_vault, &p))
            .and_then(Result::ok)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    }

    /// Writes a small state file; a failure is not worth more than the next try.
    pub(crate) fn write_state(&self, name: &str, text: &str) {
        if let Ok(p) = delu_ports::VaultPath::new(format!("graph/{}/{name}", self.vault_id)) {
            let _ = drive(delu_ports::Vault::write(
                &self.cache_vault,
                &p,
                text.as_bytes(),
            ));
        }
    }

    /// The id the cache is kept under.
    pub(crate) fn vault_id(&self) -> &str {
        &self.vault_id
    }

    /// Saves where the notes were laid out.
    pub(crate) fn save_layout(&self, positions: &[(NoteKey, Point)]) {
        let _ = drive(self.cache().write_layout(positions));
    }

    /// "Rebuild the graph": deletes the cache. The decisions in `.delu/graph/relations.jsonl` stay.
    pub(crate) fn clear_cache(&mut self) {
        let _ = drive(self.cache().clear());
        self.embedded.clear();
        self.cache_dirty = false;
    }

    // ---- building

    /// What a build reads now. Takes the vectors to reuse (from memory, else the cache).
    pub(crate) fn spec(
        &mut self,
        prefs: &GraphPrefs,
        embedder: Option<(Arc<dyn Embedder>, &str)>,
        annotations: (Vec<Annotation>, HashMap<String, NoteKey>),
        now: i64,
    ) -> BuildSpec {
        if self.embedded.is_empty()
            && let Some((_, id)) = &embedder
        {
            self.embedded = self.cached_vectors(id);
        }
        let decisions = self.followed_decisions();
        self.seed_idea_refs(&decisions);
        let places = self.places();
        BuildSpec {
            root: self.root.clone(),
            paths: list_notes(&self.root),
            cfg: prefs.build_config(),
            similar: prefs.similar && self.rules.topic(),
            same_question: prefs.same_question && self.rules.question(),
            embedder: embedder.map(|(e, _)| e),
            decisions,
            places,
            annotations: annotations.0,
            annotation_keys: annotations.1,
            previous: std::mem::take(&mut self.embedded),
            previous_ideas: std::mem::take(&mut self.idea_refs),
            previous_idea_r: std::mem::take(&mut self.idea_r),
            now,
        }
    }

    /// Takes a finished build in.
    pub(crate) fn install(&mut self, built: Built) {
        self.resolver = StemResolver::following(built.keys.iter(), &built.places);
        self.keys = built.keys;
        self.embedded = built
            .embedded
            .into_iter()
            .map(|e| (e.key.clone(), e))
            .collect();
        self.idea_refs = built.idea_refs;
        self.idea_r = built.idea_r;
        self.cache_dirty |= built.vectors_changed;
        self.engine = Some(built.engine);
        self.churn = 0;
        self.apply_pending();
        self.cut();
        // Notes that moved are remembered, so the next load of the log follows them.
        // A move told while this build ran is newer than what the build read: it stays,
        // and the build the move asked for starts from it.
        let told_since = self
            .places
            .as_ref()
            .filter(|now| **now != built.places_from);
        let places = told_since.cloned().unwrap_or(built.places);
        self.keep_places(places);
    }

    /// Notes the person renamed or moved (old path, new path, relative to the library), told at once: the installed
    /// graph carries the new paths from now on (what it shows is the same graph, not a half-built one), and the
    /// places remember the old names, so a link that still uses one finds its note when the graph is built again.
    /// Returns the moves the graph knew a note for.
    pub(crate) fn moved(&mut self, moves: &[(String, String)]) -> Vec<(NoteKey, NoteKey)> {
        let pairs: Vec<(NoteKey, NoteKey)> = moves
            .iter()
            .filter_map(|(a, b)| Some((NoteKey::new(a).ok()?, NoteKey::new(b).ok()?)))
            .collect();
        let places = self
            .places()
            .moved(moves.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        self.keep_places(places);
        let Some(engine) = self.engine.as_mut() else {
            return Vec::new();
        };
        let known = engine.rename_notes(&pairs);
        // The card table names notes by path.
        self.cut();
        let to: HashMap<&NoteKey, &NoteKey> = known.iter().map(|(a, b)| (a, b)).collect();
        for k in &mut self.keys {
            if let Some(n) = to.get(k) {
                *k = (*n).clone();
            }
        }
        let embedded = std::mem::take(&mut self.embedded);
        self.embedded = embedded
            .into_iter()
            .map(|(k, mut e)| {
                if let Some(n) = to.get(&k) {
                    e.key = (*n).clone();
                    ((*n).clone(), e)
                } else {
                    (k, e)
                }
            })
            .collect();
        self.resolver = StemResolver::following(
            self.keys.iter(),
            self.places.as_ref().unwrap_or(&Places::default()),
        );
        known
    }

    /// Notes in the installed graph.
    pub(crate) fn note_count(&self) -> usize {
        self.keys.len()
    }

    /// Starts an update of the installed graph for `paths` (what changed, and what a decision
    /// touched; none is fine: the decisions are applied again). Moves the engine and the vectors into
    /// the job; give them back with [`finish_update`](Self::finish_update). `None` if there is no
    /// graph to update.
    pub(crate) fn begin_update(
        &mut self,
        paths: Vec<String>,
        prefs: &GraphPrefs,
        embedder: Option<Arc<dyn Embedder>>,
        annotations: &(Vec<Annotation>, HashMap<String, NoteKey>),
        now: i64,
    ) -> Option<UpdateJob> {
        self.engine.as_ref()?;
        let decisions = self.followed_decisions();
        self.seed_idea_refs(&decisions);
        let spec = UpdateSpec {
            places: self.places(),
            root: self.root.clone(),
            paths,
            cfg: prefs.build_config(),
            similar: prefs.similar && self.rules.topic(),
            same_question: prefs.same_question && self.rules.question(),
            embedder,
            decisions,
            annotation_notes: annotations.1.values().cloned().collect(),
            previous_ideas: std::mem::take(&mut self.idea_refs),
            previous_idea_r: std::mem::take(&mut self.idea_r),
            churn: self.churn,
            now,
        };
        let engine = self.engine.take()?;
        Some(UpdateJob::new(
            spec,
            engine,
            std::mem::take(&mut self.embedded),
        ))
    }

    /// Takes an update in. False if it needs a full build instead (the graph is back as it was).
    pub(crate) fn finish_update(&mut self, outcome: UpdateOutcome) -> bool {
        match outcome {
            UpdateOutcome::Done(u) => {
                let u = *u;
                self.engine = Some(u.engine);
                self.embedded = u.embedded;
                self.idea_refs = u.idea_refs;
                self.idea_r = u.idea_r;
                self.cache_dirty |= u.vectors_changed;
                self.churn = u.churn;
                self.apply_pending();
                self.cut();
                true
            }
            UpdateOutcome::Full {
                engine,
                embedded,
                idea_refs,
                idea_r,
                ..
            } => {
                self.engine = Some(*engine);
                self.embedded = embedded;
                self.idea_refs = idea_refs;
                self.idea_r = idea_r;
                self.apply_pending();
                self.cut();
                false
            }
        }
    }

    /// True if any of these files is new, gone or different from what the graph was built from.
    /// A save that changed nothing costs a hash and no build ("only files whose hash changed").
    pub(crate) fn needs_update(&self, changed: &[String], removed: &[String]) -> bool {
        let Some(engine) = &self.engine else {
            return true;
        };
        let known: HashSet<&NoteKey> = self.keys.iter().collect();
        let md = |p: &str| p.to_lowercase().ends_with(".md");
        for p in removed.iter().filter(|p| md(p)) {
            if NoteKey::new(p).ok().is_some_and(|k| known.contains(&k)) {
                return true;
            }
        }
        for p in changed.iter().filter(|p| md(p)) {
            let Ok(key) = NoteKey::new(p) else { continue };
            let Some(node) = engine
                .data()
                .note_id(&key)
                .and_then(|n| engine.data().note(n))
            else {
                return true;
            };
            let hash = read_note(&self.root, p).map(|t| content_hash(&t));
            if hash != Some(node.content_hash) {
                return true;
            }
        }
        false
    }

    /// True if the notes in the library are not the notes the graph was built from: a note renamed, moved,
    /// added or removed where nothing told the graph (a sidebar rename or move, a title edit's rename).
    pub(crate) fn paths_differ(&self) -> bool {
        let now = list_notes(&self.root);
        let mut had: Vec<&str> = self.keys.iter().map(NoteKey::as_str).collect();
        had.sort_unstable();
        now.len() != had.len() || now.iter().zip(&had).any(|(a, b)| a != b)
    }

    // ---- questions the UI asks

    /// The key of a note path, if the graph knows it.
    pub(crate) fn key(&self, path: &str) -> Option<NoteKey> {
        let k = NoteKey::new(path).ok()?;
        self.engine.as_ref()?.data().note_id(&k).map(|_| k)
    }

    /// Connections of a note, grouped by relation in display order: the ones the panel lists, which are
    /// also the ones the top bar's chip counts (no tags or citations, no proposals).
    pub(crate) fn connections(&self, path: &str) -> Vec<(EdgeType, Vec<Hop>)> {
        let (Some(key), Some(engine)) = (self.key(path), self.engine()) else {
            return Vec::new();
        };
        let mut q = NeighbourQuery::new(key);
        q.limit = 500;
        let hops = engine.neighbours(&q).unwrap_or_default();
        GROUP_ORDER
            .iter()
            .filter(|ty| LISTED.contains(ty))
            .filter_map(|ty| {
                let group: Vec<Hop> = hops
                    .iter()
                    .filter(|h| {
                        h.edge.ty == *ty
                            && h.edge.status != delu_graph::Status::Proposed
                            && h.other.note().is_some()
                    })
                    .cloned()
                    .collect();
                (!group.is_empty()).then_some((*ty, group))
            })
            .collect()
    }

    /// Sources both this note and other notes cite, one card per source with
    /// every sharing note on it. Cites point at no
    /// note, so `connections` never lists them; the panel's Related group
    /// shows them through here (review High, 15 Dec 2026).
    pub(crate) fn shared_cites(&self, path: &str) -> Vec<SharedCite> {
        let (Some(key), Some(engine)) = (self.key(path), self.engine()) else {
            return Vec::new();
        };
        let Ok(shared) = engine.shared(&key, EdgeType::Cites) else {
            return Vec::new();
        };
        let mut out: Vec<SharedCite> = Vec::new();
        for (other, hubs) in shared {
            let mut q = NeighbourQuery::new(other.clone());
            q.limit = 500;
            let hops = engine.neighbours(&q).unwrap_or_default();
            for hub in hubs {
                let delu_graph::Endpoint::Source { key: source, .. } = hub else {
                    continue;
                };
                // Prefer the evidenced (idea-level) cites edge: it carries the
                // citation's anchor, so Open lands on the citation itself.
                let hop = hops
                    .iter()
                    .filter(|h| {
                        h.edge.ty == EdgeType::Cites
                            && matches!(&h.other, delu_graph::Endpoint::Source { key: k, .. } if *k == source)
                    })
                    .max_by_key(|h| !h.edge.quotes.is_empty());
                let Some(hop) = hop else {
                    continue;
                };
                let entry = SharedCiteOther {
                    other: other.clone(),
                    edge: hop.edge.id.clone(),
                };
                match out.iter_mut().find(|c| c.source == source) {
                    Some(c) => {
                        if !c.others.iter().any(|o| o.other == other) {
                            c.others.push(entry);
                        }
                    }
                    None => out.push(SharedCite {
                        source,
                        others: vec![entry],
                    }),
                }
            }
        }
        out
    }

    /// One card per pair of notes, as the last change of the graph left them.
    pub(crate) fn card_table(&self) -> &Cards {
        &self.cards
    }

    /// Tensions of a note, or of the library: the pairs whose card says Disagrees, so the
    /// Graph counts what the list counts. Walks the library: asked once per model change.
    pub(crate) fn tensions(&self, path: Option<&str>) -> Vec<Tension> {
        let Some(engine) = &self.engine else {
            return Vec::new();
        };
        let note = path.and_then(|p| self.key(p));
        if path.is_some() && note.is_none() {
            return Vec::new();
        }
        let cards: Vec<_> = self
            .cards
            .tensions()
            .filter(|c| {
                note.as_ref()
                    .is_none_or(|n| c.open() == n || c.other() == n)
            })
            .cloned()
            .collect();
        engine.tensions_of_cards(&cards)
    }

    /// The cheapest chain of connections between two notes.
    pub(crate) fn path(&self, from: &str, to: &str) -> Option<GraphPath> {
        let (a, b, engine) = (self.key(from)?, self.key(to)?, self.engine()?);
        engine.path(&PathQuery::new(a, b)).ok().flatten()
    }

    /// A path that avoids some notes and leaves out the direct line between the two (spec 6.11).
    pub(crate) fn path_avoiding(
        &self,
        from: &str,
        to: &str,
        avoid: &[String],
    ) -> Option<GraphPath> {
        let (a, b, engine) = (self.key(from)?, self.key(to)?, self.engine()?);
        let mut q = PathQuery::new(a, b);
        q.skip_direct = true;
        q.avoid = avoid.iter().filter_map(|p| self.key(p)).collect();
        engine.path(&q).ok().flatten()
    }

    /// The area a note is in.
    pub(crate) fn area_of(&self, key: &NoteKey) -> Option<u32> {
        self.engine().and_then(|e| e.area_of(key)).map(|a| a.0)
    }

    /// The areas, largest first, with their labels.
    pub(crate) fn areas(&self) -> Vec<AreaView> {
        self.engine().map(GraphEngine::areas).unwrap_or_default()
    }

    /// The text of a few notes, read now. The graph keeps none.
    /// What Delu's pair checks found and no one has answered, about the note at `path` or
    /// anywhere.
    #[cfg(test)]
    pub(crate) fn found_edges(&self, path: Option<&str>) -> Vec<delu_graph::EdgeView> {
        let Some(engine) = &self.engine else {
            return Vec::new();
        };
        engine
            .data()
            .edges()
            .iter()
            .filter(|e| e.status == Status::Live)
            .filter(|e| {
                engine
                    .decisions()
                    .get(&e.id)
                    .is_some_and(|d| d.status == Status::Proposed)
            })
            .filter_map(|e| engine.edge(&e.id))
            .filter(|v| {
                path.is_none_or(|p| {
                    v.from.note().is_some_and(|k| k.as_str() == p)
                        || v.to.note().is_some_and(|k| k.as_str() == p)
                })
            })
            .collect()
    }

    pub(crate) fn texts(&self, keys: &[&NoteKey]) -> HashMap<NoteKey, String> {
        keys.iter()
            .filter_map(|k| read_note(&self.root, k.as_str()).map(|t| ((*k).clone(), t)))
            .collect()
    }

    /// The passages that explain an edge, without keeping them at rest. Similar edges compute
    /// their best pair from the two note texts; every other edge returns its stored quotes.
    pub(crate) fn why(&self, id: &delu_graph::EdgeId) -> Vec<delu_graph::QuoteView> {
        let Some(engine) = &self.engine else {
            return Vec::new();
        };
        let Some(v) = engine.edge(id) else {
            return Vec::new();
        };
        if !v.quotes.is_empty() || v.ty != delu_graph::EdgeType::SimilarTo {
            return v.quotes;
        }
        let keys: Vec<_> = [v.from.note(), v.to.note()]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        if keys.len() != 2 {
            return Vec::new();
        }
        let refs: Vec<_> = keys.iter().collect();
        let texts = self.texts(&refs);
        engine.evidence(id, &texts)
    }

    // ---- actions: the person's, and the reader's proposals

    /// One note's content hash: from the installed engine when there is one, else
    /// from the note's current text (a decision made while an update has the
    /// engine away still logs the basis of the text it saw).
    pub(crate) fn hash(&self, k: &NoteKey) -> Option<u64> {
        self.engine
            .as_ref()
            .and_then(|e| {
                e.data()
                    .note_id(k)
                    .and_then(|n| e.data().note(n))
                    .map(|n| n.content_hash)
            })
            .or_else(|| self.texts(&[k]).get(k).map(|t| delu_graph::content_hash(t)))
    }

    fn hashes_of(&self, a: &NoteKey, b: &NoteKey) -> (u64, u64) {
        (self.hash(a).unwrap_or(0), self.hash(b).unwrap_or(0))
    }

    /// Queues a logged decision for the next installed engine (see `pending`).
    fn queue_pending(&mut self, ev: delu_graph::RelationEvent) {
        if self.pending.len() >= 1024 {
            self.pending.remove(0);
        }
        self.pending.push(ev);
    }

    /// Applies queued decisions to the just-installed engine. Duplicates (an event
    /// the build's own fold already included) are ignored by eid.
    fn apply_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let queued = std::mem::take(&mut self.pending);
        if let Some(e) = self.engine.as_mut() {
            for ev in queued {
                e.apply_event(ev);
            }
        }
    }

    /// The idea refs of the latest scoped event for an edge, when a proposal named
    /// ideas: confirm and dismiss carry them through so the decision stays scoped
    /// to the pair it was about (review M2). Note-level events have none.
    fn proposal_refs(
        &mut self,
        edge: &EdgeId,
    ) -> (Option<delu_graph::IdeaRef>, Option<delu_graph::IdeaRef>) {
        let decisions = self.followed_decisions();
        decisions
            .events()
            .iter()
            .rev()
            .find_map(|e| {
                (e.edge() == edge && (e.a_idea().is_some() || e.b_idea().is_some()))
                    .then(|| (e.a_idea().cloned(), e.b_idea().cloned()))
            })
            .unwrap_or((None, None))
    }

    /// "Not related": writes nothing to any note. The pair is not proposed again unless a passage changes.
    pub(crate) fn dismiss(&mut self, edge: &EdgeId, now: i64) -> Result<(), ActionError> {
        let (ty, a, b) = match self.engine.as_ref() {
            Some(engine) => {
                let v = engine
                    .edge(edge)
                    .ok_or_else(|| ActionError("That relation is gone.".into()))?;
                let (Some(a), Some(b)) = (v.from.note().cloned(), v.to.note().cloned()) else {
                    return Err(ActionError(
                        "That relation is not between two notes.".into(),
                    ));
                };
                (v.ty, a, b)
            }
            None => self
                .followed_decisions()
                .get(edge)
                .map(|d| (d.ty, d.a.clone(), d.b.clone()))
                .ok_or_else(|| ActionError("The graph is not ready yet.".into()))?,
        };
        let (ha, hb) = self.hashes_of(&a, &b);
        let (a_idea, b_idea) = self.proposal_refs(edge);
        // The dismissal basis stays note-level (as before idea scoping): a dismissal
        // lapses when either note's text changes, even if the quoted idea itself is
        // untouched (review B3 — the pre-slice-5 tests pin this). Scoped proposals
        // carry the p: idea-hash basis instead; both formats lapse side by side.
        let basis = basis(ha, hb);
        let ev = RelationEvent::Dismissed {
            eid: self.ids.new_id(),
            edge: edge.clone(),
            ty,
            a,
            b,
            a_idea,
            b_idea,
            basis,
            by: delu_graph::Actor::User,
            at: now,
        };
        self.record(ev)
    }

    /// "Not related" for a live passage hit: writes nothing to any note. Records a
    /// passage-basis dismissal on the derived SimilarTo edge id (the id `add_edges`
    /// mints for the pair). It hides that passage and answers nothing about the two
    /// notes: the fold leaves it out, and the live-layer filter reads it from the raw
    /// log. `basis` is the caller's passage basis (hashes of the query text and the
    /// hit block); the dismissal lapses only when a passage changes. The pair need
    /// not be an edge yet.
    pub(crate) fn dismiss_passage(
        &mut self,
        a: &NoteKey,
        b: &NoteKey,
        basis: String,
        now: i64,
    ) -> Result<(), ActionError> {
        // Passage bases are prefixed so builds never lapse them by whole-note
        // hash (see `passage_basis`); a raw caller basis is prefixed here.
        let basis = if super::build::is_passage_basis(&basis) {
            basis
        } else {
            format!("p:{basis}")
        };
        let ev = RelationEvent::Dismissed {
            eid: self.ids.new_id(),
            edge: EdgeId::derive(EdgeType::SimilarTo, a.as_str(), b.as_str(), ""),
            ty: EdgeType::SimilarTo,
            a: a.clone(),
            b: b.clone(),
            a_idea: None,
            b_idea: None,
            basis,
            by: delu_graph::Actor::User,
            at: now,
        };
        self.record(ev)
    }

    /// The raw passage dismissals in the decision log, oldest first: (derived edge,
    /// basis). Read from the log itself, not the engine's folded decisions, because
    /// `live_decisions` lapses a dismissal by whole-note hash while the live filter
    /// lapses by passage basis — an unrelated edit must not resurrect a hit. One read
    /// per debounced query, never on the typing path.
    pub(crate) fn passage_dismissals(&mut self) -> Vec<(EdgeId, String)> {
        self.followed_decisions()
            .events()
            .iter()
            .filter_map(|e| match e {
                RelationEvent::Dismissed { edge, basis, .. } => Some((edge.clone(), basis.clone())),
                _ => None,
            })
            .collect()
    }

    /// Passages similar to `text`, best first, at most `k`, over the retained block
    /// table (pointers only; no text crosses this API). Empty until a build has
    /// installed a similarity index. The caller filters hits dismissed by passage
    /// basis (raw decision events) and grounds the quotes.
    pub(crate) fn live_query(
        &self,
        embedder: &dyn Embedder,
        exclude: &NoteKey,
        text: &str,
        k: usize,
    ) -> Vec<SimilarPassage> {
        if self.rules.leaves_out(exclude.as_str()) {
            return Vec::new();
        }
        let mut hits = self.engine.as_ref().map_or_else(Vec::new, |e| {
            e.query_similar_passages(embedder, exclude, text, k)
        });
        hits.retain(|h| !self.rules.leaves_out(h.key.as_str()));
        hits
    }

    /// True once a build has installed a similarity index (the block table the live
    /// query reads); the live group shows its indexing state until then.
    pub(crate) fn similar_ready(&self) -> bool {
        self.engine
            .as_ref()
            .is_some_and(|e| e.similarity().is_some())
    }

    /// way `check_relation` makes them from a reply, so the Graph has Proposed rows to show. Returns how many.
    #[cfg(feature = "dev-seed")]
    pub(crate) fn dev_seed(&mut self, now: i64) -> usize {
        // (relation, from, a, b, quote a, quote b, reason)
        const ESSAY: &str = "Essays/Stop making cities build parking.md";
        let seeds: [(&str, &str, &str, &str, &str, &str, &str); 3] = [
            (
                "supports",
                "a",
                ESSAY,
                "Life admin/Minimum lot sizes are the same trick.md",
                "A parking mandate is a tax nobody voted for, paid mostly by people who never use what it buys.",
                "Minimum lot sizes are the same trick, a rule that makes housing cost more.",
                "Both call a rule a hidden tax. Is this essay the evidence that note leans on?",
            ),
            (
                "pulls_against",
                "a",
                "Essays/Kerb pricing, a sketch.md",
                "Life admin/Permit lottery, how it works.md",
                "Price the kerb properly and the permit schemes can go.",
                "The permit is the only thing keeping our street usable for residents.",
                "One note scraps permits, the other defends them. Which do you mean?",
            ),
            (
                "same_question",
                "a",
                ESSAY,
                "Life admin/Newsletter ideas, winter.md",
                "Who pays for the kerb?",
                "Who actually pays for street parking?",
                "Both ask who bears the cost of the kerb. Is it one question?",
            ),
        ];
        let mut made = 0;
        for (rel, from, a, b, qa, qb, reason) in seeds {
            let (Ok(ka), Ok(kb)) = (NoteKey::new(a), NoteKey::new(b)) else {
                continue;
            };
            let texts = self.texts(&[&ka, &kb]);
            let raw = delu_graph::RawRelation {
                relation: rel.into(),
                from: Some(from.into()),
                quote_a: qa.into(),
                quote_b: qb.into(),
                reason: reason.into(),
                confidence: "high".into(),
            };
            let id = self.new_id();
            let Some(engine) = self.engine() else {
                return made;
            };
            if let delu_graph::CheckOutcome::Proposed(ev) =
                delu_graph::check_relation(engine, &texts, &ka, &kb, &raw, "mock", &id, now)
                && self.record(*ev).is_ok()
            {
                made += 1;
            }
        }
        made
    }

    /// Appends a proposal the reader made (already checked on the device) and shows it.
    pub(crate) fn record(&mut self, ev: RelationEvent) -> Result<(), ActionError> {
        drive(self.store().append(&ev))
            .ok_or_else(|| ActionError("Couldn't save the decision.".into()))?
            .map_err(|e| ActionError(format!("Couldn't save the decision: {e}")))?;
        if let Some(e) = self.engine.as_mut() {
            e.apply_event(ev);
            self.cut();
        } else {
            self.queue_pending(ev);
        }
        Ok(())
    }

    /// A fresh id for an event.
    pub(crate) fn new_id(&self) -> String {
        self.ids.new_id()
    }

    #[cfg(test)]
    pub(crate) fn vector_bytes(&self) -> usize {
        self.embedded
            .values()
            .map(|e| e.vector.len() * 4 + e.blocks.iter().map(|b| b.row.len() + 24).sum::<usize>())
            .sum()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::delu_graph::build::{BuildJob, tests::temp};
    use delu_graph::{Card, CardWord, Pick};

    pub(crate) struct Seq(Cell<u32>);

    impl Seq {
        pub(crate) fn boxed() -> Box<dyn IdGen> {
            Box::new(Seq(Cell::new(0)))
        }
    }

    impl IdGen for Seq {
        fn new_id(&self) -> String {
            self.0.set(self.0.get() + 1);
            format!("e{:04}", self.0.get())
        }
    }

    pub(crate) const ESSAY: &str = "---\nstatus: draft\n---\n# Essay\n\nParking mandates are a hidden tax on every renter in the city.\n";
    pub(crate) const LOTS: &str =
        "# Lots\n\nMinimum lot sizes are the same trick, a rule that makes housing cost more.\n";

    /// A library of two notes and a core built over it.
    pub(crate) fn library() -> (PathBuf, GraphCore) {
        let dir = temp("core");
        std::fs::write(dir.join("Essay.md"), ESSAY).unwrap();
        std::fs::write(dir.join("Lots.md"), LOTS).unwrap();
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        build(&mut core, None);
        (dir, core)
    }

    pub(crate) fn build(core: &mut GraphCore, embedder: Option<Arc<dyn Embedder>>) {
        let spec = core.spec(
            &GraphPrefs::default(),
            embedder.map(|e| (e, "test")),
            (Vec::new(), HashMap::new()),
            10,
        );
        core.install(BuildJob::new(spec).run());
    }

    /// A proposal the way `check_relation` makes it.
    pub(crate) fn propose(core: &mut GraphCore, ty: EdgeType) -> EdgeId {
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let texts = core.texts(&[&a, &b]);
        let raw = delu_graph::RawRelation {
            relation: ty.as_str().into(),
            from: Some("a".into()),
            quote_a: "Parking mandates are a hidden tax".into(),
            quote_b: "Minimum lot sizes are the same trick".into(),
            reason: "Both call a rule a hidden tax. Is this essay the evidence that note leans on?"
                .into(),
            confidence: "high".into(),
        };
        let id = core.new_id();
        match delu_graph::check_relation(
            core.engine().unwrap(),
            &texts,
            &a,
            &b,
            &raw,
            "mock",
            &id,
            20,
        ) {
            delu_graph::CheckOutcome::Proposed(ev) => {
                let edge = ev.edge().clone();
                core.record(*ev).unwrap();
                edge
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn delu_a_hidden_find_stays_hidden_through_a_decision_on_another() {
        let (dir, mut core) = library();
        std::fs::create_dir_all(dir.join("Journal")).unwrap();
        std::fs::write(dir.join("Journal/Lots.md"), LOTS).unwrap();
        build(&mut core, None);
        let kept = propose(&mut core, EdgeType::Supports);
        // A second find, about the note in the folder about to be left out.
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Journal/Lots.md").unwrap(),
        );
        let texts = core.texts(&[&a, &b]);
        let raw = delu_graph::RawRelation {
            relation: "expands_on".into(),
            from: Some("a".into()),
            quote_a: "Parking mandates are a hidden tax".into(),
            quote_b: "Minimum lot sizes are the same trick".into(),
            reason: "Does this one develop that one?".into(),
            confidence: "high".into(),
        };
        let id = core.new_id();
        let engine = core.engine().unwrap();
        match delu_graph::check_relation(engine, &texts, &a, &b, &raw, "mock", &id, 21) {
            delu_graph::CheckOutcome::Proposed(ev) => core.record(*ev).unwrap(),
            other => panic!("{other:?}"),
        }
        assert_eq!(found(&core), 2);
        let prefs = GraphPrefs {
            ignore_folders: vec!["Journal".to_owned()],
            ..GraphPrefs::default()
        };
        assert!(core.set_rules(LinkRules::of(&prefs)));
        assert_eq!(found(&core), 1, "gone at once");
        core.dismiss(&kept, 30).unwrap();
        assert_eq!(found(&core), 0, "the log applied again");
        assert!(core.set_rules(LinkRules::default()));
        build(&mut core, None);
        assert_eq!(found(&core), 1, "and back, from the log");
    }

    /// The button under a passage in "Near this paragraph": it hides that passage and
    /// leaves what Delu found about the two notes, whichever was logged first.
    #[test]
    fn delu_not_related_about_a_passage_keeps_what_was_found_between_the_notes() {
        let passage = |core: &mut GraphCore| {
            let (a, b) = (
                NoteKey::new("Essay.md").unwrap(),
                NoteKey::new("Lots.md").unwrap(),
            );
            let made = basis(content_hash("one passage"), content_hash("another"));
            core.dismiss_passage(&a, &b, made, 25).unwrap();
        };
        for passage_first in [true, false] {
            let (dir, mut core) = library();
            if passage_first {
                passage(&mut core);
                propose(&mut core, EdgeType::Supports);
            } else {
                propose(&mut core, EdgeType::Supports);
                passage(&mut core);
            }
            assert_eq!(card_of(&core).word(), CardWord::Agrees);
            assert!(card_of(&core).find().is_some());
            // A build reads the log again.
            build(&mut core, None);
            assert_eq!(card_of(&core).word(), CardWord::Agrees);
            assert!(card_of(&core).find().is_some());
            assert_eq!(
                core.passage_dismissals().len(),
                1,
                "the passage stays hidden"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// An older build's Confirm: the line it wrote in the note, and its two events.
    fn confirmed_by_an_older_build(dir: &Path, core: &mut GraphCore) {
        let edge = propose(core, EdgeType::PullsAgainst);
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        std::fs::write(
            dir.join("Essay.md"),
            ESSAY.replace("draft\n", "draft\npulls_against: \"[[Lots]]\"\n"),
        )
        .unwrap();
        core.record(RelationEvent::Confirmed {
            eid: core.new_id(),
            edge,
            ty: EdgeType::PullsAgainst,
            a: a.clone(),
            b,
            a_idea: None,
            b_idea: None,
            wrote: delu_graph::Wrote {
                note: a,
                key: "pulls_against".into(),
                target: "Lots".into(),
            },
            by: delu_graph::Actor::User,
            at: 25,
        })
        .unwrap();
        build(core, None);
    }

    /// The relations the graph draws between the two notes.
    fn drawn(core: &GraphCore) -> Vec<EdgeType> {
        core.petgraph().map_or_else(Vec::new, |e| {
            e.data()
                .edges()
                .iter()
                .filter(|e| e.status.is_visible())
                .map(|e| e.ty)
                .collect()
        })
    }

    #[test]
    fn delu_an_old_confirm_follows_the_header_after_a_pick_and_a_hand_edit() {
        let (dir, mut core) = library();
        confirmed_by_an_older_build(&dir, &mut core);
        assert_eq!(card_of(&core).word(), CardWord::Disagrees);
        assert_eq!(drawn(&core), [EdgeType::PullsAgainst]);
        core.pick(&card_of(&core), Pick::Agrees, 30).unwrap();
        build(&mut core, None);
        let card = card_of(&core);
        assert_eq!(card.word(), CardWord::Agrees);
        let ticked: Vec<Pick> = card
            .picks()
            .rows()
            .iter()
            .filter(|r| r.is_ticked())
            .map(|r| r.pick())
            .collect();
        assert_eq!(ticked, [Pick::Agrees], "one tick");
        assert_eq!(drawn(&core), [EdgeType::Supports]);
        // The person deletes the line themselves.
        std::fs::write(dir.join("Essay.md"), ESSAY).unwrap();
        build(&mut core, None);
        assert_eq!(core.cards("Essay.md", true), []);
        assert_eq!(drawn(&core), [] as [EdgeType; 0]);
        assert_eq!(essay(&dir), ESSAY, "the old record writes no note");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// How many notes Delu has found something between the essay and.
    fn found(core: &GraphCore) -> usize {
        core.cards("Essay.md", true)
            .iter()
            .filter(|c| c.find().is_some())
            .count()
    }

    fn card_of(core: &GraphCore) -> Card {
        core.cards("Essay.md", true)
            .into_iter()
            .find(|c| c.other().as_str() == "Lots.md")
            .expect("a card for the other note")
    }

    fn essay(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("Essay.md")).unwrap()
    }

    #[test]
    fn delu_a_find_writes_nothing_and_counts_at_once() {
        let (dir, mut core) = library();
        propose(&mut core, EdgeType::Supports);
        assert_eq!(essay(&dir), ESSAY);
        assert_eq!(std::fs::read_to_string(dir.join("Lots.md")).unwrap(), LOTS);
        let card = card_of(&core);
        assert_eq!(card.word(), CardWord::Agrees);
        assert!(card.question().is_some(), "Delu's question stands");
        assert_eq!(
            core.connections("Essay.md").len(),
            1,
            "and it is in the list"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_picking_the_word_writes_the_key_byte_exact_and_undo_restores_the_file() {
        let (dir, mut core) = library();
        propose(&mut core, EdgeType::Supports);
        let done = core.pick(&card_of(&core), Pick::Agrees, 30).unwrap();
        assert_eq!(done.message, "Marked as agreeing");
        assert_eq!(
            essay(&dir),
            "---\nstatus: draft\nsupports:\n  - \"[[Lots]]\"\n---\n# Essay\n\nParking mandates are a hidden tax on every renter in the city.\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Lots.md")).unwrap(),
            LOTS,
            "the other note is untouched"
        );
        core.undo_pick(&done.undo, 40).unwrap();
        assert_eq!(essay(&dir), ESSAY);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hand-edited note: CRLF line ends, a YAML comment, other keys around the new one, no
    /// final newline. A pick must change only the key it adds; undo gives the same bytes back.
    #[test]
    fn delu_a_pick_keeps_crlf_comments_and_every_other_byte_of_a_hand_edited_note() {
        let dir = temp("core-crlf");
        let text = "---\r\n# my own comment\r\ntags: [a, b]\r\nstatus: draft\r\n---\r\n# Essay\r\n\r\nParking mandates are a hidden tax on every renter in the city.";
        std::fs::write(dir.join("Essay.md"), text).unwrap();
        std::fs::write(dir.join("Lots.md"), LOTS).unwrap();
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        build(&mut core, None);
        propose(&mut core, EdgeType::Supports);
        let done = core.pick(&card_of(&core), Pick::Agrees, 30).unwrap();
        let after = essay(&dir);
        // everything of the original is still there, in order, with only the new lines added
        let kept: String = after
            .lines()
            .filter(|l| !l.contains("supports") && !l.contains("[[Lots]]"))
            .collect::<Vec<_>>()
            .join("\n");
        let orig: String = text.lines().collect::<Vec<_>>().join("\n");
        assert_eq!(kept, orig, "only the key's lines were added: {after:?}");
        assert!(after.ends_with("in the city."), "no newline was invented");
        core.undo_pick(&done.undo, 40).unwrap();
        assert_eq!(essay(&dir), text);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_a_pick_fails_cleanly_when_the_note_cannot_be_written_and_logs_nothing() {
        let (dir, mut core) = library();
        propose(&mut core, EdgeType::Supports);
        let card = card_of(&core);
        let log = dir.join(".delu/graph/relations.jsonl");
        let before = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(dir.join("Essay.md")).unwrap();
        let err = core.pick(&card, Pick::Disagrees, 30).err().unwrap();
        assert_eq!(err.0, "Could not save. Nothing changed.");
        assert!(!dir.join("Essay.md").exists());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review H2: the traces are the decision log on disk — missing or
    /// empty is no earlier results, non-empty is.
    #[test]
    fn relations_traces_read_the_decision_log() {
        let (dir, core) = library();
        assert_eq!(core.relations_traces(), Some(false), "no log yet");
        std::fs::create_dir_all(dir.join(".delu/graph")).unwrap();
        std::fs::write(dir.join(".delu/graph/relations.jsonl"), "").unwrap();
        assert_eq!(
            core.relations_traces(),
            Some(false),
            "an empty log is no results"
        );
        std::fs::write(dir.join(".delu/graph/relations.jsonl"), "{}\n").unwrap();
        assert_eq!(
            core.relations_traces(),
            Some(true),
            "results on disk are traces"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_not_related_writes_no_note_and_lapses_only_when_a_passage_changes() {
        let (dir, mut core) = library();
        let edge = propose(&mut core, EdgeType::PullsAgainst);
        core.dismiss(&edge, 30).unwrap();
        assert_eq!(found(&core), 0);
        assert_eq!(
            std::fs::read_to_string(dir.join("Essay.md")).unwrap(),
            ESSAY
        );
        // A rebuild with the notes as they were keeps it dismissed ...
        build(&mut core, None);
        let e = core.petgraph().unwrap().edge(&edge).unwrap();
        assert_eq!(e.status, Status::Dismissed);
        // ... and a changed passage lets the pair be a candidate again.
        std::fs::write(dir.join("Lots.md"), format!("{LOTS}\nA new thought.\n")).unwrap();
        build(&mut core, None);
        assert!(
            core.petgraph()
                .unwrap()
                .edge(&edge)
                .is_none_or(|e| e.status != Status::Dismissed)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_a_proposal_goes_stale_when_a_passage_changes() {
        let (dir, mut core) = library();
        propose(&mut core, EdgeType::Supports);
        assert_eq!(found(&core), 1);
        std::fs::write(
            dir.join("Lots.md"),
            "# Lots\n\nSomething else entirely now.\n",
        )
        .unwrap();
        build(&mut core, None);
        assert_eq!(found(&core), 0, "withdrawn silently");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_the_log_and_the_cache_round_trip_through_the_vault() {
        let (dir, mut core) = library();
        let edge = propose(&mut core, EdgeType::Supports);
        let log = std::fs::read_to_string(dir.join(".delu/graph/relations.jsonl")).unwrap();
        assert_eq!(log.lines().filter(|l| !l.is_empty()).count(), 1);
        assert!(log.contains("\"ev\":\"proposed\"") && log.contains(edge.as_str()));
        // A new session over the same folder finds the proposal from the log alone.
        let mut again = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        assert_eq!(again.load().decisions.events().len(), 1);
        build(&mut again, None);
        assert_eq!(found(&again), 1);
        // Vectors and layout come back from the cache, and a different model id misses it.
        let emb: Arc<dyn Embedder> = Arc::new(delu_embed::HashingEmbedder::new(32));
        let mut first = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let spec = first.spec(
            &GraphPrefs::default(),
            Some((emb.clone(), "hash32")),
            (Vec::new(), HashMap::new()),
            1,
        );
        first.install(BuildJob::new(spec).run());
        first.flush_cache("hash32");
        first.save_layout(&[(NoteKey::new("Essay.md").unwrap(), [1.5, -2.0])]);
        let mut second = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        assert_eq!(
            second
                .load()
                .positions
                .get(&NoteKey::new("Essay.md").unwrap()),
            Some(&[1.5, -2.0])
        );
        assert_eq!(second.cached_vectors("hash32").len(), 2);
        assert!(second.cached_vectors("other-model").is_empty());
        let spec = second.spec(
            &GraphPrefs::default(),
            Some((emb, "hash32")),
            (Vec::new(), HashMap::new()),
            2,
        );
        assert_eq!(
            spec.previous.len(),
            2,
            "the second session starts from the cached vectors"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_an_edit_is_seen_by_hash_and_only_the_changed_note_is_embedded_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(delu_embed::HashingEmbedder, AtomicUsize);
        impl Embedder for Counting {
            fn dim(&self) -> usize {
                self.0.dim()
            }
            fn embed(&self, t: &str) -> Vec<f32> {
                self.1.fetch_add(1, Ordering::Relaxed);
                self.0.embed(t)
            }
        }
        let dir = temp("incr");
        for i in 0..6 {
            std::fs::write(
                dir.join(format!("N{i}.md")),
                format!(
                    "# N{i}\n\nNote number {i} says something about parking and housing costs.\n"
                ),
            )
            .unwrap();
        }
        let counting = Arc::new(Counting(
            delu_embed::HashingEmbedder::new(32),
            AtomicUsize::new(0),
        ));
        let emb: Arc<dyn Embedder> = counting.clone();
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let go = |core: &mut GraphCore| {
            let spec = core.spec(
                &GraphPrefs::default(),
                Some((emb.clone(), "t")),
                (Vec::new(), HashMap::new()),
                1,
            );
            core.install(BuildJob::new(spec).run());
        };
        go(&mut core);
        let first = counting.1.load(Ordering::Relaxed);
        assert!(first >= 6);
        // Nothing changed: nothing to do.
        assert!(!core.needs_update(&["N2.md".into()], &[]));
        // An edit adds a link.
        std::fs::write(
            dir.join("N2.md"),
            "# N2\n\nNote number 2 says something about parking and housing costs. See [[N3]].\n",
        )
        .unwrap();
        assert!(core.needs_update(&["N2.md".into()], &[]));
        go(&mut core);
        let extra = counting.1.load(Ordering::Relaxed) - first;
        assert!(
            (1..=2).contains(&extra),
            "one note was embedded again, not six: {extra}"
        );
        let links = core.connections("N2.md");
        assert!(links.iter().any(|(t, h)| {
            *t == EdgeType::LinksTo
                && h.iter()
                    .any(|h| h.edge.to.note().is_some_and(|k| k.as_str() == "N3.md"))
        }));
        // A new file and a removed one count as changes too.
        std::fs::write(dir.join("New.md"), "# New\n").unwrap();
        assert!(core.needs_update(&["New.md".into()], &[]));
        assert!(core.needs_update(&[], &["N1.md".into()]));
        assert!(!core.needs_update(&[], &["never-existed.md".into()]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// QA 31: a sidebar rename tells nobody; the graph kept the old name and showed "0 connections" for the note
    /// at its new name, and again after it was renamed back.
    #[test]
    fn delu_a_rename_nobody_announced_is_seen_by_the_paths_and_the_graph_follows() {
        let dir = temp("corerename");
        std::fs::write(dir.join("A.md"), "# A\n\nSee [[B]].\n").unwrap();
        std::fs::write(dir.join("B.md"), "# B\n\nText.\n").unwrap();
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let spec = core.spec(
            &GraphPrefs::default(),
            None,
            (Vec::new(), HashMap::new()),
            1,
        );
        core.install(BuildJob::new(spec).run());
        assert!(!core.paths_differ());
        assert!(!core.connections("A.md").is_empty());
        std::fs::rename(dir.join("A.md"), dir.join("A, renamed.md")).unwrap();
        assert!(core.paths_differ(), "the graph is out of date");
        assert!(
            core.connections("A, renamed.md").is_empty(),
            "until it is built again"
        );
        let spec = core.spec(
            &GraphPrefs::default(),
            None,
            (Vec::new(), HashMap::new()),
            2,
        );
        core.install(BuildJob::new(spec).run());
        assert!(!core.paths_differ());
        assert!(!core.connections("A, renamed.md").is_empty());
        std::fs::rename(dir.join("A, renamed.md"), dir.join("A.md")).unwrap();
        let spec = core.spec(
            &GraphPrefs::default(),
            None,
            (Vec::new(), HashMap::new()),
            3,
        );
        core.install(BuildJob::new(spec).run());
        assert!(!core.connections("A.md").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A note renamed in the sidebar keeps its links though no text names the new name: the graph on screen carries the
    /// new path at once, and a build again still reads `[[B]]` as the renamed note (the places remember the old name).
    #[test]
    fn delu_a_renamed_note_keeps_the_links_written_with_its_old_name() {
        let dir = temp("corealias");
        std::fs::write(dir.join("A.md"), "# A\n\nSee [[B]].\n").unwrap();
        std::fs::write(dir.join("B.md"), "# B\n\nText.\n").unwrap();
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        build(&mut core, None);
        let before = core.connections("B.md").len();
        assert!(before > 0);
        std::fs::rename(dir.join("B.md"), dir.join("Folder B.md")).unwrap();
        let known = core.moved(&[("B.md".into(), "Folder B.md".into())]);
        assert_eq!(known.len(), 1);
        assert_eq!(
            core.connections("Folder B.md").len(),
            before,
            "at once, on the graph on screen"
        );
        build(&mut core, None);
        assert_eq!(
            core.connections("Folder B.md").len(),
            before,
            "and when it is built again"
        );
        assert!(core.connections("B.md").is_empty());
        // renamed back: the name is a note's again
        std::fs::rename(dir.join("Folder B.md"), dir.join("B.md")).unwrap();
        core.moved(&[("Folder B.md".into(), "B.md".into())]);
        build(&mut core, None);
        assert_eq!(core.connections("B.md").len(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delu_an_update_through_the_core_keeps_the_graph_and_falls_back_for_a_new_note() {
        let dir = temp("coreupdate");
        for i in 0..8 {
            std::fs::write(
                dir.join(format!("N{i}.md")),
                format!("# N{i}\n\nNote {i} about parking and housing costs.\n"),
            )
            .unwrap();
        }
        let emb: Arc<dyn Embedder> = Arc::new(delu_embed::HashingEmbedder::new(32));
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let prefs = GraphPrefs::default();
        let spec = core.spec(
            &prefs,
            Some((emb.clone(), "t")),
            (Vec::new(), HashMap::new()),
            1,
        );
        core.install(BuildJob::new(spec).run());
        let none = (Vec::new(), HashMap::new());
        std::fs::write(
            dir.join("N2.md"),
            "# N2\n\nNote 2 about parking. See [[N3]].\n",
        )
        .unwrap();
        let job = core
            .begin_update(vec!["N2.md".into()], &prefs, Some(emb.clone()), &none, 2)
            .unwrap();
        assert!(!core.ready(), "the engine is with the job while it runs");
        assert!(core.finish_update(job.run()));
        assert!(core.ready());
        assert!(
            core.connections("N2.md")
                .iter()
                .any(|(t, _)| *t == EdgeType::LinksTo)
        );
        std::fs::write(dir.join("New.md"), "# New\n").unwrap();
        let job = core
            .begin_update(vec!["New.md".into()], &prefs, Some(emb), &none, 3)
            .unwrap();
        assert!(
            !core.finish_update(job.run()),
            "a new note needs a full build"
        );
        assert!(core.ready(), "and the graph is back as it was");
        assert_eq!(core.note_count(), 8);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Slice C: a live "Not related" between two passages is a `Dismissed` event on the
    /// derived SimilarTo edge id (the id `add_edges` mints), with the passage basis the
    /// caller computed. It persists in the log and no note is touched.
    #[test]
    fn dismiss_passage_persists() {
        let (dir, mut core) = library();
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let made_from = basis(
            content_hash("the query passage"),
            content_hash("the hit passage"),
        );
        core.dismiss_passage(&a, &b, made_from.clone(), 42).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("Essay.md")).unwrap(),
            ESSAY,
            "no note is written"
        );
        assert_eq!(std::fs::read_to_string(dir.join("Lots.md")).unwrap(), LOTS);
        let derived = EdgeId::derive(EdgeType::SimilarTo, a.as_str(), b.as_str(), "");
        assert_eq!(
            derived,
            EdgeId::derive(EdgeType::SimilarTo, b.as_str(), a.as_str(), ""),
            "the id add_edges mints for the pair, in either order"
        );
        let log = std::fs::read_to_string(dir.join(".delu/graph/relations.jsonl")).unwrap();
        assert!(
            log.contains("\"ev\":\"dismissed\"") && log.contains(derived.as_str()),
            "{log}"
        );
        // A fresh session refolds the log alone, and the event keeps its basis.
        let again = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let folded = Decisions::fold(again.load().decisions.events());
        assert_eq!(folded.events().len(), 1);
        let RelationEvent::Dismissed {
            edge,
            ty,
            basis: stored,
            by,
            at,
            ..
        } = &folded.events()[0]
        else {
            panic!("the one event is the dismissal: {:?}", folded.events()[0]);
        };
        assert_eq!(*edge, derived);
        assert_eq!(*ty, EdgeType::SimilarTo);
        assert_eq!(
            *stored,
            format!("p:{made_from}"),
            "stored under the passage prefix"
        );
        assert_eq!(*by, delu_graph::Actor::User);
        assert_eq!(*at, 42);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Slice D: a live "Not related" sticks by passage basis — same passages stay
    /// dismissed after a restart (the log refolded), a changed hit passage lapses it,
    /// and an unrelated change (basis untouched) leaves it in force.
    #[test]
    fn not_related_persists_until_passage_changes() {
        use crate::delu_graph::ui::panel::live_hit_dismissed;
        let (dir, mut core) = library();
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let (query, hit) = (
            "Minimum lot sizes are the same trick, a rule that makes housing cost more.",
            "Street parking mandates are a tax nobody voted for, paid by tenants.",
        );
        let made = basis(content_hash(query), content_hash(hit));
        core.dismiss_passage(&a, &b, made, 7).unwrap();
        let snap = core.passage_dismissals();
        assert!(
            live_hit_dismissed(&a, &b, query, hit, &snap),
            "same passages: still dismissed"
        );
        assert!(
            live_hit_dismissed(&b, &a, hit, query, &snap),
            "either order: the basis matches swapped too"
        );
        // Simulated restart: a fresh core refolds the log alone.
        let mut again = GraphCore::new(dir.clone(), dir.join(".cache"), "lib", Seq::boxed());
        let snap = again.passage_dismissals();
        assert!(
            live_hit_dismissed(&a, &b, query, hit, &snap),
            "after a restart the dismissal still filters the hit"
        );
        assert!(
            !live_hit_dismissed(
                &a,
                &b,
                query,
                "A wholly different passage about kerbs.",
                &snap
            ),
            "the hit passage changed: the basis differs and the hit returns"
        );
        assert!(
            !live_hit_dismissed(
                &a,
                &b,
                "A changed query paragraph about gardens.",
                hit,
                &snap
            ),
            "the query passage changed: the basis differs and the hit returns"
        );
        assert!(
            live_hit_dismissed(&a, &b, query, hit, &snap),
            "only an unrelated paragraph changed: the basis is untouched, still dismissed"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Slice C: live query runs only once the similarity index exists, returns the
    /// other note's passage as pointers (key, block, bytes, score), and never the
    /// excluded note itself.
    #[test]
    fn delu_live_query_ranks_passages_once_similarity_is_built() {
        let (dir, mut core) = library();
        let emb: Arc<dyn Embedder> = Arc::new(delu_embed::HashingEmbedder::new(64));
        let (essay, lots) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let passage = "Minimum lot sizes are the same trick, a rule that makes housing cost more.";
        assert!(!core.similar_ready());
        assert!(
            core.live_query(emb.as_ref(), &essay, passage, 5).is_empty(),
            "no similarity index, no live hits"
        );
        build(&mut core, Some(emb.clone()));
        assert!(core.similar_ready());
        let hits = core.live_query(emb.as_ref(), &essay, passage, 5);
        assert!(
            hits.iter().all(|h| h.key.as_str() != "Essay.md"),
            "the note being written is excluded: {hits:?}"
        );
        assert!(
            hits.iter().all(|h| h.score >= 0.4),
            "floored like Similar edges"
        );
        let hit = hits
            .iter()
            .find(|h| h.key == lots)
            .unwrap_or_else(|| panic!("the lots passage is found: {hits:?}"));
        assert_eq!(
            &LOTS[hit.bytes.clone()],
            passage,
            "bytes point at the passage"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn rss_kb() -> u64 {
        let out = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    }

    fn cpu_s() -> f64 {
        let out = std::process::Command::new("ps")
            .args(["-o", "time=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        let t = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let (m, s) = t.split_once(':').unwrap_or(("0", "0"));
        m.parse::<f64>().unwrap_or(0.0) * 60.0 + s.parse::<f64>().unwrap_or(0.0)
    }

    /// Budget check for CONSTITUTION articles 1 and 2 on a 2,000-note library. Run with:
    /// `cargo test --release --bin delu-pad delu_bench_2k -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark: run by hand"]
    fn delu_bench_2k_notes_idle_budget() {
        bench_notes(2_000);
    }

    /// The same at 15,000 notes (the one-edit budget is 500 ms). Run with:
    /// `cargo test --release --bin delu-pad delu_bench_15k -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark: run by hand"]
    fn delu_bench_15k_notes_one_edit_budget() {
        bench_notes(15_000);
    }

    fn bench_notes(count: usize) {
        let dir = temp("bench");
        let topics = [
            "parking", "housing", "transit", "zoning", "taxes", "schools", "energy", "water",
            "health", "bikes",
        ];
        let words = [
            "rule", "city", "cost", "people", "market", "policy", "study", "claim", "evidence",
            "build", "street", "plan", "price", "local", "change", "limit",
        ];
        for i in 0..count {
            let t = topics[i % topics.len()];
            let mut body = format!("# Note {i} on {t}\n\n");
            for p in 0..4 {
                let mut s = String::new();
                for w in 0..24 {
                    s.push_str(words[(i * 7 + p * 5 + w * 3) % words.len()]);
                    s.push(' ');
                    if w % 8 == 0 {
                        s.push_str(t);
                        s.push(' ');
                    }
                }
                body.push_str(&format!("{s}\n\n"));
            }
            if i % 5 == 0 {
                body.push_str(&format!("See [[Note {}]]. #{t}\n", (i + 1) % count));
            }
            std::fs::write(dir.join(format!("Note {i}.md")), body).unwrap();
        }
        let before = rss_kb();
        let emb: Arc<dyn Embedder> = Arc::new(delu_embed::HashingEmbedder::new(256));
        let mut core = GraphCore::new(dir.clone(), dir.join(".cache"), "bench", Seq::boxed());
        let t0 = std::time::Instant::now();
        let spec = core.spec(
            &GraphPrefs::default(),
            Some((emb.clone(), "bench")),
            (Vec::new(), HashMap::new()),
            1,
        );
        core.install(BuildJob::new(spec).run());
        let full_ms = t0.elapsed().as_millis();
        core.flush_cache("bench");
        let after_build = rss_kb();
        let stats = core.engine().unwrap().stats();
        // An edit: the hash check, then an update that embeds one note and scans its rows.
        let t1 = std::time::Instant::now();
        assert!(!core.needs_update(&["Note 3.md".into()], &[]));
        let noop_us = t1.elapsed().as_micros();
        std::fs::write(
            dir.join("Note 3.md"),
            "# Note 3\n\nChanged the claim about parking cost and rules.\n",
        )
        .unwrap();
        let t2 = std::time::Instant::now();
        assert!(core.needs_update(&["Note 3.md".into()], &[]));
        let job = core
            .begin_update(
                vec!["Note 3.md".into()],
                &GraphPrefs::default(),
                Some(emb),
                &(Vec::new(), HashMap::new()),
                2,
            )
            .unwrap();
        assert!(
            core.finish_update(job.run()),
            "one edit is an update, not a full build"
        );
        let edit_ms = t2.elapsed().as_millis();
        // Idle: no task exists in the core; nothing may use the CPU.
        let (c0, t3) = (cpu_s(), std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_secs(3));
        let idle_cpu = cpu_s() - c0;
        let held = rss_kb();
        eprintln!(
            "BENCH {count} notes: {} notes, {} areas | full build {full_ms} ms | save with no change {noop_us} us | one edit {edit_ms} ms | rss before {} MB, after build {} MB, idle {} MB (vectors {} KB) | idle cpu over {:?}: {idle_cpu:.2} s",
            stats.notes,
            stats.areas,
            before / 1024,
            after_build / 1024,
            held / 1024,
            core.vector_bytes() / 1024,
            t3.elapsed()
        );
        assert!(idle_cpu < 0.05, "idle CPU {idle_cpu}");
        if count <= 2_000 {
            assert!(
                (held - before) / 1024 < 150,
                "idle memory grew by {} MB",
                (held - before) / 1024
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn sample_ref(note: &str, hash: u64) -> delu_graph::IdeaRef {
        delu_graph::IdeaRef {
            note: NoteKey::new(note).unwrap(),
            id: delu_graph::IdeaId::derive(&NoteKey::new(note).unwrap(), hash, 0),
            hash,
            anchor: delu_annot::Anchor {
                exact: "Parking mandates are a hidden tax".into(),
                prefix: String::new(),
                suffix: String::new(),
                start: 0,
                end: 34,
                block_hash: None,
            },
            heading: String::new(),
        }
    }

    /// M1 (review round 1): after a restart the in-memory refs are gone, so the log's
    /// scoped refs seed the map; and a rename carries in-memory refs to the new path.
    #[test]
    fn idea_refs_seed_from_the_log_and_follow_a_rename() {
        let (dir, mut core) = library();
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let edge_id = EdgeId::derive(EdgeType::Supports, a.as_str(), b.as_str(), "");
        let ev = delu_graph::RelationEvent::Proposed {
            eid: "seed1".into(),
            edge: edge_id,
            ty: EdgeType::Supports,
            a: a.clone(),
            b: b.clone(),
            a_idea: Some(sample_ref("Essay.md", 77)),
            b_idea: Some(sample_ref("Lots.md", 88)),
            evidence: vec![],
            by: delu_graph::Actor::Ai,
            model: None,
            reason: None,
            confidence: delu_graph::Weight::new(0.5),
            basis: "p:x".into(),
            at: 1,
        };
        let decisions = delu_graph::Decisions::fold(&[ev]);
        core.idea_refs.clear();
        core.seed_idea_refs(&decisions);
        assert_eq!(core.idea_refs.get(&a).map(Vec::len), Some(1));
        assert_eq!(core.idea_refs.get(&b).map(Vec::len), Some(1));
        let places = delu_graph::Places::default()
            .reconcile(
                &[delu_graph::PlaceNote {
                    path: "Essay.md",
                    id: Some("x"),
                    hash: 1,
                }],
                ["Essay.md"],
            )
            .reconcile(
                &[delu_graph::PlaceNote {
                    path: "Essays/Essay.md",
                    id: Some("x"),
                    hash: 1,
                }],
                [],
            );
        core.places = Some(places);
        core.seed_idea_refs(&delu_graph::Decisions::default());
        let moved = NoteKey::new("Essays/Essay.md").unwrap();
        assert!(
            core.idea_refs.contains_key(&moved),
            "refs followed the rename"
        );
        assert!(!core.idea_refs.contains_key(&a));
        assert_eq!(
            core.idea_refs[&moved][0].note.as_str(),
            "Essays/Essay.md",
            "ref note rewritten"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
