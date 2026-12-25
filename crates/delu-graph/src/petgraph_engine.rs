//! The default engine: the typed graph in memory on petgraph's `StableGraph`.

use crate::engine::{
    AreaView, Capabilities, Direction, EdgeView, Endpoint, GraphEngine, GraphStats, HistoryEntry,
    HistoryQuery, Hop, NeighbourQuery, NoteView, Path, PathQuery, PathStep, QuoteView, SimilarHit,
    Tension, TensionQuery,
};
use crate::{
    Areas, Card, Decisions, Edge, EdgeId, EdgeType, Evidence, Find, GraphData, GraphError,
    NodeData, NodeId, NoteKey, NoteTexts, Origin, RelationEvent, SimilarPassage, SimilarityIndex,
    Status, Weight, passage_evidence, shared_keywords,
};
use delu_embed::Embedder;
use petgraph::algo::astar;
use petgraph::stable_graph::{NodeIndex, StableUnGraph};
use petgraph::visit::{EdgeFiltered, EdgeRef};
use std::collections::{BTreeMap, HashSet};

/// Longest quote taken from a passage, in characters.
pub(crate) const PASSAGE_CHARS: usize = 240;

/// The parts of a [`PetGraphEngine`], for changing a graph in place.
#[derive(Debug, Clone, Default)]
pub struct EngineParts {
    /// The nodes and edges.
    pub data: GraphData,
    /// The decision log, folded.
    pub decisions: Decisions,
    /// The areas.
    pub areas: Areas,
    /// The similarity index, if there is one.
    pub similarity: Option<SimilarityIndex>,
}

/// The typed idea graph held in memory, with petgraph for traversal and ranking.
///
/// ```
/// use delu_graph::{EdgeId, EdgeType, GraphData, GraphEngine, NeighbourQuery, NoteKey, Origin, PetGraphEngine};
///
/// let mut g = GraphData::default();
/// let a = g.add_note(NoteKey::new("a.md")?, "A", 5, 1, false);
/// let b = g.add_note(NoteKey::new("b.md")?, "B", 5, 2, false);
/// let id = EdgeId::derive(EdgeType::LinksTo, "a.md", "b.md", "");
/// g.add_edge(delu_graph::Edge::new(EdgeType::LinksTo, a, b, Origin::Authored, id));
/// let engine = PetGraphEngine::new(g);
/// let hops = engine.neighbours(&NeighbourQuery::new(NoteKey::new("b.md")?))?;
/// assert_eq!(hops.len(), 1);
/// assert_eq!(hops[0].edge.label, "linked");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone)]
pub struct PetGraphEngine {
    data: GraphData,
    graph: StableUnGraph<(), u32>,
    decisions: Decisions,
    areas: Areas,
    similarity: Option<SimilarityIndex>,
    degree: Vec<u32>,
}

impl PetGraphEngine {
    /// Indexes `data`.
    #[must_use]
    pub fn new(data: GraphData) -> Self {
        let mut engine = Self {
            data,
            graph: StableUnGraph::default(),
            decisions: Decisions::default(),
            areas: Areas::default(),
            similarity: None,
            degree: Vec::new(),
        };
        engine.reindex();
        engine
    }

    /// Notes renamed or moved (old path, new path): the notes keep their edges, areas and similar rows and
    /// carry their new path from now on. Returns the moves that were of notes the graph has.
    pub fn rename_notes(&mut self, moves: &[(NoteKey, NoteKey)]) -> Vec<(NoteKey, NoteKey)> {
        moves
            .iter()
            .filter(|(old, new)| self.data.rename_note(old, new))
            .cloned()
            .collect()
    }

    /// Takes the engine apart, to change the graph in place and put it back with
    /// [`from_parts`](Self::from_parts) (one re-index, no copy of the data).
    #[must_use]
    pub fn into_parts(self) -> EngineParts {
        EngineParts {
            data: self.data,
            decisions: self.decisions,
            areas: self.areas,
            similarity: self.similarity,
        }
    }

    /// Indexes the parts of an engine that was taken apart. The decisions are applied to the data.
    #[must_use]
    pub fn from_parts(parts: EngineParts) -> Self {
        let EngineParts {
            data,
            decisions,
            areas,
            similarity,
        } = parts;
        let mut engine = Self {
            data,
            graph: StableUnGraph::default(),
            decisions,
            areas,
            similarity,
            degree: Vec::new(),
        };
        engine.decisions.apply(&mut engine.data);
        engine.reindex();
        engine
    }

    /// Adds the decision log, applying it to the graph.
    #[must_use]
    pub fn with_decisions(mut self, decisions: Decisions) -> Self {
        decisions.apply(&mut self.data);
        self.decisions = decisions;
        self.reindex();
        self
    }

    /// Adds the areas.
    #[must_use]
    pub fn with_areas(mut self, areas: Areas) -> Self {
        self.areas = areas;
        self
    }

    /// Adds the similarity index (for passage pairs).
    #[must_use]
    pub fn with_similarity(mut self, index: SimilarityIndex) -> Self {
        self.similarity = Some(index);
        self
    }

    /// The graph data.
    #[must_use]
    pub fn data(&self) -> &GraphData {
        &self.data
    }

    /// The decisions.
    #[must_use]
    pub fn decisions(&self) -> &Decisions {
        &self.decisions
    }

    /// The areas.
    #[must_use]
    pub fn area_set(&self) -> &Areas {
        &self.areas
    }

    /// The similarity index, if one was added.
    #[must_use]
    pub fn similarity(&self) -> Option<&SimilarityIndex> {
        self.similarity.as_ref()
    }

    /// Takes out the edges `keep` refuses. The decision log stays whole, so nothing is forgotten:
    /// a graph built from it again has them back, and so does
    /// [`apply_event`](Self::apply_event), which applies the whole log.
    ///
    /// ```
    /// use delu_graph::{Decisions, GraphData, PetGraphEngine};
    ///
    /// let mut engine = PetGraphEngine::new(GraphData::default()).with_decisions(Decisions::default());
    /// engine.retain_edges(|edge| edge.weight.get() > 0.5);
    /// assert_eq!(engine.data().edge_count(), 0);
    /// ```
    pub fn retain_edges(&mut self, keep: impl Fn(&Edge) -> bool) {
        if self.data.retain_edges(keep) > 0 {
            self.reindex();
        }
    }

    /// Gives each edge named the status with it: an edge out of `Live`, `Confirmed` and
    /// `Proposed` is neither drawn nor listed. Unknown ids are left alone.
    pub fn set_statuses(&mut self, statuses: &[(EdgeId, Status)]) {
        let mut changed = false;
        for (id, status) in statuses {
            if let Some(e) = self.data.edge_mut(id)
                && e.status != *status
            {
                e.status = *status;
                changed = true;
            }
        }
        if changed {
            self.reindex();
        }
    }

    /// Drops the similarity index, and with it every answer about alike passages.
    pub fn drop_similarity(&mut self) {
        self.similarity = None;
    }

    /// Takes one more decision into account: folds it into the log and updates the edges.
    pub fn apply_event(&mut self, event: RelationEvent) {
        self.decisions.apply_event(event);
        self.decisions.apply(&mut self.data);
        self.reindex();
    }

    fn reindex(&mut self) {
        let mut graph: StableUnGraph<(), u32> =
            StableUnGraph::with_capacity(self.data.node_count(), self.data.edge_count());
        for _ in self.data.nodes() {
            graph.add_node(());
        }
        let mut degree = vec![0_u32; self.data.node_count()];
        for (i, e) in self.data.edges().iter().enumerate() {
            graph.add_edge(
                NodeIndex::new(e.from.index()),
                NodeIndex::new(e.to.index()),
                u32::try_from(i).unwrap_or(u32::MAX),
            );
            // Note degree counts note-level edges only: an idea-touching edge must not
            // inflate its note end's degree (review M4).
            let note_level = !matches!(
                self.data.node(e.from).map(|n| &n.data),
                Some(NodeData::Idea(_))
            ) && !matches!(
                self.data.node(e.to).map(|n| &n.data),
                Some(NodeData::Idea(_))
            );
            if e.status.is_visible() && note_level {
                for n in [e.from, e.to] {
                    if let Some(d) = degree.get_mut(n.index()) {
                        *d += 1;
                    }
                }
            }
        }
        self.graph = graph;
        self.degree = degree;
    }

    fn note_node(&self, key: &NoteKey) -> Result<NodeId, GraphError> {
        self.data
            .note_id(key)
            .ok_or_else(|| GraphError::UnknownNote(key.to_string()))
    }

    /// True when either end of `e` is an idea node (note-level counts exclude these).
    fn touches_idea(&self, e: &crate::Edge) -> bool {
        matches!(
            self.data.node(e.from).map(|n| &n.data),
            Some(NodeData::Idea(_))
        ) || matches!(
            self.data.node(e.to).map(|n| &n.data),
            Some(NodeData::Idea(_))
        )
    }

    fn endpoint(&self, n: NodeId) -> Endpoint {
        match self.data.node(n).map(|x| &x.data) {
            Some(NodeData::Note(note)) => Endpoint::Note {
                path: note.key.clone(),
                title: note.title.clone(),
            },
            Some(NodeData::Tag(name)) => Endpoint::Tag { name: name.clone() },
            Some(NodeData::Source(s)) => Endpoint::Source {
                key: s.key.clone(),
                source_kind: s.kind,
            },
            Some(NodeData::Idea(idea)) => match self.data.note(idea.note) {
                Some(parent) => Endpoint::Idea {
                    path: parent.key.clone(),
                    title: parent.title.clone(),
                    id: idea.id.clone(),
                    label: String::new(),
                    bytes: idea.bytes.clone(),
                },
                None => Endpoint::Tag {
                    name: String::new(),
                },
            },
            _ => Endpoint::Tag {
                name: String::new(),
            },
        }
    }

    fn quote(ev: &Evidence) -> QuoteView {
        QuoteView {
            note: ev.note.clone(),
            block: ev.block,
            exact: ev.anchor.exact.clone(),
            cut: ev.cut,
        }
    }

    /// The tensions of `cards` ([`crate::tension_cards`]), newest first: one entry a card,
    /// with the two passages of its find when it has one, and none otherwise. A person's
    /// own "Disagrees" quotes nothing.
    #[must_use]
    pub fn tensions_of_cards(&self, cards: &[Card]) -> Vec<Tension> {
        let mut out: Vec<Tension> = cards
            .iter()
            .filter_map(|card| self.tension_of(card))
            .collect();
        out.sort_by(|a, b| {
            b.edge
                .at
                .cmp(&a.edge.at)
                .then_with(|| a.edge.id.cmp(&b.edge.id))
        });
        out
    }

    fn tension_of(&self, card: &Card) -> Option<Tension> {
        let find = card.find();
        let (a, b) = find.map_or_else(|| (card.open(), card.other()), Find::notes);
        let (na, nb) = (self.data.note_id(a)?, self.data.note_id(b)?);
        let quotes: Vec<QuoteView> = find
            .map(Find::passages)
            .filter(|p| p.len() == 2 && p.iter().all(|ev| !ev.quote().is_empty()))
            .map_or_else(Vec::new, |p| p.iter().map(Self::quote).collect());
        let keywords = match quotes.as_slice() {
            [x, y] => shared_keywords(&x.exact, &y.exact, 4),
            _ => Vec::new(),
        };
        let area = |n: NodeId| self.areas.of_note.get(&n).copied();
        Some(Tension {
            areas: area(na).zip(area(nb)),
            keywords,
            edge: EdgeView {
                id: find.map_or_else(
                    || EdgeId::derive(EdgeType::PullsAgainst, a.as_str(), b.as_str(), ""),
                    |f| f.edge().clone(),
                ),
                ty: EdgeType::PullsAgainst,
                label: EdgeType::PullsAgainst.label().to_owned(),
                from: self.endpoint(na),
                to: self.endpoint(nb),
                origin: if find.is_some() {
                    Origin::Reader
                } else {
                    Origin::Authored
                },
                status: Status::Live,
                weight: find.map_or(1.0, |f| f.confidence().weight().get()),
                quotes,
                reason: card.question().map(|r| r.as_str().to_owned()),
                model: find.and_then(Find::model).map(str::to_owned),
                at: find.map_or(0, Find::at),
                key: None,
            },
        })
    }

    fn view(&self, e: &Edge) -> EdgeView {
        EdgeView {
            id: e.id.clone(),
            ty: e.ty,
            label: e.ty.label().to_owned(),
            from: self.endpoint(e.from),
            to: self.endpoint(e.to),
            origin: e.origin,
            status: e.status,
            weight: e.weight.get(),
            quotes: e.evidence.iter().map(Self::quote).collect(),
            reason: e.reason.as_ref().map(|r| r.as_str().to_owned()),
            model: e.model.clone(),
            at: e.at,
            key: e.stated.first().map(|s| s.key.clone()),
        }
    }

    /// The status of an edge at a past time, `None` if it did not exist yet.
    fn status_at(&self, e: &Edge, as_of: Option<i64>) -> Option<Status> {
        let Some(t) = as_of else {
            return Some(e.status);
        };
        match self.decisions.get(&e.id) {
            Some(d) => d
                .status_as_of(t)
                .or_else(|| d.proposal.is_none().then_some(Status::Live)),
            None => (e.origin != Origin::Reader || e.at <= t).then_some(e.status),
        }
    }

    fn passes(&self, e: &Edge, as_of: Option<i64>, include_dismissed: bool) -> bool {
        match self.status_at(e, as_of) {
            Some(s) => {
                s.is_visible()
                    || (include_dismissed && matches!(s, Status::Dismissed | Status::Stale))
            }
            None => false,
        }
    }

    fn edge_at(&self, idx: u32) -> Option<&Edge> {
        self.data.edges().get(idx as usize)
    }

    fn type_order(ty: EdgeType) -> usize {
        EdgeType::ALL
            .iter()
            .position(|t| *t == ty)
            .unwrap_or(usize::MAX)
    }
}

impl GraphEngine for PetGraphEngine {
    fn name(&self) -> &'static str {
        "petgraph"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            cypher: false,
            as_of: true,
        }
    }

    fn idea_range_check(
        &self,
        note: &NoteKey,
        start: usize,
        end: usize,
        text: &str,
    ) -> crate::IdeaCheck {
        let Some(note_node) = self.data.note_id(note) else {
            return crate::IdeaCheck::NoIdeas;
        };
        let ideas: Vec<(NodeId, &crate::IdeaNode)> = self.data.ideas_of(note_node).collect();
        if ideas.is_empty() {
            return crate::IdeaCheck::NoIdeas;
        }
        let char_of = |byte: usize| text.get(..byte).map_or(0, |t| t.chars().count());
        for (_, idea) in &ideas {
            let heading = if idea.heading_block == u32::MAX {
                String::new()
            } else {
                delu_md::parse(text)
                    .blocks()
                    .get(idea.heading_block as usize)
                    .map_or_else(String::new, |b| b.text.clone())
            };
            let (cs, ce) = (
                char_of(idea.bytes.start as usize),
                char_of(idea.bytes.end as usize),
            );
            if cs <= start && end <= ce {
                return crate::IdeaCheck::Inside(crate::idea_ref(
                    note,
                    idea.id.clone(),
                    &crate::IdeaDraft {
                        block: 0,
                        bytes: idea.bytes.start as usize..idea.bytes.end as usize,
                        text: String::new(),
                        hash: idea.hash,
                        heading_block: idea.heading_block,
                        list_item: idea.list_item,
                        occurrence: 0,
                    },
                    text,
                    &heading,
                ));
            }
        }
        crate::IdeaCheck::Outside
    }

    fn idea_decision(
        &self,
        edge: &EdgeId,
        a: Option<&crate::IdeaId>,
        b: Option<&crate::IdeaId>,
    ) -> Option<crate::Decision> {
        self.decisions.get_scoped(edge, a, b).cloned()
    }

    fn stats(&self) -> GraphStats {
        let mut edges: BTreeMap<EdgeType, usize> = BTreeMap::new();
        let mut proposed = 0;
        for e in self.data.edges() {
            if e.status.is_visible() && !self.touches_idea(e) {
                *edges.entry(e.ty).or_insert(0) += 1;
            }
            proposed += usize::from(e.status == Status::Proposed);
        }
        let mut tags = 0;
        let mut sources = 0;
        for n in self.data.nodes() {
            match n.data {
                NodeData::Tag(_) => tags += 1,
                NodeData::Source(_) => sources += 1,
                _ => {}
            }
        }
        // Counted in place: `loose_notes` clones every loose key to build its list.
        let loose = self
            .data
            .note_nodes()
            .filter(|(id, _)| self.degree.get(id.index()).copied().unwrap_or(0) == 0)
            .count();
        GraphStats {
            notes: self.data.note_count(),
            ideas: self.data.idea_count(),
            tags,
            sources,
            edges,
            areas: self.areas.areas.len(),
            loose,
            proposed,
        }
    }

    fn note(&self, key: &NoteKey) -> Option<NoteView> {
        let id = self.data.note_id(key)?;
        let n = self.data.note(id)?;
        let degree = self.degree.get(id.index()).copied().unwrap_or(0) as usize;
        Some(NoteView {
            path: key.clone(),
            title: n.title.clone(),
            words: n.words,
            area: self.areas.of_note.get(&id).copied(),
            degree,
            loose: degree == 0,
            is_source: n.is_source,
            ideas: self
                .data
                .ideas_of(id)
                .filter(|(_, i)| !i.bytes.is_empty())
                .count(),
        })
    }

    fn edge(&self, id: &EdgeId) -> Option<EdgeView> {
        self.data.edge(id).map(|e| self.view(e))
    }

    fn evidence(&self, id: &EdgeId, texts: &dyn NoteTexts) -> Vec<QuoteView> {
        let Some(edge) = self.data.edge(id) else {
            return Vec::new();
        };
        if !edge.evidence.is_empty() {
            return edge.evidence.iter().map(Self::quote).collect();
        }
        if edge.ty != EdgeType::SimilarTo {
            return Vec::new();
        }
        let (Some(sim), Some(from), Some(to)) = (
            &self.similarity,
            self.data.note(edge.from),
            self.data.note(edge.to),
        ) else {
            return Vec::new();
        };
        let Some(pair) = sim.passage_pair(edge.from, edge.to) else {
            return Vec::new();
        };
        let mine = passage_evidence(
            &from.key,
            texts.text(&from.key).unwrap_or(""),
            &pair.a_bytes,
            pair.a_block,
            PASSAGE_CHARS,
        );
        let theirs = passage_evidence(
            &to.key,
            texts.text(&to.key).unwrap_or(""),
            &pair.b_bytes,
            pair.b_block,
            PASSAGE_CHARS,
        );
        match (mine, theirs) {
            (Some(a), Some(b)) => vec![Self::quote(&a), Self::quote(&b)],
            _ => Vec::new(),
        }
    }

    fn neighbours(&self, q: &NeighbourQuery) -> Result<Vec<Hop>, GraphError> {
        let start = self.note_node(&q.note)?;
        let depth = q.depth.clamp(1, 4);
        let mut visited: HashSet<NodeId> = HashSet::from([start]);
        let mut frontier = vec![start];
        // Lightweight first: (depth, other node, edge index). The full Hop (endpoint
        // strings, edge view with quotes) is built only for the hops the limit keeps,
        // so a depth-3 walk in a dense vault does not clone the whole neighbourhood.
        let mut found: Vec<(u8, NodeId, u32)> = Vec::new();
        for d in 1..=depth {
            let mut next = Vec::new();
            for &n in &frontier {
                for er in self.graph.edges(NodeIndex::new(n.index())) {
                    let Some(e) = self.edge_at(*er.weight()) else {
                        continue;
                    };
                    if (!q.types.is_empty() && !q.types.contains(&e.ty))
                        || !self.passes(e, q.as_of, q.include_dismissed)
                    {
                        continue;
                    }
                    let directed = e.ty.is_directed();
                    let ok = match q.direction {
                        Direction::Both => true,
                        Direction::Out => !directed || e.from == n,
                        Direction::In => !directed || e.to == n,
                    };
                    let Some(other) = e.other(n).filter(|_| ok) else {
                        continue;
                    };
                    let first = visited.insert(other);
                    if d == 1 || first {
                        found.push((d, other, *er.weight()));
                    }
                    if first && self.data.note(other).is_some() {
                        next.push(other);
                    }
                }
            }
            frontier = next;
        }
        let key = |ix: u32| self.edge_at(ix);
        found.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| {
                    key(a.2)
                        .map(|e| Self::type_order(e.ty))
                        .cmp(&key(b.2).map(|e| Self::type_order(e.ty)))
                })
                .then_with(|| {
                    key(b.2)
                        .map_or(Weight::ZERO, |e| e.weight)
                        .cmp(&key(a.2).map_or(Weight::ZERO, |e| e.weight))
                })
                .then_with(|| {
                    key(a.2)
                        .map_or("", |e| e.id.as_str())
                        .cmp(key(b.2).map_or("", |e| e.id.as_str()))
                })
        });
        found.truncate(q.limit);
        let hops = found
            .into_iter()
            .filter_map(|(depth, other, ix)| {
                self.edge_at(ix).map(|e| Hop {
                    depth,
                    other: self.endpoint(other),
                    edge: self.view(e),
                })
            })
            .collect();
        Ok(hops)
    }

    fn shared(
        &self,
        key: &NoteKey,
        ty: EdgeType,
    ) -> Result<Vec<(NoteKey, Vec<Endpoint>)>, GraphError> {
        let start = self.note_node(key)?;
        let mut mine: Vec<NodeId> = Vec::new();
        for er in self.graph.edges(NodeIndex::new(start.index())) {
            if let Some(e) = self.edge_at(*er.weight())
                && e.ty == ty
                && e.status.is_visible()
                && e.from == start
            {
                mine.push(e.to);
            }
        }
        let mut found: BTreeMap<NoteKey, Vec<Endpoint>> = BTreeMap::new();
        for hub in mine {
            for er in self.graph.edges(NodeIndex::new(hub.index())) {
                let Some(e) = self.edge_at(*er.weight()) else {
                    continue;
                };
                if e.ty != ty || !e.status.is_visible() || e.to != hub || e.from == start {
                    continue;
                }
                if let Some(n) = self.data.note(e.from) {
                    found
                        .entry(n.key.clone())
                        .or_default()
                        .push(self.endpoint(hub));
                }
            }
        }
        Ok(found.into_iter().collect())
    }

    fn path(&self, q: &PathQuery) -> Result<Option<Path>, GraphError> {
        let from = self.note_node(&q.from)?;
        let to = self.note_node(&q.to)?;
        if from == to {
            return Ok(Some(Path {
                steps: Vec::new(),
                cost: 0.0,
            }));
        }
        let avoid: HashSet<NodeIndex> = q
            .avoid
            .iter()
            .filter_map(|k| self.data.note_id(k))
            .filter(|n| *n != from && *n != to)
            .map(|n| NodeIndex::new(n.index()))
            .collect();
        let allowed = |e: &Edge| {
            let type_ok = if q.types.is_empty() {
                e.ty != EdgeType::Tagged
            } else {
                q.types.contains(&e.ty)
            };
            let direct =
                q.skip_direct && ((e.from == from && e.to == to) || (e.from == to && e.to == from));
            type_ok && !direct && self.passes(e, q.as_of, false)
        };
        let cost = |e: &Edge| 1.0 / e.weight.get().max(0.05);
        let filtered = EdgeFiltered::from_fn(&self.graph, |er| {
            !avoid.contains(&er.source())
                && !avoid.contains(&er.target())
                && self.edge_at(*er.weight()).is_some_and(allowed)
        });
        let goal = NodeIndex::new(to.index());
        let Some((total, nodes)) = astar(
            &filtered,
            NodeIndex::new(from.index()),
            |n| n == goal,
            |er| self.edge_at(*er.weight()).map_or(f32::MAX, cost),
            |_| 0.0,
        ) else {
            return Ok(None);
        };
        if nodes.len().saturating_sub(1) > usize::from(q.max_hops) {
            return Ok(None);
        }
        let mut steps = Vec::with_capacity(nodes.len().saturating_sub(1));
        for pair in nodes.windows(2) {
            let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let best = self
                .graph
                .edges_connecting(a, b)
                .filter_map(|er| self.edge_at(*er.weight()))
                .filter(|e| allowed(e))
                .min_by(|x, y| cost(x).total_cmp(&cost(y)).then_with(|| x.id.cmp(&y.id)));
            let Some(e) = best else { return Ok(None) };
            steps.push(PathStep {
                from: self.endpoint(NodeId(u32::try_from(a.index()).unwrap_or(u32::MAX))),
                to: self.endpoint(NodeId(u32::try_from(b.index()).unwrap_or(u32::MAX))),
                edge: self.view(e),
            });
        }
        Ok(Some(Path { steps, cost: total }))
    }

    fn similar(
        &self,
        key: &NoteKey,
        limit: usize,
        texts: Option<&dyn NoteTexts>,
    ) -> Result<Vec<SimilarHit>, GraphError> {
        let start = self.note_node(key)?;
        let mut hits: Vec<(f32, SimilarHit)> = Vec::new();
        for er in self.graph.edges(NodeIndex::new(start.index())) {
            let Some(e) = self.edge_at(*er.weight()) else {
                continue;
            };
            if e.ty != EdgeType::SimilarTo || !e.status.is_visible() {
                continue;
            }
            let Some(other) = e.other(start) else {
                continue;
            };
            let Some(n) = self.data.note(other) else {
                continue;
            };
            let mut quotes: Vec<QuoteView> = e.evidence.iter().map(Self::quote).collect();
            if let (Some(sim), Some(texts)) = (&self.similarity, texts)
                && let Some(pp) = sim.passage_pair(start, other)
            {
                let mine = passage_evidence(
                    key,
                    texts.text(key).unwrap_or(""),
                    &pp.a_bytes,
                    pp.a_block,
                    PASSAGE_CHARS,
                );
                let theirs = passage_evidence(
                    &n.key,
                    texts.text(&n.key).unwrap_or(""),
                    &pp.b_bytes,
                    pp.b_block,
                    PASSAGE_CHARS,
                );
                if let (Some(a), Some(b)) = (mine, theirs) {
                    quotes = vec![Self::quote(&a), Self::quote(&b)];
                }
            }
            let score = e.similarity.map_or(e.weight.get(), |s| s.cosine);
            hits.push((
                score,
                SimilarHit {
                    note: n.key.clone(),
                    title: n.title.clone(),
                    score,
                    csls: e.similarity.map(|s| s.csls),
                    quotes,
                },
            ));
        }
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.note.cmp(&b.1.note)));
        Ok(hits.into_iter().take(limit).map(|(_, h)| h).collect())
    }

    fn query_similar_passages(
        &self,
        embedder: &dyn Embedder,
        exclude: &NoteKey,
        text: &str,
        k: usize,
    ) -> Vec<SimilarPassage> {
        self.similarity.as_ref().map_or_else(Vec::new, |sim| {
            sim.query_passages(embedder, exclude, text, k)
        })
    }

    fn tensions(&self, q: &TensionQuery) -> Result<Vec<Tension>, GraphError> {
        let only = match &q.note {
            Some(k) => Some(self.note_node(k)?),
            None => None,
        };
        let mut found: Vec<&Edge> = self
            .data
            .edges()
            .iter()
            .filter(|e| e.ty == EdgeType::PullsAgainst)
            .filter(|e| e.evidence.len() == 2 && e.evidence.iter().all(|ev| !ev.quote().is_empty()))
            .filter(|e| self.passes(e, None, q.include_dismissed))
            .filter(|e| {
                q.include_proposed || !matches!(self.status_at(e, None), Some(Status::Proposed))
            })
            .filter(|e| only.is_none_or(|n| e.from == n || e.to == n))
            .collect();
        found.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        found.truncate(if q.limit == 0 { 50 } else { q.limit });
        Ok(found
            .into_iter()
            .map(|e| {
                let area = |n: NodeId| self.areas.of_note.get(&n).copied();
                let keywords = match e.evidence.as_slice() {
                    [a, b] => shared_keywords(a.quote(), b.quote(), 4),
                    _ => Vec::new(),
                };
                Tension {
                    edge: self.view(e),
                    areas: area(e.from).zip(area(e.to)),
                    keywords,
                }
            })
            .collect())
    }

    fn history(&self, q: &HistoryQuery) -> Result<Vec<HistoryEntry>, GraphError> {
        let mut out = Vec::new();
        let mut state: BTreeMap<EdgeId, bool> = BTreeMap::new();
        for ev in self.decisions.events() {
            if q.as_of.is_some_and(|t| ev.at() > t) {
                continue;
            }
            let (name, ty, a, b, by) = match ev {
                RelationEvent::Proposed { ty, a, b, by, .. } => ("proposed", ty, a, b, Some(*by)),
                RelationEvent::Confirmed { ty, a, b, by, .. } => ("confirmed", ty, a, b, Some(*by)),
                RelationEvent::Dismissed { ty, a, b, by, .. } => ("dismissed", ty, a, b, Some(*by)),
                RelationEvent::Removed { ty, a, b, by, .. } => ("removed", ty, a, b, Some(*by)),
            };
            let has_proposal = *state
                .entry(ev.edge().clone())
                .and_modify(|p| *p |= matches!(ev, RelationEvent::Proposed { .. }))
                .or_insert(matches!(ev, RelationEvent::Proposed { .. }));
            if q.edge.as_ref().is_some_and(|e| e != ev.edge())
                || q.note.as_ref().is_some_and(|n| n != a && n != b)
            {
                continue;
            }
            let status_after = match ev {
                RelationEvent::Proposed { .. } => Status::Proposed,
                RelationEvent::Confirmed { .. } => Status::Confirmed,
                RelationEvent::Dismissed { .. } => Status::Dismissed,
                RelationEvent::Removed { undo: true, .. } if has_proposal => Status::Proposed,
                RelationEvent::Removed { undo: true, .. } => Status::Live,
                _ => Status::Removed,
            };
            out.push(HistoryEntry {
                event: name.to_owned(),
                edge: ev.edge().clone(),
                ty: *ty,
                a: a.clone(),
                b: b.clone(),
                by,
                at: ev.at(),
                status_after,
            });
        }
        Ok(out)
    }

    fn areas(&self) -> Vec<AreaView> {
        self.areas
            .areas
            .iter()
            .filter_map(|a| {
                Some(AreaView {
                    id: a.id,
                    label: a.label.clone(),
                    hub: self.data.note(a.hub)?.key.clone(),
                    keywords: a.keywords.clone(),
                    size: a.members.len(),
                })
            })
            .collect()
    }

    fn area_of(&self, key: &NoteKey) -> Option<crate::AreaId> {
        self.areas.of_note.get(&self.data.note_id(key)?).copied()
    }

    fn loose_notes(&self) -> Vec<NoteKey> {
        self.data
            .note_nodes()
            .filter(|(id, _)| self.degree.get(id.index()).copied().unwrap_or(0) == 0)
            .map(|(_, n)| n.key.clone())
            .collect()
    }
}
