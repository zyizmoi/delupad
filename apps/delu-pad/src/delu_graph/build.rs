//! Building the graph in slices.
//!
//! `delu_graph::build_graph` runs to the end in one call. The app cannot do that on the web (one
//! thread, a frame to draw) and does not want to hold every note's text at once anywhere. So the same
//! pipeline is run here as a job that reads and parses a chunk of notes per step, embeds only the notes
//! whose text changed, finds neighbours a few rows per step, and then joins the pieces. Native runs the
//! steps on the background executor; the web build runs a few per slice.
//!
//! No clock and no randomness: the time to stamp new edges with comes in as an input.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use delu_annot::{Annotation, NoteId};
use delu_embed::Embedder;
use delu_graph::{
    AreaConfig, BuildConfig, Decisions, Edge, EdgeId, EdgeType, EmbeddedNote, GraphData, IdeaRef,
    NodeId, NoteKey, NoteSource, NoteTexts, Origin, OutsideLink, ParsedNote, PetGraphEngine,
    PlaceNote, Places, Progress as SimilarProgress, RelationEvent, SimilarityBuilder, Status,
    StemResolver, TextIndex, add_outside_links, add_same_question_edges, add_tensions,
    content_hash, detect_areas, embed_notes, idea_ref, ingest_with_previous,
};

use super::library::read_note;

/// Notes read and parsed per step when a test runs a job to the end in one go.
#[cfg(test)]
const CHUNK: usize = 256;
/// Every note is needed twice: for its title and hash, and once all titles are known for its links. Up to
/// this many bytes of text stay between the two, so a library of that size is read once; the notes past it
/// are read again. All of it goes as the second pass takes it.
const TEXT_KEPT: usize = 8 << 20;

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
    /// Where notes the decisions are about have been (so a rename or a move carries them).
    pub(crate) places: Places,
    /// The reader's contradiction annotations, for tensions.
    pub(crate) annotations: Vec<Annotation>,
    /// Which note an annotation's note id is.
    pub(crate) annotation_keys: HashMap<String, NoteKey>,
    /// Links to and from notes of other main folders.
    pub(crate) outside: Vec<OutsideLink>,
    /// Vectors from the cache or the last build; reused for notes whose text did not change.
    pub(crate) previous: HashMap<NoteKey, EmbeddedNote>,
    /// Previous build's idea refs per note, beside `previous` vectors (graph-idea-nodes slice 2).
    pub(crate) previous_ideas: HashMap<NoteKey, Vec<IdeaRef>>,
    /// Hubness `r` per idea from the last full build, reused for untouched rows in updates.
    pub(crate) previous_idea_r: HashMap<delu_graph::IdeaId, f32>,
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
    /// True if the vectors differ from `previous` and the cache is due a write.
    pub(crate) vectors_changed: bool,
    /// Where the notes are now; the caller saves it when it differs from what it had.
    pub(crate) places: Places,
    /// Where they were when the build began.
    pub(crate) places_from: Places,
    /// This build's hubness `r` per idea, for the next update.
    pub(crate) idea_r: HashMap<delu_graph::IdeaId, f32>,
    /// This build's idea refs per note, kept beside the vectors for the next build.
    pub(crate) idea_refs: HashMap<NoteKey, Vec<IdeaRef>>,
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
    idea_builder: Option<delu_graph::IdeaSimilarityBuilder>,
    decisions: Decisions,
    areas: Option<delu_graph::Areas>,
    /// Each note's path, `id` and text hash, to find the notes that moved.
    seen: Vec<(String, Option<String>, u64)>,
    places: Places,
    /// Notes that could not be read this build (a cloud placeholder, a locked
    /// file): they keep their previous hash and vectors instead of being built
    /// as empty notes whose edges and dismissals lapse for a read failure.
    unreadable: std::collections::HashSet<NoteKey>,
    /// The texts of the first notes, from the first pass to the second ([`TEXT_KEPT`]).
    texts: Vec<String>,
    texts_bytes: usize,
}

/// The basis a proposal or dismissal was made from, for two content hashes, in either order.
pub(crate) fn basis(a: u64, b: u64) -> String {
    format!("{a:016x}{b:016x}")
}

/// The basis of a live-passage dismissal: the two passage hashes under a `p:`
/// prefix, marking it as a passage basis rather than a whole-note one. The prefix
/// is what tells the kinds apart: the decisions fold leaves a passage dismissal out
/// (it answers nothing about the two notes), and it stays in the log for the live
/// filter, which lapses it when a passage changes.
pub(crate) fn passage_basis(a: u64, b: u64) -> String {
    format!("p:{}", basis(a, b))
}

/// True for a basis minted by [`passage_basis`].
pub(crate) fn is_passage_basis(b: &str) -> bool {
    b.starts_with("p:")
}

/// The refs of one parsed note's ideas, from the idea nodes ingest just added: kept beside
/// the previous vectors so the next build can match ids across an edit (slice 2).
fn idea_refs_for(p: &ParsedNote, text: &str, data: &GraphData) -> Vec<IdeaRef> {
    let mut out = Vec::with_capacity(p.ideas.len());
    for (d, nid) in p.ideas.iter().zip(&p.idea_nodes) {
        let Some(nid) = nid else {
            continue;
        };
        let Some(node) = data.idea(*nid) else {
            continue;
        };
        out.push(idea_ref(&p.key, node.id.clone(), d, text, ""));
    }
    out
}

/// Drops the decisions whose passages have changed since: a proposal made from text that is gone
/// is withdrawn silently and its pair becomes a candidate again; a dismissal lapses when a passage
/// changes ("not proposed again unless one of the two passages changes"). The log on disk is not
/// touched: this only decides which events the graph folds.
pub(crate) fn live_decisions(
    decisions: &Decisions,
    hash_of: &dyn Fn(&NoteKey) -> Option<u64>,
    idea_hash_of: &dyn Fn(&delu_graph::IdeaId) -> Option<u64>,
) -> Decisions {
    let mut lapsed: HashSet<EdgeId> = HashSet::new();
    let mut lapsed_scoped: HashSet<(
        EdgeId,
        Option<delu_graph::IdeaId>,
        Option<delu_graph::IdeaId>,
    )> = HashSet::new();
    for d in decisions.iter() {
        // Scoped (idea-pair) records lapse by their idea hashes, below.
        for r in decisions.for_edge(&d.edge) {
            if let (Some(ra), Some(rb)) = (&r.a_idea, &r.b_idea)
                && matches!(r.status, Status::Proposed | Status::Dismissed)
                && !r.basis.is_empty()
            {
                // Two basis formats lapse side by side (review B3): scoped proposals
                // carry `p:` idea hashes; dismissals carry the whole-note basis and
                // lapse when either note's text changes, as they always have. An idea
                // that no longer resolves lapses its record too.
                let now_p = match (idea_hash_of(&ra.id), idea_hash_of(&rb.id)) {
                    (Some(ha), Some(hb)) => Some([
                        format!("p:{ha:016x}{hb:016x}"),
                        format!("p:{hb:016x}{ha:016x}"),
                    ]),
                    _ => None,
                };
                let now_note = match (hash_of(&r.a), hash_of(&r.b)) {
                    (Some(ha), Some(hb)) => Some([basis(ha, hb), basis(hb, ha)]),
                    _ => None,
                };
                let matches_now = if r.basis.starts_with("p:") {
                    now_p.is_some_and(|n| n.contains(&r.basis))
                } else {
                    now_note.is_some_and(|n| n.contains(&r.basis))
                };
                if !matches_now {
                    lapsed_scoped.insert((
                        r.edge.clone(),
                        Some(ra.id.clone()),
                        Some(rb.id.clone()),
                    ));
                }
            }
        }
        if d.a_idea.is_some() && d.b_idea.is_some() {
            continue;
        }
        let (Some(ha), Some(hb)) = (hash_of(&d.a), hash_of(&d.b)) else {
            continue;
        };
        let basis_now = [basis(ha, hb), basis(hb, ha)];
        let made_from = match d.status {
            Status::Proposed => d.proposal.as_ref().map(|p| p.basis.clone()),
            Status::Dismissed => decisions.events().iter().rev().find_map(|e| match e {
                RelationEvent::Dismissed { edge, basis, .. }
                    if *edge == d.edge && !is_passage_basis(basis) =>
                {
                    Some(basis.clone())
                }
                _ => None,
            }),
            _ => None,
        };
        if let Some(b) = made_from
            && !b.is_empty()
            && !is_passage_basis(&b)
            && !basis_now.contains(&b)
        {
            lapsed.insert(d.edge.clone());
        }
    }
    if lapsed.is_empty() && lapsed_scoped.is_empty() {
        return decisions.clone();
    }
    let kept: Vec<RelationEvent> = decisions
        .events()
        .iter()
        .filter(|e| {
            !lapsed.contains(e.edge())
                && !lapsed_scoped.contains(&(
                    e.edge().clone(),
                    e.a_idea().map(|r| r.id.clone()),
                    e.b_idea().map(|r| r.id.clone()),
                ))
        })
        .cloned()
        .collect();
    Decisions::fold(&kept)
}

/// Gives no text: the first pass of area detection, which only needs the groups.
struct NoTexts;

impl NoteTexts for NoTexts {
    fn text(&self, _: &NoteKey) -> Option<&str> {
        None
    }
}

/// Areas in two passes: the groups first, then their names from the start of each area's best
/// connected notes, so no more than a few notes per area are ever read for naming.
pub(crate) fn areas_of(
    data: &GraphData,
    root: &std::path::Path,
    cfg: &AreaConfig,
) -> delu_graph::Areas {
    let first = detect_areas(data, &NoTexts, cfg);
    if first.areas.is_empty() {
        return first;
    }
    let mut degree: HashMap<NodeId, u32> = HashMap::new();
    for e in data.edges().iter().filter(|e| e.status.is_visible()) {
        for n in [e.from, e.to] {
            *degree.entry(n).or_default() += 1;
        }
    }
    let mut texts: HashMap<NoteKey, String> = HashMap::new();
    for area in &first.areas {
        let mut members = area.members.clone();
        members.sort_by(|a, b| degree.get(b).cmp(&degree.get(a)).then(a.cmp(b)));
        for n in members.into_iter().take(cfg.label_notes) {
            let Some(key) = data.note(n).map(|x| x.key.clone()) else {
                continue;
            };
            if let Some(t) = read_note(root, key.as_str()) {
                let cut = t
                    .char_indices()
                    .nth(cfg.label_chars)
                    .map_or(t.len(), |(i, _)| i);
                texts.insert(key, t.get(..cut).unwrap_or(&t).to_owned());
            }
        }
    }
    detect_areas(data, &texts, cfg)
}

impl BuildJob {
    /// A job over `spec`.
    pub(crate) fn new(spec: BuildSpec) -> Self {
        let keys: Vec<NoteKey> = spec
            .paths
            .iter()
            .filter_map(|p| NoteKey::new(p).ok())
            .collect();
        let resolver = StemResolver::following(keys.iter(), &spec.places);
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
            idea_builder: None,
            index: None,
            decisions,
            areas: None,
            seen: Vec::new(),
            places: Places::default(),
            unreadable: std::collections::HashSet::new(),
            texts: Vec::new(),
            texts_bytes: 0,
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
    #[cfg(test)]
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
                let from = self.cursor;
                for (i, key) in self
                    .keys
                    .get(from..end)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let text = match read_note(&self.spec.root, key.as_str()) {
                        Some(t) => t,
                        None => {
                            self.unreadable.insert(key.clone());
                            String::new()
                        }
                    };
                    let is_source = delu_md::frontmatter_get(&text, "type")
                        .is_some_and(|t| t == "source")
                        || self
                            .spec
                            .cfg
                            .extract
                            .source_folders
                            .iter()
                            .any(|f| key.path().is_within(f));
                    let hash = if self.unreadable.contains(key) {
                        self.spec
                            .previous
                            .get(key)
                            .map_or_else(|| content_hash(&text), |e| e.hash)
                    } else {
                        content_hash(&text)
                    };
                    self.seen.push((
                        key.as_str().to_owned(),
                        delu_md::identity_note_id(&text),
                        hash,
                    ));
                    self.data.add_note(
                        key.clone(),
                        delu_md::title(&text, key.title_hint()),
                        delu_md::word_count(&text),
                        hash,
                        is_source,
                    );
                    if self.texts.len() == from + i && self.texts_bytes + text.len() <= TEXT_KEPT {
                        self.texts_bytes += text.len();
                        self.texts.push(text);
                    }
                }
                self.cursor = end;
                if end >= self.keys.len() {
                    // Notes that were renamed or moved are found before their links are read, so a link written
                    // with the old name still finds its note.
                    self.follow_places();
                }
                self.advance_if(end >= self.keys.len(), Stage::Edges);
                self.more(self.cursor, self.keys.len())
            }
            Stage::Edges => {
                let end = (self.cursor + budget).min(self.keys.len());
                let (root, texts) = (&self.spec.root, &mut self.texts);
                let sources: Vec<NoteSource> = self
                    .keys
                    .get(self.cursor..end)
                    .unwrap_or_default()
                    .iter()
                    .zip(self.cursor..)
                    .map(|(k, i)| {
                        let text = match texts.get_mut(i) {
                            Some(kept) => std::mem::take(kept),
                            None => read_note(root, k.as_str()).unwrap_or_default(),
                        };
                        NoteSource::new(k.clone(), text)
                    })
                    .collect();
                let mut parsed = ingest_with_previous(
                    &sources,
                    &self.resolver,
                    &self.spec.cfg.extract,
                    self.spec.now,
                    &mut self.data,
                    &self.spec.previous_ideas,
                );
                for (p, s) in parsed.iter().zip(&sources) {
                    let refs = idea_refs_for(p, &s.text, &self.data);
                    self.spec.previous_ideas.insert(p.key.clone(), refs);
                }
                if let Some(emb) = self.embedder() {
                    if !self.dim_checked {
                        // Vectors from another model (a different size) are not reused.
                        let dim = emb.dim();
                        self.spec.previous.retain(|_, v| v.vector.len() == dim);
                        self.dim_checked = true;
                    }
                    let vectors = embed_notes(&*emb, &parsed, Some(&self.spec.previous));
                    // An unreadable note keeps its previous vectors: embedding its
                    // empty stand-in would needlessly churn its similar edges.
                    let vectors: Vec<EmbeddedNote> = vectors
                        .into_iter()
                        .map(|v| {
                            if self.unreadable.contains(&v.key)
                                && let Some(old) = self.spec.previous.get(&v.key)
                            {
                                old.clone()
                            } else {
                                v
                            }
                        })
                        .collect();
                    self.fresh += vectors
                        .iter()
                        .filter(|v| {
                            self.spec
                                .previous
                                .get(&v.key)
                                .is_none_or(|old| old.hash != v.hash)
                        })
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
                    let wants = self.spec.similar
                        && !self.embedded.is_empty()
                        && self.embedded.len() == self.parsed.len();
                    self.advance_if(
                        true,
                        if wants {
                            Stage::Neighbours
                        } else {
                            Stage::Link
                        },
                    );
                }
                self.more(self.cursor, self.keys.len())
            }
            Stage::Neighbours => {
                if self.builder.is_none() {
                    let dim = self.embedder().map_or(0, |e| e.dim());
                    let notes: Vec<(NodeId, EmbeddedNote)> = self
                        .parsed
                        .iter()
                        .map(|p| p.node)
                        .zip(self.embedded.iter().cloned())
                        .collect();
                    self.builder = Some(SimilarityBuilder::new(
                        notes,
                        dim,
                        self.spec.cfg.similar.clone(),
                    ));
                }
                let progress = self.builder.as_mut().map(|b| b.step(budget));
                match progress {
                    Some(SimilarProgress::More { done, total }) => Step::More { done, total },
                    _ => {
                        // The similarity index is finished here (not in Link) so the
                        // idea-similar step can be sliced in this stage too (review B2):
                        // bounded rows per step, on web and native alike.
                        if self.index.is_none()
                            && let Some(builder) = self.builder.take()
                        {
                            self.apply_live_decisions();
                            let decisions = &self.decisions;
                            let data = &self.data;
                            let dismissed = |a: NodeId, b: NodeId| {
                                let key =
                                    |n: NodeId| data.note(n).map(|x| x.key.as_str().to_owned());
                                match (key(a), key(b)) {
                                    (Some(ka), Some(kb)) => {
                                        let id = EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, "");
                                        decisions
                                            .get(&id)
                                            .is_some_and(|d| d.status == Status::Dismissed)
                                    }
                                    _ => false,
                                }
                            };
                            self.index = Some(builder.finish_skipping(&dismissed));
                        }
                        if self.idea_builder.is_none()
                            && let Some(index) = &self.index
                            && !self.embedded.is_empty()
                        {
                            self.idea_builder = Some(delu_graph::IdeaSimilarityBuilder::new(
                                &self.data,
                                &self.embedded,
                                index,
                                &self.spec.cfg.similar,
                                std::mem::take(&mut self.spec.previous_idea_r),
                            ));
                        }
                        match self.idea_builder.as_mut().map(|b| b.step(budget)) {
                            Some(delu_graph::Progress::More { done, total }) => {
                                Step::More { done, total }
                            }
                            _ => {
                                self.advance_if(true, Stage::Link);
                                Step::More { done: 1, total: 1 }
                            }
                        }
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

    /// Where the notes are now: the notes renamed or moved since the last build (told by the sidebar, or found by their
    /// `id` or text), and the links' resolver that follows them.
    fn follow_places(&mut self) {
        let notes: Vec<PlaceNote<'_>> = self
            .seen
            .iter()
            .map(|(path, id, hash)| PlaceNote {
                path,
                id: id.as_deref(),
                hash: *hash,
            })
            .collect();
        let mut involved: Vec<&str> = Vec::new();
        for d in self.spec.decisions.iter() {
            involved.extend([d.a.as_str(), d.b.as_str()]);
            involved.extend(d.written.iter().map(|w| w.note.as_str()));
        }
        involved.extend(self.spec.annotation_keys.values().map(NoteKey::as_str));
        let places = self.spec.places.reconcile(&notes, involved);
        self.resolver = StemResolver::following(self.keys.iter(), &places);
        self.places = places;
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
    /// The decisions that still apply: a proposal or dismissal made from text that has changed lapses.
    fn apply_live_decisions(&mut self) {
        let hashes: HashMap<NoteKey, u64> = self
            .data
            .note_nodes()
            .map(|(_, n)| (n.key.clone(), n.content_hash))
            .collect();
        self.decisions = live_decisions(&self.spec.decisions, &|k| hashes.get(k).copied(), &|id| {
            self.data
                .idea_id(id)
                .and_then(|n| self.data.idea(n))
                .map(|i| i.hash)
        });
    }

    /// Same questions, tensions, similar edges and decisions, in the order `build_graph` has them.
    fn link(&mut self) {
        let now = self.spec.now;
        if self.spec.same_question
            && let Some(emb) = self.embedder()
        {
            add_same_question_edges(
                &mut self.data,
                &*emb,
                &self.parsed,
                &self.spec.cfg.question,
                now,
            );
        }
        // Notes renamed or moved since the decisions were made were followed (by id, else by text) when the notes
        // were read, so a rename keeps every relation, confirmed, dismissed or proposed, and the reader's tensions.
        let places = &self.places;
        self.spec.decisions = std::mem::take(&mut self.spec.decisions).follow(places);
        for k in self.spec.annotation_keys.values_mut() {
            if let Ok(now) = NoteKey::new(places.resolve(k.as_str())) {
                *k = now;
            }
        }
        // Tensions come from the reader's contradiction annotations; only those notes' text is read.
        if !self.spec.annotations.is_empty() {
            let wanted: HashSet<&NoteKey> = self.spec.annotation_keys.values().collect();
            let sources: Vec<NoteSource> = wanted
                .into_iter()
                .filter_map(|k| {
                    read_note(&self.spec.root, k.as_str()).map(|t| NoteSource::new(k.clone(), t))
                })
                .collect();
            let keys = &self.spec.annotation_keys;
            let key_of = |id: &NoteId| keys.get(id.as_str()).cloned();
            add_tensions(
                &mut self.data,
                &self.spec.annotations,
                &key_of,
                &TextIndex::new(&sources),
            );
        }
        self.apply_live_decisions();
        if self.index.is_none()
            && let Some(builder) = self.builder.take()
        {
            // Fallback only (the Neighbours stage normally finishes the builder):
            // finish it here so the index exists for the edges below.
            let decisions = &self.decisions;
            let data = &self.data;
            let dismissed = |a: NodeId, b: NodeId| {
                let key = |n: NodeId| data.note(n).map(|x| x.key.as_str().to_owned());
                match (key(a), key(b)) {
                    (Some(ka), Some(kb)) => {
                        let id = EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, "");
                        decisions
                            .get(&id)
                            .is_some_and(|d| d.status == Status::Dismissed)
                    }
                    _ => false,
                }
            };
            self.index = Some(builder.finish_skipping(&dismissed));
        }
        if let Some(index) = &self.index {
            let by_node: HashMap<NodeId, u64> = self
                .data
                .note_nodes()
                .map(|(id, n)| (id, n.content_hash))
                .collect();
            index.add_edges(&mut self.data, now, &|a, b| {
                basis(
                    by_node.get(&a).copied().unwrap_or(0),
                    by_node.get(&b).copied().unwrap_or(0),
                )
            });
        }
        if let Some(ib) = self.idea_builder.take() {
            let root = self.spec.root.clone();
            self.spec.previous_idea_r = ib.r_by_idea();
            ib.finish(&mut self.data, &|k| read_note(&root, k.as_str()), now);
        }
        // last: these notes have no text, so nothing above compares them
        add_outside_links(&mut self.data, &self.spec.outside, now);
        self.decisions.apply(&mut self.data);
    }

    fn areas(&self) -> delu_graph::Areas {
        areas_of(&self.data, &self.spec.root, &self.spec.cfg.areas)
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
            vectors_changed,
            places: std::mem::take(&mut self.places),
            places_from: std::mem::take(&mut self.spec.places),
            idea_refs: std::mem::take(&mut self.spec.previous_ideas),
            idea_r: std::mem::take(&mut self.spec.previous_idea_r),
        }
    }
}

/// Most notes one update handles; more changed at once is a full build.
pub(crate) const MAX_UPDATE_NOTES: usize = 32;

/// What an update reads. Owned, so a job can move to another thread.
pub(crate) struct UpdateSpec {
    /// The library folder.
    pub(crate) root: PathBuf,
    /// The notes that changed (and that a decision touched), relative to `root`.
    pub(crate) paths: Vec<String>,
    /// Extraction, similarity, question and area settings.
    pub(crate) cfg: BuildConfig,
    /// Find similar notes.
    pub(crate) similar: bool,
    /// Detect same questions.
    pub(crate) same_question: bool,
    /// The embedder.
    pub(crate) embedder: Option<Arc<dyn Embedder>>,
    /// The decision log, folded.
    pub(crate) decisions: Decisions,
    /// The notes the reader's contradiction annotations are about.
    pub(crate) annotation_notes: HashSet<NoteKey>,
    /// Where notes have moved: the names their links may still use.
    pub(crate) places: Places,
    /// Links to and from notes of other main folders: the same as at the last full build.
    pub(crate) outside: Vec<OutsideLink>,
    /// Previous idea refs per note (slice 2), cloned from the retained map; refreshed for
    /// the edited notes and handed back in `Updated`.
    pub(crate) previous_ideas: HashMap<NoteKey, Vec<IdeaRef>>,
    pub(crate) previous_idea_r: HashMap<delu_graph::IdeaId, f32>,
    /// Edge changes since the areas were last found.
    pub(crate) churn: usize,
    /// Now, Unix ms, for new edges.
    pub(crate) now: i64,
}

/// An update: the installed engine and vectors, moved into a job, and what changed.
pub(crate) struct UpdateJob {
    spec: UpdateSpec,
    engine: PetGraphEngine,
    embedded: HashMap<NoteKey, EmbeddedNote>,
}

/// A finished update.
pub(crate) struct Updated {
    /// The engine, changed in place.
    pub(crate) engine: PetGraphEngine,
    /// The vectors, with the edited notes' replaced.
    pub(crate) embedded: HashMap<NoteKey, EmbeddedNote>,
    /// Notes whose text changed.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the update tests assert how many notes changed"
        )
    )]
    pub(crate) edited: usize,
    /// Edge changes since the areas were found (0 when this update found them again).
    pub(crate) churn: usize,
    /// True if the areas were found again (Leiden and the hubs).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the update tests assert whether areas were found again"
        )
    )]
    pub(crate) areas_refreshed: bool,
    /// True if a vector changed, so the cache is due a write.
    pub(crate) vectors_changed: bool,
    /// Idea refs per note after this update (edited notes refreshed).
    pub(crate) idea_refs: HashMap<NoteKey, Vec<IdeaRef>>,
    pub(crate) idea_r: HashMap<delu_graph::IdeaId, f32>,
}

/// How an update ended.
pub(crate) enum UpdateOutcome {
    /// Done.
    Done(Box<Updated>),
    /// This change needs a full build (a new note, a question, a tension, too many notes). Nothing
    /// was changed; the engine and the vectors come back.
    Full {
        engine: Box<PetGraphEngine>,
        embedded: HashMap<NoteKey, EmbeddedNote>,
        /// The previous idea refs, handed back so the caller need not clone the map to
        /// fall back (the common path moves it into the job and back).
        idea_refs: HashMap<NoteKey, Vec<IdeaRef>>,
        idea_r: HashMap<delu_graph::IdeaId, f32>,
        #[cfg_attr(
            not(test),
            expect(
                dead_code,
                reason = "test-only: the update tests assert why a full build was chosen"
            )
        )]
        why: &'static str,
    },
}

/// The edges a note's own text makes: what a fresh read of the note would write again.
fn owned_by(e: &Edge, edited: &HashSet<NodeId>) -> bool {
    match (e.origin, e.ty) {
        (Origin::Authored, ty) if ty.is_directed() => edited.contains(&e.from),
        (Origin::Authored | Origin::Reader, _) => {
            edited.contains(&e.from) || edited.contains(&e.to)
        }
        _ => false,
    }
}

/// The change in edges after which the areas are found again: one in a hundred, and at least eight.
pub(crate) fn churn_limit(edges: usize) -> usize {
    (edges / 100).max(8)
}

/// A dismissed similar pair never takes one of a note's edge slots.
fn dismissed_in<'a>(
    decisions: &'a Decisions,
    data: &'a GraphData,
) -> impl Fn(NodeId, NodeId) -> bool + 'a {
    move |a, b| {
        let key = |n: NodeId| data.note(n).map(|x| x.key.as_str().to_owned());
        match (key(a), key(b)) {
            (Some(ka), Some(kb)) => {
                let id = EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, "");
                decisions
                    .get(&id)
                    .is_some_and(|d| d.status == Status::Dismissed)
            }
            _ => false,
        }
    }
}

impl UpdateJob {
    /// An update of `engine` by `spec`.
    pub(crate) fn new(
        spec: UpdateSpec,
        engine: PetGraphEngine,
        embedded: HashMap<NoteKey, EmbeddedNote>,
    ) -> Self {
        Self {
            spec,
            engine,
            embedded,
        }
    }

    /// Reads the changed notes, replaces what they made, and finds only the similar rows they touch.
    /// The graph equals a full build's, but for tags nothing uses now and the areas, which are found
    /// again only when enough edges changed (and their hub labels follow a renamed hub at once).
    pub(crate) fn run(self) -> UpdateOutcome {
        let Self {
            mut spec,
            engine,
            mut embedded,
        } = self;
        let full = |engine: PetGraphEngine, embedded, why| UpdateOutcome::Full {
            engine: Box::new(engine),
            embedded,
            idea_refs: spec.previous_ideas.clone(),
            idea_r: spec.previous_idea_r.clone(),
            why,
        };
        if spec.paths.len() > MAX_UPDATE_NOTES {
            return full(engine, embedded, "many notes changed");
        }
        let keys: Vec<NoteKey> = engine
            .data()
            .note_nodes()
            .map(|(_, n)| n.key.clone())
            .filter(|k| !k.is_outside())
            .collect();
        let resolver = StemResolver::following(keys.iter(), &spec.places);
        let emb = if spec.similar || spec.same_question {
            spec.embedder.clone().filter(|e| e.available())
        } else {
            None
        };
        let replace_similar = spec.similar && emb.is_some();
        if replace_similar
            && engine
                .similarity()
                .is_none_or(delu_graph::SimilarityIndex::needs_refit)
        {
            return full(engine, embedded, "the similar index needs a fresh fit");
        }
        // 1. What changed, and whether the pieces that cannot be patched are involved.
        let mut edits: Vec<(NoteKey, NodeId, String)> = Vec::new();
        for path in &spec.paths {
            let Ok(key) = NoteKey::new(path) else {
                continue;
            };
            let Some(node) = engine.data().note_id(&key) else {
                return full(engine, embedded, "a new note");
            };
            let (Some(text), Some(old)) = (read_note(&spec.root, path), engine.data().note(node))
            else {
                return full(engine, embedded, "a note cannot be read");
            };
            if content_hash(&text) == old.content_hash {
                continue;
            }
            let is_source = delu_md::frontmatter_get(&text, "type").is_some_and(|t| t == "source")
                || spec
                    .cfg
                    .extract
                    .source_folders
                    .iter()
                    .any(|f| key.path().is_within(f));
            if is_source != old.is_source || spec.annotation_notes.contains(&key) {
                return full(engine, embedded, "a source or a contradiction is involved");
            }
            edits.push((key, node, text));
        }
        let sources: Vec<NoteSource> = edits
            .iter()
            .map(|(k, _, t)| NoteSource::new(k.clone(), t.clone()))
            .collect();
        let mut refreshed_ideas: Vec<(NodeId, Vec<delu_graph::IdeaNode>)> = Vec::new();
        let mut refreshed_idea_r: HashMap<delu_graph::IdeaId, f32> = HashMap::new();
        let mut refreshed_refs: HashMap<NoteKey, Vec<IdeaRef>> = HashMap::new();
        let vectors = if edits.is_empty() {
            Vec::new()
        } else {
            let mut scratch = GraphData::default();
            let parsed = ingest_with_previous(
                &sources,
                &resolver,
                &spec.cfg.extract,
                spec.now,
                &mut scratch,
                &spec.previous_ideas,
            );
            for ((key, real_node, text), p) in edits.iter().zip(&parsed) {
                let payloads: Vec<delu_graph::IdeaNode> = scratch
                    .ideas_of(p.node)
                    .map(|(_, i)| {
                        let mut c = i.clone();
                        c.note = *real_node;
                        c
                    })
                    .collect();
                refreshed_ideas.push((*real_node, payloads));
                refreshed_refs.insert(key.clone(), idea_refs_for(p, text, &scratch));
            }
            if spec.same_question && emb.is_some() {
                let asks = parsed.iter().any(|p| !p.questions.is_empty());
                let had: HashSet<NodeId> = engine
                    .data()
                    .edges()
                    .iter()
                    .filter(|e| e.ty == EdgeType::SameQuestion)
                    .flat_map(|e| [e.from, e.to])
                    .collect();
                if asks || edits.iter().any(|(_, n, _)| had.contains(n)) {
                    return full(engine, embedded, "a question is involved");
                }
            }
            match &emb {
                Some(e) if spec.similar => embed_notes(&**e, &parsed, None),
                _ => Vec::new(),
            }
        };
        // 2. Patch the graph.
        let mut parts = engine.into_parts();
        let edited: HashSet<NodeId> = edits.iter().map(|(_, n, _)| *n).collect();
        let authored = |data: &GraphData| -> HashSet<EdgeId> {
            data.edges()
                .iter()
                .filter(|e| e.origin == Origin::Authored && owned_by(e, &edited))
                .map(|e| e.id.clone())
                .collect()
        };
        let before = authored(&parts.data);
        let mut counterparts: HashSet<NoteKey> = HashSet::new();
        for e in parts.data.edges() {
            if e.origin == Origin::Authored && !e.ty.is_directed() && owned_by(e, &edited) {
                for n in [e.from, e.to].into_iter().filter(|n| !edited.contains(n)) {
                    counterparts.extend(parts.data.note(n).map(|x| x.key.clone()));
                }
            }
        }
        let old_at: HashMap<EdgeId, i64> = if replace_similar {
            parts
                .data
                .edges()
                .iter()
                .filter(|e| e.ty == EdgeType::SimilarTo)
                .map(|e| (e.id.clone(), e.at))
                .collect()
        } else {
            HashMap::new()
        };
        for ((_, node, text), key) in edits.iter().zip(edits.iter().map(|e| &e.0)) {
            let is_source = delu_md::frontmatter_get(text, "type").is_some_and(|t| t == "source")
                || spec
                    .cfg
                    .extract
                    .source_folders
                    .iter()
                    .any(|f| key.path().is_within(f));
            parts.data.update_note(
                *node,
                delu_md::title(text, key.title_hint()),
                delu_md::word_count(text),
                content_hash(text),
                is_source,
            );
            if let Some((_, payloads)) = refreshed_ideas.iter().find(|(n, _)| n == node) {
                parts.data.replace_note_ideas(*node, payloads.clone());
            }
        }
        // Idea-similar pairs between two unedited notes survive: the refresh below
        // recomputes only pairs touching an edited idea (review M3), so dropping
        // them here would lose edges a full build keeps.
        let edited_slots: HashSet<NodeId> = edited
            .iter()
            .flat_map(|n| parts.data.idea_slot_ids(*n))
            .collect();
        let untouched_idea_pairs: HashSet<(NodeId, NodeId)> = parts
            .data
            .edges()
            .iter()
            .filter(|e| {
                e.ty == EdgeType::SimilarTo
                    && e.origin == Origin::Computed
                    && parts.data.idea(e.from).is_some()
                    && parts.data.idea(e.to).is_some()
                    && !edited_slots.contains(&e.from)
                    && !edited_slots.contains(&e.to)
            })
            .map(|e| (e.from, e.to))
            .collect();
        parts.data.retain_edges(|e| {
            !(owned_by(e, &edited)
                || (replace_similar
                    && e.ty == EdgeType::SimilarTo
                    && e.origin == Origin::Computed
                    && !untouched_idea_pairs.contains(&(e.from, e.to))))
        });
        let mut again = sources;
        // Authored idea edges of edited notes go too: their idea ids may have changed
        // with the edit, and the re-ingest below remakes them (a full build has no stale
        // copies). Surplus tombstone slots are included, so nothing points at them.
        let edited_ideas: HashSet<NodeId> = edited
            .iter()
            .flat_map(|n| parts.data.idea_slot_ids(*n))
            .collect();
        if !edited_ideas.is_empty() {
            parts.data.retain_edges(|e| {
                !(e.origin == Origin::Authored
                    && (edited_ideas.contains(&e.from) || edited_ideas.contains(&e.to)))
            });
        }
        again.extend(counterparts.iter().filter_map(|k| {
            read_note(&spec.root, k.as_str()).map(|t| NoteSource::new(k.clone(), t))
        }));
        if !again.is_empty() {
            let _ = ingest_with_previous(
                &again,
                &resolver,
                &spec.cfg.extract,
                spec.now,
                &mut parts.data,
                &spec.previous_ideas,
            );
        }
        let after = authored(&parts.data);
        let mut churn = before.symmetric_difference(&after).count();
        let hashes: HashMap<NoteKey, u64> = parts
            .data
            .note_nodes()
            .map(|(_, n)| (n.key.clone(), n.content_hash))
            .collect();
        parts.decisions = live_decisions(&spec.decisions, &|k| hashes.get(k).copied(), &|id| {
            parts
                .data
                .idea_id(id)
                .and_then(|n| parts.data.idea(n))
                .map(|i| i.hash)
        });
        for ((_, _, _), v) in edits.iter().zip(&vectors) {
            embedded.insert(v.key.clone(), v.clone());
        }
        if replace_similar && let Some(index) = parts.similarity.as_mut() {
            let changes: Vec<(NodeId, EmbeddedNote)> = edits
                .iter()
                .map(|e| e.1)
                .zip(vectors.iter().cloned())
                .collect();
            let stats = index.update(changes, &dismissed_in(&parts.decisions, &parts.data));
            churn += stats.added + stats.removed;
            let by_node: HashMap<NodeId, u64> = parts
                .data
                .note_nodes()
                .map(|(id, n)| (id, n.content_hash))
                .collect();
            index.add_edges(&mut parts.data, spec.now, &|a, b| {
                basis(
                    by_node.get(&a).copied().unwrap_or(0),
                    by_node.get(&b).copied().unwrap_or(0),
                )
            });
            let mut emb_slice: Vec<EmbeddedNote> = Vec::new();
            for v in &vectors {
                emb_slice.push(v.clone());
            }
            for n in &edited {
                for (nb, _) in index.neighbours(*n) {
                    if let Some(note) = parts.data.note(nb)
                        && let Some(e) = embedded.get(&note.key)
                        && !emb_slice.iter().any(|x| x.key == e.key)
                    {
                        emb_slice.push(e.clone());
                    }
                }
            }
            // Second hop: the neighbours' neighbours, so each first-hop note's gated
            // candidate set (and thus its hubness r) is complete — the update then
            // decides touching pairs exactly as a full build does (review M3).
            let first_hop: Vec<NoteKey> = emb_slice.iter().map(|e| e.key.clone()).collect();
            for key in &first_hop {
                let Some(node) = parts.data.note_id(key) else {
                    continue;
                };
                for (nb, _) in index.neighbours(node) {
                    if let Some(note) = parts.data.note(nb)
                        && let Some(e) = embedded.get(&note.key)
                        && !emb_slice.iter().any(|x| x.key == e.key)
                    {
                        emb_slice.push(e.clone());
                    }
                }
            }
            let root = spec.root.clone();
            // Only pairs touching an edited note are recomputed (review M3): pairs
            // between two unedited neighbours keep the edges a full build left them,
            // so an update cannot invent pairs a full build would reject.
            let edited_idxs: Vec<usize> = (0..vectors.len()).collect();
            // The slice above carries each touched note's whole gated set (second
            // hop), so r is recomputed exactly as a full build computes it; no
            // stored r is needed here.
            let builder = delu_graph::IdeaSimilarityBuilder::new(
                &parts.data,
                &emb_slice,
                index,
                &spec.cfg.similar,
                HashMap::new(),
            )
            .only_pairs_touching(&edited_idxs);
            let mut builder = builder;
            while builder.step(256) != delu_graph::Progress::Done {}
            refreshed_idea_r = builder.r_by_idea();
            builder.finish(&mut parts.data, &|k| read_note(&root, k.as_str()), spec.now);
            for (id, at) in old_at {
                if let Some(e) = parts.data.edge_mut(&id) {
                    e.at = at;
                }
            }
        }
        parts.decisions.apply(&mut parts.data);
        // 3. Areas: found again only when enough edges changed.
        let total_churn = spec.churn + churn;
        // an edited note's edges were made again from its text, which leaves these out
        add_outside_links(&mut parts.data, &spec.outside, spec.now);
        let due = total_churn > churn_limit(parts.data.edge_count());
        if due {
            parts.areas = areas_of(&parts.data, &spec.root, &spec.cfg.areas);
        } else {
            for area in &mut parts.areas.areas {
                if edited.contains(&area.hub)
                    && let Some(n) = parts.data.note(area.hub)
                {
                    area.label.clone_from(&n.title);
                }
            }
        }
        UpdateOutcome::Done(Box::new(Updated {
            engine: PetGraphEngine::from_parts(parts),
            embedded,
            edited: edits.len(),
            churn: if due { 0 } else { total_churn },
            areas_refreshed: due,
            vectors_changed: !vectors.is_empty(),
            idea_refs: {
                let mut all = std::mem::take(&mut spec.previous_ideas);
                all.extend(refreshed_refs);
                all
            },
            idea_r: {
                let mut all = std::mem::take(&mut spec.previous_idea_r);
                all.extend(refreshed_idea_r);
                all
            },
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use delu_graph::GraphEngine;

    pub(crate) fn temp(name: &str) -> PathBuf {
        delu_doc::test_dir::test_dir(&format!("delu-graph-{name}"))
    }

    pub(crate) fn spec_for(
        root: &std::path::Path,
        embedder: Option<Arc<dyn Embedder>>,
    ) -> BuildSpec {
        BuildSpec {
            root: root.to_path_buf(),
            paths: super::super::library::list_notes(root),
            cfg: BuildConfig::default(),
            similar: true,
            same_question: true,
            embedder,
            decisions: Decisions::default(),
            places: Places::default(),
            annotations: Vec::new(),
            annotation_keys: HashMap::new(),
            outside: Vec::new(),
            previous: HashMap::new(),
            previous_ideas: HashMap::new(),
            previous_idea_r: HashMap::new(),
            now: 1,
        }
    }

    fn update_spec(
        root: &std::path::Path,
        paths: &[&str],
        emb: Option<Arc<dyn Embedder>>,
        churn: usize,
    ) -> UpdateSpec {
        let s = spec_for(root, emb.clone());
        UpdateSpec {
            places: Places::default(),
            outside: Vec::new(),
            root: root.to_path_buf(),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            cfg: s.cfg,
            similar: true,
            same_question: true,
            embedder: emb,
            decisions: Decisions::default(),
            annotation_notes: HashSet::new(),
            previous_ideas: HashMap::new(),
            previous_idea_r: HashMap::new(),
            churn,
            now: 2,
        }
    }

    /// Every edge as (type, from label, to label, status), sorted; similar edges left out (they depend on the fit).
    fn shape(b: &PetGraphEngine) -> Vec<(String, String, String, String)> {
        let d = b.data();
        let label = |n: NodeId| d.node(n).map(|x| x.label().to_owned()).unwrap_or_default();
        let mut v: Vec<_> = d
            .edges()
            .iter()
            .filter(|e| e.ty != EdgeType::SimilarTo)
            .map(|e| {
                (
                    e.ty.as_str().to_owned(),
                    label(e.from),
                    label(e.to),
                    format!("{:?}", e.status),
                )
            })
            .collect();
        v.sort();
        v
    }

    fn library(n: usize) -> (PathBuf, Arc<dyn Embedder>) {
        let dir = temp("update");
        for i in 0..n {
            let next = (i + 1) % n;
            std::fs::write(
                dir.join(format!("N{i}.md")),
                format!("# N{i}\n\nNote {i} is about parking permits and housing costs in town {}. See [[N{next}]] #t{}\n", i % 4, i % 3),
            )
            .unwrap();
        }
        (dir, Arc::new(delu_embed::HashingEmbedder::new(64)))
    }

    /// A person's own `id:` lines (any shape) are not Delupad identity:
    /// the same library with and without them builds the same graph.
    #[test]
    fn a_persons_own_id_lines_do_not_change_the_graph() {
        let (dir_a, emb) = library(4);
        let dir_b = temp("own-id");
        for i in 0..4 {
            let next = (i + 1) % 4;
            std::fs::write(
                dir_b.join(format!("N{i}.md")),
                format!("---\nid: person-{i}-202401011200\n---\n# N{i}\n\nNote {i} is about parking permits and housing costs in town {}. See [[N{next}]] #t{}\n", i % 4, i % 3),
            )
            .unwrap();
        }
        let labels = |b: &Built| {
            let d = b.engine.data();
            let mut v: Vec<String> = d.nodes().iter().map(|n| n.label().to_owned()).collect();
            v.sort();
            v
        };
        let (ga, gb) = (built(&dir_a, &emb), built(&dir_b, &emb));
        assert_eq!(labels(&ga), labels(&gb));
        assert_eq!(shape(&ga.engine), shape(&gb.engine));
    }

    fn built(dir: &std::path::Path, emb: &Arc<dyn Embedder>) -> Built {
        BuildJob::new(spec_for(dir, Some(emb.clone()))).run()
    }

    fn vectors(b: &Built) -> HashMap<NoteKey, EmbeddedNote> {
        b.embedded
            .iter()
            .map(|e| (e.key.clone(), e.clone()))
            .collect()
    }

    #[test]
    fn delu_an_update_after_an_edit_gives_the_links_a_full_build_gives() {
        let (dir, emb) = library(40);
        let first = built(&dir, &emb);
        let vecs = vectors(&first);
        // N5 drops its link to N6 and links N20 and a new tag; N9 gets a title of its own.
        std::fs::write(
            dir.join("N5.md"),
            "# N5\n\nNote 5 now talks about bike lanes. See [[N20]] #cycling\n",
        )
        .unwrap();
        std::fs::write(dir.join("N9.md"), "# Nine\n\nNote 9 is about parking permits and housing costs in town 1. See [[N10]] #t0\n").unwrap();
        let mut uspec = update_spec(&dir, &["N5.md", "N9.md", "N7.md"], Some(emb.clone()), 0);
        // The retained hubness r a real GraphCore carries from the first build (M3).
        uspec.previous_idea_r = first.idea_r.clone();
        let out = UpdateJob::new(uspec, first.engine, vecs).run();
        let UpdateOutcome::Done(done) = out else {
            panic!("expected an update")
        };
        assert_eq!(done.edited, 2, "N7 did not change");
        let full = built(&dir, &emb);
        assert_eq!(shape(&done.engine), shape(&full.engine));
        let title = |e: &PetGraphEngine| {
            let k = NoteKey::new("N9.md").unwrap();
            e.data()
                .note_id(&k)
                .and_then(|n| e.data().note(n))
                .map(|n| (n.title.clone(), n.content_hash))
        };
        assert_eq!(title(&done.engine), title(&full.engine));
        assert_eq!(done.embedded.len(), 40);
        assert!(done.vectors_changed);
        let sim = done.engine.similarity().map(|s| s.pairs().len());
        let d = done.engine.data();
        let sim_edges = d
            .edges()
            .iter()
            .filter(|e| {
                e.ty == EdgeType::SimilarTo && d.note(e.from).is_some() && d.note(e.to).is_some()
            })
            .count();
        assert_eq!(
            sim,
            Some(sim_edges),
            "the note similar edges are the index's"
        );
        // M3 (review round 2): the update invents no idea-similar pairs — pairs it
        // recomputes touch an edited note (its gated set is complete in the slice,
        // so r and mutual-best match a full build), and pairs between two unedited
        // notes keep the edges the last full build left. A pair that only emerges
        // when the global centring shifts appears at the next full build, exactly
        // as with the note index's stored centring.
        let idea_sim = |e: &PetGraphEngine| -> std::collections::HashSet<String> {
            let d = e.data();
            d.edges()
                .iter()
                .filter(|e| {
                    e.ty == EdgeType::SimilarTo
                        && d.idea(e.from).is_some()
                        && d.idea(e.to).is_some()
                })
                .map(|e| e.id.to_string())
                .collect()
        };
        assert!(idea_sim(&done.engine).is_subset(&idea_sim(&full.engine)));
    }

    #[test]
    fn delu_an_update_that_changes_nothing_or_needs_a_full_build_says_so() {
        let (dir, emb) = library(20);
        let first = built(&dir, &emb);
        let vecs = vectors(&first);
        let same = UpdateJob::new(
            update_spec(&dir, &["N1.md"], Some(emb.clone()), 0),
            first.engine,
            vecs.clone(),
        )
        .run();
        let UpdateOutcome::Done(same) = same else {
            panic!("an unchanged note is still an update")
        };
        assert_eq!((same.edited, same.vectors_changed), (0, false));
        // A new note, and a note that asks a question: both need the full build, and nothing is lost.
        std::fs::write(dir.join("Fresh.md"), "# Fresh\n").unwrap();
        let out = UpdateJob::new(
            update_spec(&dir, &["Fresh.md"], Some(emb.clone()), 0),
            same.engine,
            vecs.clone(),
        )
        .run();
        let UpdateOutcome::Full {
            engine,
            embedded,
            why,
            ..
        } = out
        else {
            panic!("a new note is a full build")
        };
        assert_eq!(
            (why, embedded.len(), engine.data().note_count()),
            ("a new note", 20, 20)
        );
        std::fs::write(
            dir.join("N2.md"),
            "# N2\n\nWho actually pays for the kerb when parking is free?\n",
        )
        .unwrap();
        let out = UpdateJob::new(
            update_spec(&dir, &["N2.md"], Some(emb.clone()), 0),
            *engine,
            embedded,
        )
        .run();
        assert!(matches!(
            out,
            UpdateOutcome::Full {
                why: "a question is involved",
                ..
            }
        ));
    }

    #[test]
    fn delu_the_areas_are_found_again_only_when_enough_edges_changed() {
        let (dir, emb) = library(40);
        let first = built(&dir, &emb);
        let vecs = vectors(&first);
        assert!(
            !first.engine.area_set().areas.is_empty(),
            "the library has areas"
        );
        std::fs::write(dir.join("N3.md"), "# Renamed\n\nNote 3 is about parking permits and housing costs in town 3. See [[N8]] #t0\n").unwrap();
        let small = UpdateJob::new(
            update_spec(&dir, &["N3.md"], Some(emb.clone()), 0),
            first.engine,
            vecs.clone(),
        )
        .run();
        let UpdateOutcome::Done(small) = small else {
            panic!("update")
        };
        assert!(
            !small.areas_refreshed
                && small.churn > 0
                && small.churn <= churn_limit(small.engine.data().edge_count()),
            "churn {}",
            small.churn
        );
        std::fs::write(dir.join("N3.md"), "# Renamed again\n\nNote 3 is about parking permits and housing costs in town 3. See [[N4]] #t0\n").unwrap();
        let over = UpdateJob::new(
            update_spec(&dir, &["N3.md"], Some(emb.clone()), 10_000),
            small.engine,
            small.embedded,
        )
        .run();
        let UpdateOutcome::Done(over) = over else {
            panic!("update")
        };
        assert!(over.areas_refreshed && over.churn == 0);
    }

    #[test]
    fn delu_a_renamed_hub_renames_its_area_without_finding_the_areas_again() {
        let (dir, emb) = library(40);
        let first = built(&dir, &emb);
        let vecs = vectors(&first);
        let hub = first
            .engine
            .area_set()
            .areas
            .first()
            .map(|a| a.hub)
            .expect("an area");
        let hub_key = first
            .engine
            .data()
            .note(hub)
            .map(|n| n.key.as_str().to_owned())
            .unwrap();
        let text = std::fs::read_to_string(dir.join(&hub_key)).unwrap();
        std::fs::write(dir.join(&hub_key), text.replacen('#', "# Hub ", 1)).unwrap();
        let out = UpdateJob::new(
            update_spec(&dir, &[hub_key.as_str()], Some(emb), 0),
            first.engine,
            vecs,
        )
        .run();
        let UpdateOutcome::Done(done) = out else {
            panic!("update")
        };
        assert!(!done.areas_refreshed);
        assert!(
            done.engine
                .area_set()
                .areas
                .iter()
                .any(|a| a.hub == hub && a.label.starts_with("Hub "))
        );
    }

    // A job is Send, so native can run it on the background executor: the build fails if not.
    const _: () = {
        const fn is_send<T: Send>() {}
        is_send::<BuildJob>();
        is_send::<Built>();
    };

    #[test]
    fn delu_sliced_steps_give_the_same_graph_as_one_call() {
        let dir = temp("slices");
        std::fs::write(dir.join("Essay.md"), "# Essay\n\nSee [[Shoup]] #parking\n\nParking mandates are a hidden tax on every renter.\n").unwrap();
        std::fs::write(
            dir.join("Shoup.md"),
            "# Shoup\n\nFree parking is paid for by everyone, drivers or not.\n",
        )
        .unwrap();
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
        assert!(
            steps > 4,
            "one note per step takes several steps, took {steps}"
        );
        assert_eq!(whole.engine.stats(), sliced.engine.stats());
        assert_eq!(whole.engine.stats().notes, 2);
        assert!(
            whole
                .engine
                .stats()
                .edges
                .get(&EdgeType::LinksTo)
                .copied()
                .unwrap_or(0)
                >= 1
        );
    }

    /// A library whose text fits is read once: its links are found in what was read for the titles.
    #[test]
    fn a_small_library_is_read_once() {
        let dir = temp("read-once");
        std::fs::write(dir.join("a.md"), "# A\n\nSee [[b]].\n").unwrap();
        std::fs::write(dir.join("b.md"), "# B\n\nWords.\n").unwrap();
        let mut job = BuildJob::new(spec_for(&dir, None));
        while job.stage == Stage::Nodes {
            job.step(1);
        }
        std::fs::remove_file(dir.join("a.md")).unwrap();
        let built = job.run();
        assert_eq!(built.engine.stats().edges.get(&EdgeType::LinksTo), Some(&1));
    }

    /// QA 31: a note renamed (or moved) and renamed back kept its text, but its confirmed and dismissed
    /// relations were keyed by the old path and were lost.
    #[test]
    fn delu_a_rename_and_a_move_carry_confirmed_and_dismissed_relations() {
        use delu_graph::{Actor, RelationEvent, Wrote};
        let dir = temp("rename");
        std::fs::create_dir_all(dir.join("Essays")).unwrap();
        let write = |p: &str, t: &str| std::fs::write(dir.join(p), t).unwrap();
        write(
            "Essays/Talent.md",
            // With the line Confirm wrote: the log's event below is its record.
            "---\nid: t1\nsupports: \"[[Edwards]]\"\n---\n# Talent\n\nTalent is a rumour. See [[Edwards]].\n",
        );
        write(
            "Edwards.md",
            "---\nid: e1\n---\n# Edwards\n\nDrawing can be learned.\n",
        );
        write(
            "Other.md",
            "# Other\n\nSomething else entirely about boats.\n",
        );
        let k = |p: &str| NoteKey::new(p).unwrap();
        let sim = EdgeId::derive(EdgeType::SimilarTo, "Essays/Talent.md", "Other.md", "");
        let sup = EdgeId::derive(EdgeType::Supports, "Essays/Talent.md", "Edwards.md", "");
        let log = vec![
            RelationEvent::Dismissed {
                eid: "e1".into(),
                edge: sim,
                ty: EdgeType::SimilarTo,
                a: k("Essays/Talent.md"),
                b: k("Other.md"),
                a_idea: None,
                b_idea: None,
                basis: String::new(),
                by: Actor::User,
                at: 1,
            },
            RelationEvent::Confirmed {
                eid: "e2".into(),
                edge: sup,
                ty: EdgeType::Supports,
                a: k("Essays/Talent.md"),
                b: k("Edwards.md"),
                a_idea: None,
                b_idea: None,
                wrote: Wrote {
                    note: k("Essays/Talent.md"),
                    key: "supports".into(),
                    target: "Edwards".into(),
                },
                by: Actor::User,
                at: 2,
            },
        ];
        let build = |places: Places| {
            let mut spec = spec_for(&dir, None);
            spec.decisions = Decisions::fold(&log).follow(&places);
            spec.places = places;
            BuildJob::new(spec).run()
        };
        let statuses = |b: &Built, a: &str, c: &str| -> Vec<(EdgeType, Status)> {
            let d = b.engine.data();
            let (Some(x), Some(y)) = (d.note_id(&k(a)), d.note_id(&k(c))) else {
                return vec![];
            };
            d.edges()
                .iter()
                .filter(|e| (e.from == x && e.to == y) || (e.from == y && e.to == x))
                .map(|e| (e.ty, e.status))
                .collect()
        };
        let first = build(Places::default());
        assert!(
            statuses(&first, "Essays/Talent.md", "Edwards.md")
                .contains(&(EdgeType::Supports, Status::Confirmed))
        );
        // Renamed in the sidebar, and moved to another folder.
        std::fs::rename(
            dir.join("Essays/Talent.md"),
            dir.join("Talent, a rumour.md"),
        )
        .unwrap();
        let second = build(first.places.clone());
        assert!(
            statuses(&second, "Talent, a rumour.md", "Edwards.md")
                .contains(&(EdgeType::Supports, Status::Confirmed)),
            "the confirmed relation follows the note: {:?}",
            statuses(&second, "Talent, a rumour.md", "Edwards.md")
        );
        // The links in the note's own text still count.
        assert!(
            statuses(&second, "Talent, a rumour.md", "Edwards.md")
                .iter()
                .any(|(t, _)| *t == EdgeType::LinksTo)
        );
        // Back again: every relation is where it was, and the decisions on disk were never rewritten.
        std::fs::rename(
            dir.join("Talent, a rumour.md"),
            dir.join("Essays/Talent.md"),
        )
        .unwrap();
        let third = build(second.places.clone());
        assert_eq!(
            statuses(&third, "Essays/Talent.md", "Edwards.md"),
            statuses(&first, "Essays/Talent.md", "Edwards.md")
        );
        assert_eq!(third.engine.decisions().iter().count(), 2);
    }

    /// QA 31: the demo's areas laid out and packed: no two circles round an area's notes touch, so every ring can be
    /// seen apart at fit. Skipped where there is no python3 to stage the demo library.
    #[test]
    fn delu_the_demo_areas_are_apart_after_layout() {
        use delu_graph::{GraphEngine, Layout, LayoutConfig};
        let dir = temp("demo");
        let py = std::process::Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../platforms/web/demo_library.py"
            ))
            .arg(&dir)
            .arg("--native")
            .output();
        if !py.is_ok_and(|o| o.status.success()) {
            return;
        }
        let b = BuildJob::new(spec_for(&dir, None)).run();
        let d = b.engine.data();
        let layout_data = delu_graph::layout_data_for(d, &|k| b.engine.area_of(k), &|_| None);
        let n = layout_data.n;
        let area_of = &layout_data.area_of;
        let mut l = Layout::start(&layout_data.input(), LayoutConfig::default());
        l.run(3000);
        l.pack();
        let k = area_of
            .iter()
            .flatten()
            .max()
            .map_or(0, |m| *m as usize + 1);
        assert!(k >= 4, "the demo has areas: {k}");
        let circles: Vec<([f32; 2], f32)> = (0..k as u32)
            .map(|a| {
                let m: Vec<[f32; 2]> = (0..n)
                    .filter(|i| area_of[*i] == Some(a))
                    .map(|i| l.positions()[i])
                    .collect();
                let c = [
                    m.iter().map(|p| p[0]).sum::<f32>() / m.len() as f32,
                    m.iter().map(|p| p[1]).sum::<f32>() / m.len() as f32,
                ];
                let r = m
                    .iter()
                    .map(|p| (p[0] - c[0]).hypot(p[1] - c[1]))
                    .fold(0., f32::max);
                (c, r)
            })
            .collect();
        for a in 0..k {
            for c in a + 1..k {
                let gap = (circles[a].0[0] - circles[c].0[0])
                    .hypot(circles[a].0[1] - circles[c].0[1])
                    - circles[a].1
                    - circles[c].1;
                assert!(gap > 0., "areas {a} and {c} touch (gap {gap})");
            }
        }
    }

    /// A live-passage dismissal (passage basis) survives the lapse pass a build
    /// runs, while a whole-note dismissal made from hashes that no longer match
    /// still lapses (A10-01).
    #[test]
    fn a_passage_dismissal_is_not_lapsed_by_a_build() {
        use delu_graph::Actor;
        let k = |p: &str| NoteKey::new(p).unwrap();
        let (a, b) = (k("A.md"), k("B.md"));
        let edge = EdgeId::derive(EdgeType::SimilarTo, a.as_str(), b.as_str(), "");
        let dismissed = |eid: &str, basis: String| RelationEvent::Dismissed {
            eid: eid.into(),
            edge: edge.clone(),
            ty: EdgeType::SimilarTo,
            a: a.clone(),
            b: b.clone(),
            a_idea: None,
            b_idea: None,
            basis,
            by: Actor::User,
            at: 1,
        };
        // Whole-note hashes now are 111/222; the passage basis was made from other hashes.
        let hash_of = |key: &NoteKey| match key.as_str() {
            "A.md" => Some(111),
            _ => Some(222),
        };
        let passage = Decisions::fold(&[dismissed("e1", passage_basis(999, 888))]);
        let kept = live_decisions(&passage, &hash_of, &|_| None);
        assert_eq!(kept.events().len(), 1, "the passage dismissal stands");
        assert_eq!(
            kept.get(&edge).map(|d| d.status),
            None,
            "and it dismisses no line between the two notes"
        );
        // Beside one about the two notes, made from text that is gone: that one still lapses.
        let both = Decisions::fold(&[
            dismissed("e0", basis(999, 888)),
            dismissed("e1", passage_basis(999, 888)),
        ]);
        let kept = live_decisions(&both, &hash_of, &|_| None);
        assert_eq!(kept.get(&edge).map(|d| d.status), None);
        let whole = Decisions::fold(&[dismissed("e2", basis(999, 888))]);
        let lapsed = live_decisions(&whole, &hash_of, &|_| None);
        assert_eq!(
            lapsed.get(&edge).map(|d| d.status),
            None,
            "a stale whole-note dismissal lapses as before"
        );
        // Half-scoped (one ref, note basis): lapses by the note basis like any
        // note-level dismissal, and stands while it matches (review S5-1).
        let half = RelationEvent::Dismissed {
            eid: "e3".into(),
            edge: edge.clone(),
            ty: EdgeType::SimilarTo,
            a: a.clone(),
            b: b.clone(),
            a_idea: Some(delu_graph::IdeaRef {
                note: a.clone(),
                id: delu_graph::IdeaId::derive(&a, 5, 0),
                hash: 5,
                anchor: delu_annot::Anchor {
                    exact: String::new(),
                    prefix: String::new(),
                    suffix: String::new(),
                    start: 0,
                    end: 0,
                    block_hash: None,
                },
                heading: String::new(),
            }),
            b_idea: None,
            basis: basis(999, 888),
            by: Actor::User,
            at: 1,
        };
        let lapsed_half = live_decisions(
            &Decisions::fold(std::slice::from_ref(&half)),
            &hash_of,
            &|_| None,
        );
        assert_eq!(
            lapsed_half
                .get_scoped(&edge, Some(&delu_graph::IdeaId::derive(&a, 5, 0)), None)
                .map(|d| d.status),
            None,
            "a stale half-scoped dismissal lapses by the note basis"
        );
        let mut fresh_half = half.clone();
        if let delu_graph::RelationEvent::Dismissed { basis: b2, .. } = &mut fresh_half {
            *b2 = basis(111, 222);
        }
        let kept_half = live_decisions(&Decisions::fold(&[fresh_half]), &hash_of, &|_| None);
        assert_eq!(
            kept_half
                .get_scoped(&edge, Some(&delu_graph::IdeaId::derive(&a, 5, 0)), None)
                .map(|d| d.status),
            Some(Status::Dismissed),
            "a current half-scoped dismissal stands"
        );
    }
}
