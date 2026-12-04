//! Building the graph in slices.
//!
//! `delu_graph::build_graph` runs to the end in one call. The app cannot do that on the web (one
//! thread, a frame to draw) and does not want to hold every note's text at once anywhere. So the same
//! pipeline is run here as a job that reads and parses a chunk of notes per step, embeds only the notes
//! whose text changed, finds neighbours a few rows per step, and then joins the pieces. Native runs the
//! whole job on the background executor; the web build runs a step per idle slice.
//!
//! No clock and no randomness: the time to stamp new edges with comes in as an input.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use delu_annot::{Annotation, NoteId};
use delu_embed::Embedder;
use delu_graph::{
    BuildConfig, Decisions, EdgeId, EdgeType, EmbeddedNote, GraphData, NodeId, NoteKey, NoteSource,
    NoteTexts, ParsedNote, PetGraphEngine, Progress as SimilarProgress, RelationEvent, SimilarityBuilder, Status, StemResolver,
    TextIndex, add_same_question_edges, add_tensions, content_hash, detect_areas, embed_notes, ingest,
};

use super::library::read_note;

/// Notes read and parsed per step when a job runs to the end in one go (bounds the text held at once).
pub(crate) const CHUNK: usize = 256;

/// Everything a build reads. Owned, so a job can move to another thread.
pub(crate) struct BuildSpec {
    /// The library folder.
    pub(crate) root: PathBuf,
    /// The notes, relative to `root`.
    pub(crate) paths: Vec<String>,
    /// Extraction, similarity, question and area settings.
    pub(crate) cfg: BuildConfig,
    /// Find similar notes.
    pub(crate) similar: bool,
    /// Detect same questions.
    pub(crate) same_question: bool,
    /// The embedder; `None` until the person turns meaning search on, and on the web.
    pub(crate) embedder: Option<Arc<dyn Embedder>>,
    /// The decision log, folded.
    pub(crate) decisions: Decisions,
    /// The reader's contradiction annotations, for tensions.
    pub(crate) annotations: Vec<Annotation>,
    /// Which note an annotation's note id is.
    pub(crate) annotation_keys: HashMap<String, NoteKey>,
    /// Vectors from the cache or the last build; reused for notes whose text did not change.
    pub(crate) previous: HashMap<NoteKey, EmbeddedNote>,
    /// Now, Unix ms, for new edges.
    pub(crate) now: i64,
}

/// A finished build.
pub(crate) struct Built {
    /// The engine, with decisions, areas and similarity attached.
    pub(crate) engine: PetGraphEngine,
    /// The notes in node order.
    pub(crate) keys: Vec<NoteKey>,
    /// Their vectors.
    pub(crate) embedded: Vec<EmbeddedNote>,
    /// Notes embedded this time (the rest came from `previous`).
    pub(crate) embedded_fresh: usize,
    /// True if the vectors differ from `previous` and the cache is due a write.
    pub(crate) vectors_changed: bool,
}

/// What a step did.
pub(crate) enum Step {
    /// More to do.
    More {
        /// Units done in this stage.
        done: usize,
        /// Units in this stage.
        total: usize,
    },
    /// Finished.
    Done(Box<Built>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Nodes,
    Edges,
    Neighbours,
    Link,
    Areas,
}

/// The job.
pub(crate) struct BuildJob {
    spec: BuildSpec,
    stage: Stage,
    cursor: usize,
    keys: Vec<NoteKey>,
    resolver: StemResolver,
    data: GraphData,
    parsed: Vec<ParsedNote>,
    embedded: Vec<EmbeddedNote>,
    fresh: usize,
    dim_checked: bool,
    builder: Option<SimilarityBuilder>,
    index: Option<delu_graph::SimilarityIndex>,
    decisions: Decisions,
    areas: Option<delu_graph::Areas>,
}

/// The basis a proposal or dismissal was made from, for two content hashes, in either order.
pub(crate) fn basis(a: u64, b: u64) -> String {
    format!("{a:016x}{b:016x}")
}

/// Drops the decisions whose passages have changed since: a proposal made from text that is gone
/// is withdrawn silently and its pair becomes a candidate again; a dismissal lapses when a passage
/// changes ("not proposed again unless one of the two passages changes"). The log on disk is not
/// touched: this only decides which events the graph folds.
pub(crate) fn live_decisions(decisions: &Decisions, hash_of: &dyn Fn(&NoteKey) -> Option<u64>) -> Decisions {
    let mut lapsed: HashSet<EdgeId> = HashSet::new();
    for d in decisions.iter() {
        let (Some(ha), Some(hb)) = (hash_of(&d.a), hash_of(&d.b)) else { continue };
        let basis_now = [basis(ha, hb), basis(hb, ha)];
        let made_from = match d.status {
            Status::Proposed => d.proposal.as_ref().map(|p| p.basis.clone()),
            Status::Dismissed => decisions
                .events()
                .iter()
                .rev()
                .find_map(|e| match e {
                    RelationEvent::Dismissed { edge, basis, .. } if *edge == d.edge => Some(basis.clone()),
                    _ => None,
                }),
            _ => None,
        };
        if let Some(b) = made_from
            && !b.is_empty()
            && !basis_now.contains(&b)
        {
            lapsed.insert(d.edge.clone());
        }
    }
    if lapsed.is_empty() {
        return decisions.clone();
    }
    let kept: Vec<RelationEvent> = decisions.events().iter().filter(|e| !lapsed.contains(e.edge())).cloned().collect();
    Decisions::fold(&kept)
}

/// Gives no text: the first pass of area detection, which only needs the groups.
struct NoTexts;

impl NoteTexts for NoTexts {
    fn text(&self, _: &NoteKey) -> Option<&str> {
        None
    }
}

impl BuildJob {
    /// A job over `spec`.
    pub(crate) fn new(spec: BuildSpec) -> Self {
        let keys: Vec<NoteKey> = spec.paths.iter().filter_map(|p| NoteKey::new(p).ok()).collect();
        let resolver = StemResolver::new(keys.iter());
        let decisions = spec.decisions.clone();
        Self {
            spec,
            stage: Stage::Nodes,
            cursor: 0,
            keys,
            resolver,
            data: GraphData::default(),
            parsed: Vec::new(),
            embedded: Vec::new(),
            fresh: 0,
            dim_checked: false,
            builder: None,
            index: None,
            decisions,
            areas: None,
        }
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        if !(self.spec.similar || self.spec.same_question) {
            return None;
        }
        // `available` loads a lazy model, so it is asked only once something needs a vector.
        self.spec.embedder.clone().filter(|e| e.available())
    }

    /// Runs to the end.
    pub(crate) fn run(mut self) -> Built {
        loop {
            if let Step::Done(b) = self.step(CHUNK) {
                return *b;
            }
        }
    }

    /// Does about `budget` notes' (or neighbour rows') worth of work.
    pub(crate) fn step(&mut self, budget: usize) -> Step {
        let budget = budget.max(1);
        match self.stage {
            Stage::Nodes => {
                let end = (self.cursor + budget).min(self.keys.len());
                for key in self.keys.get(self.cursor..end).unwrap_or_default() {
                    let text = read_note(&self.spec.root, key.as_str()).unwrap_or_default();
                    let is_source = delu_md::frontmatter_get(&text, "type").is_some_and(|t| t == "source")
                        || self.spec.cfg.extract.source_folders.iter().any(|f| key.path().is_within(f));
                    self.data.add_note(
                        key.clone(),
                        delu_md::title(&text, key.title_hint()),
                        delu_md::word_count(&text),
                        content_hash(&text),
                        is_source,
                    );
                }
                self.cursor = end;
                self.advance_if(end >= self.keys.len(), Stage::Edges);
                self.more(self.cursor, self.keys.len())
            }
            Stage::Edges => {
                let end = (self.cursor + budget).min(self.keys.len());
                let sources: Vec<NoteSource> = self
                    .keys
                    .get(self.cursor..end)
                    .unwrap_or_default()
                    .iter()
                    .map(|k| NoteSource::new(k.clone(), read_note(&self.spec.root, k.as_str()).unwrap_or_default()))
                    .collect();
                let mut parsed = ingest(&sources, &self.resolver, &self.spec.cfg.extract, self.spec.now, &mut self.data);
                if let Some(emb) = self.embedder() {
                    if !self.dim_checked {
                        // Vectors from another model (a different size) are not reused.
                        let dim = emb.dim();
                        self.spec.previous.retain(|_, v| v.vector.len() == dim);
                        self.dim_checked = true;
                    }
                    let vectors = embed_notes(&*emb, &parsed, Some(&self.spec.previous));
                    self.fresh += vectors
                        .iter()
                        .filter(|v| self.spec.previous.get(&v.key).is_none_or(|old| old.hash != v.hash))
                        .count();
                    self.embedded.extend(vectors);
                }
                for p in &mut parsed {
                    // The passages were only needed to embed; do not hold every note's text.
                    p.passages = Vec::new();
                    if !self.spec.same_question {
                        p.questions.clear();
                    }
                }
                self.parsed.extend(parsed);
                self.cursor = end;
                let done = end >= self.keys.len();
                if done {
                    let wants = self.spec.similar && !self.embedded.is_empty() && self.embedded.len() == self.parsed.len();
                    self.advance_if(true, if wants { Stage::Neighbours } else { Stage::Link });
                }
                self.more(self.cursor, self.keys.len())
            }
            Stage::Neighbours => {
                if self.builder.is_none() {
                    let dim = self.embedder().map_or(0, |e| e.dim());
                    let notes: Vec<(NodeId, EmbeddedNote)> =
                        self.parsed.iter().map(|p| p.node).zip(self.embedded.iter().cloned()).collect();
                    self.builder = Some(SimilarityBuilder::new(notes, dim, self.spec.cfg.similar.clone()));
                }
                let progress = self.builder.as_mut().map(|b| b.step(budget));
                match progress {
                    Some(SimilarProgress::More { done, total }) => Step::More { done, total },
                    _ => {
                        self.advance_if(true, Stage::Link);
                        Step::More { done: 1, total: 1 }
                    }
                }
            }
            Stage::Link => {
                self.link();
                self.advance_if(true, Stage::Areas);
                Step::More { done: 1, total: 1 }
            }
            Stage::Areas => {
                let areas = self.areas();
                self.areas = Some(areas);
                Step::Done(Box::new(self.finish()))
            }
        }
    }

    fn advance_if(&mut self, cond: bool, next: Stage) {
        if cond {
            self.stage = next;
            self.cursor = 0;
        }
    }

    fn more(&self, done: usize, total: usize) -> Step {
        Step::More { done, total }
    }

    /// Same questions, tensions, similar edges and decisions, in the order `build_graph` has them.
    fn link(&mut self) {
        let now = self.spec.now;
        if self.spec.same_question
            && let Some(emb) = self.embedder()
        {
            add_same_question_edges(&mut self.data, &*emb, &self.parsed, &self.spec.cfg.question, now);
        }
        // Tensions come from the reader's contradiction annotations; only those notes' text is read.
        if !self.spec.annotations.is_empty() {
            let wanted: HashSet<&NoteKey> = self.spec.annotation_keys.values().collect();
            let sources: Vec<NoteSource> = wanted
                .into_iter()
                .filter_map(|k| read_note(&self.spec.root, k.as_str()).map(|t| NoteSource::new(k.clone(), t)))
                .collect();
            let keys = &self.spec.annotation_keys;
            let key_of = |id: &NoteId| keys.get(id.as_str()).cloned();
            add_tensions(&mut self.data, &self.spec.annotations, &key_of, &TextIndex::new(&sources));
        }
        // The decisions that still apply: a proposal or dismissal made from text that has changed lapses.
        let hashes: HashMap<NoteKey, u64> = self.data.note_nodes().map(|(_, n)| (n.key.clone(), n.content_hash)).collect();
        self.decisions = live_decisions(&self.spec.decisions, &|k| hashes.get(k).copied());
        if let Some(builder) = self.builder.take() {
            let decisions = &self.decisions;
            let data = &self.data;
            let dismissed = |a: NodeId, b: NodeId| {
                let key = |n: NodeId| data.note(n).map(|x| x.key.as_str().to_owned());
                match (key(a), key(b)) {
                    (Some(ka), Some(kb)) => {
                        let id = EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, "");
                        decisions.get(&id).is_some_and(|d| d.status == Status::Dismissed)
                    }
                    _ => false,
                }
            };
            let index = builder.finish_skipping(&dismissed);
            let by_node: HashMap<NodeId, u64> = self.data.note_nodes().map(|(id, n)| (id, n.content_hash)).collect();
            index.add_edges(&mut self.data, now, &|a, b| {
                basis(by_node.get(&a).copied().unwrap_or(0), by_node.get(&b).copied().unwrap_or(0))
            });
            self.index = Some(index);
        }
        self.decisions.apply(&mut self.data);
    }

    /// Areas in two passes: the groups first, then their names from the start of each area's best
    /// connected notes, so no more than a few notes per area are ever read for naming.
    fn areas(&self) -> delu_graph::Areas {
        let cfg = &self.spec.cfg.areas;
        let first = detect_areas(&self.data, &NoTexts, cfg);
        if first.areas.is_empty() {
            return first;
        }
        let mut degree: HashMap<NodeId, u32> = HashMap::new();
        for e in self.data.edges().iter().filter(|e| e.status.is_visible()) {
            for n in [e.from, e.to] {
                *degree.entry(n).or_default() += 1;
            }
        }
        let mut texts: HashMap<NoteKey, String> = HashMap::new();
        for area in &first.areas {
            let mut members = area.members.clone();
            members.sort_by(|a, b| degree.get(b).cmp(&degree.get(a)).then(a.cmp(b)));
            for n in members.into_iter().take(cfg.label_notes) {
                let Some(key) = self.data.note(n).map(|x| x.key.clone()) else { continue };
                if let Some(t) = read_note(&self.spec.root, key.as_str()) {
                    let cut = t.char_indices().nth(cfg.label_chars).map_or(t.len(), |(i, _)| i);
                    texts.insert(key, t.get(..cut).unwrap_or(&t).to_owned());
                }
            }
        }
        detect_areas(&self.data, &texts, cfg)
    }

    fn finish(&mut self) -> Built {
        let data = std::mem::take(&mut self.data);
        let mut engine = PetGraphEngine::new(data)
            .with_decisions(self.decisions.clone())
            .with_areas(self.areas.take().unwrap_or_default());
        if let Some(index) = self.index.take() {
            engine = engine.with_similarity(index);
        }
        let embedded = std::mem::take(&mut self.embedded);
        let vectors_changed = self.fresh > 0 || embedded.len() != self.spec.previous.len();
        Built {
            engine,
            keys: std::mem::take(&mut self.keys),
            embedded,
            embedded_fresh: self.fresh,
            vectors_changed,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use delu_graph::GraphEngine;

    pub(crate) fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-graph-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub(crate) fn spec_for(root: &std::path::Path, embedder: Option<Arc<dyn Embedder>>) -> BuildSpec {
        BuildSpec {
            root: root.to_path_buf(),
            paths: super::super::library::list_notes(root),
            cfg: BuildConfig::default(),
            similar: true,
            same_question: true,
            embedder,
            decisions: Decisions::default(),
            annotations: Vec::new(),
            annotation_keys: HashMap::new(),
            previous: HashMap::new(),
            now: 1,
        }
    }

    #[test]
    fn delu_a_job_is_send_so_native_can_run_it_on_the_background_executor() {
        fn is_send<T: Send>() {}
        is_send::<BuildJob>();
        is_send::<Built>();
    }

    #[test]
    fn delu_sliced_steps_give_the_same_graph_as_one_call() {
        let dir = temp("slices");
        std::fs::write(dir.join("Essay.md"), "# Essay\n\nSee [[Shoup]] #parking\n\nParking mandates are a hidden tax on every renter.\n").unwrap();
        std::fs::write(dir.join("Shoup.md"), "# Shoup\n\nFree parking is paid for by everyone, drivers or not.\n").unwrap();
        let emb: Arc<dyn Embedder> = Arc::new(delu_embed::HashingEmbedder::new(64));
        let whole = BuildJob::new(spec_for(&dir, Some(emb.clone()))).run();
        let mut job = BuildJob::new(spec_for(&dir, Some(emb)));
        let mut steps = 0;
        let sliced = loop {
            steps += 1;
            if let Step::Done(b) = job.step(1) {
                break *b;
            }
        };
        assert!(steps > 4, "one note per step takes several steps, took {steps}");
        assert_eq!(whole.engine.stats(), sliced.engine.stats());
        assert_eq!(whole.engine.stats().notes, 2);
        assert!(whole.engine.stats().edges.get(&EdgeType::LinksTo).copied().unwrap_or(0) >= 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
