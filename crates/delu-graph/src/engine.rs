//! The engine trait and the plain-data views it returns.
//!
//! [`GraphEngine`] is what the app and the AI tools talk to. The default implementation is
//! [`PetGraphEngine`]; an optional Cypher adapter (feature `relate`) implements the same trait.
//! Every type here is plain data with serde, so the same structs serve the UI and the typed AI
//! tools. None carries text that could be written into a note.

use crate::{
    Actor, AreaId, EdgeId, EdgeType, GraphError, NoteKey, NoteTexts, Origin, SimilarPassage,
    SourceKind, Status,
};
use delu_embed::Embedder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What an engine can do beyond the common queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Capabilities {
    /// Accepts read-only Cypher through [`GraphEngine::cypher`].
    pub cypher: bool,
    /// Answers "as of" a past time.
    pub as_of: bool,
}

/// Which way an edge is followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Direction {
    /// Either way.
    #[default]
    Both,
    /// Only from the note outwards.
    Out,
    /// Only towards the note.
    In,
}

/// One end of an edge, in the user's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Endpoint {
    /// A note.
    Note {
        /// Its path.
        path: NoteKey,
        /// Its title.
        title: String,
    },
    /// A tag.
    Tag {
        /// The name, without `#`.
        name: String,
    },
    /// A cited URL or DOI.
    Source {
        /// The normalised key.
        key: String,
        /// URL or DOI.
        source_kind: SourceKind,
    },
    /// One idea inside a note. `label` is the idea's first words derived from the note
    /// text; engine views leave it empty (the engine holds no note text) and callers
    /// with texts derive it with `idea_label`.
    Idea {
        /// Its note's path.
        path: NoteKey,
        /// Its note's title.
        title: String,
        /// The idea's durable id.
        id: crate::IdeaId,
        /// Derived label; empty in engine views (see above).
        label: String,
        /// Byte range of the idea in its note.
        bytes: std::ops::Range<u32>,
    },
}

impl Endpoint {
    /// The note, if this end is a note.
    #[must_use]
    pub fn note(&self) -> Option<&NoteKey> {
        match self {
            Self::Note { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// A verbatim quote with where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteView {
    /// The note it is in.
    pub note: NoteKey,
    /// The block it is in.
    pub block: u32,
    /// The quoted text, exactly as the note has it.
    pub exact: String,
    /// True when the quote is the capped start of its block (an excerpt).
    #[serde(default)]
    pub cut: bool,
}

/// An edge as the UI and the tools see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeView {
    /// Stable id.
    pub id: EdgeId,
    /// The relation.
    #[serde(rename = "type")]
    pub ty: EdgeType,
    /// The label in the user's vocabulary.
    pub label: String,
    /// The source end.
    pub from: Endpoint,
    /// The target end.
    pub to: Endpoint,
    /// Who made it.
    pub origin: Origin,
    /// Where it stands.
    pub status: Status,
    /// Strength, 0..=1.
    pub weight: f32,
    /// Verbatim quotes that show why.
    pub quotes: Vec<QuoteView>,
    /// The reader's one-line reason or question, display only.
    pub reason: Option<String>,
    /// The model that proposed it.
    pub model: Option<String>,
    /// When it was derived or decided, Unix ms.
    pub at: i64,
    /// For relations you wrote, the frontmatter key.
    pub key: Option<String>,
}

/// One step out from a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hop {
    /// 1 for a direct neighbour.
    pub depth: u8,
    /// The far end.
    pub other: Endpoint,
    /// The edge that reached it.
    pub edge: EdgeView,
}

/// Asks for the neighbours of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeighbourQuery {
    /// The note.
    pub note: NoteKey,
    /// How many steps out, 1 to 4.
    #[serde(default = "one")]
    pub depth: u8,
    /// Only these relations; empty means all.
    #[serde(default)]
    pub types: Vec<EdgeType>,
    /// Which way to follow directed edges.
    #[serde(default)]
    pub direction: Direction,
    /// At most this many hops.
    #[serde(default = "fifty")]
    pub limit: usize,
    /// Also return dismissed and stale edges.
    #[serde(default)]
    pub include_dismissed: bool,
    /// Answer as the graph stood at this time (Unix ms).
    #[serde(default)]
    pub as_of: Option<i64>,
}

fn one() -> u8 {
    1
}
fn fifty() -> usize {
    50
}

impl NeighbourQuery {
    /// Direct neighbours of `note` over every relation.
    #[must_use]
    pub fn new(note: NoteKey) -> Self {
        Self {
            note,
            depth: 1,
            types: Vec::new(),
            direction: Direction::Both,
            limit: 50,
            include_dismissed: false,
            as_of: None,
        }
    }
}

/// Asks for the shortest chain of connections between two notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathQuery {
    /// Start.
    pub from: NoteKey,
    /// End.
    pub to: NoteKey,
    /// Only these relations; empty means everything except tags.
    #[serde(default)]
    pub types: Vec<EdgeType>,
    /// Notes the path must not pass through ("another route").
    #[serde(default)]
    pub avoid: Vec<NoteKey>,
    /// Longest path, in steps.
    #[serde(default = "eight")]
    pub max_hops: u8,
    /// Leave out lines that join the two notes directly, so the path shows what else connects them
    /// (spec 6.11).
    #[serde(default)]
    pub skip_direct: bool,
    /// Answer as the graph stood at this time (Unix ms).
    #[serde(default)]
    pub as_of: Option<i64>,
}

fn eight() -> u8 {
    8
}

impl PathQuery {
    /// A path query with the default relations and hop limit.
    #[must_use]
    pub fn new(from: NoteKey, to: NoteKey) -> Self {
        Self {
            from,
            to,
            types: Vec::new(),
            avoid: Vec::new(),
            max_hops: 8,
            skip_direct: false,
            as_of: None,
        }
    }
}

/// One step of a path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathStep {
    /// Where the step starts.
    pub from: Endpoint,
    /// Where it ends.
    pub to: Endpoint,
    /// The edge it follows.
    pub edge: EdgeView,
}

/// A chain of connections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Path {
    /// The steps, in order.
    pub steps: Vec<PathStep>,
    /// Total cost (each step costs 1 / weight).
    pub cost: f32,
}

/// A note that is similar to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimilarHit {
    /// The note.
    pub note: NoteKey,
    /// Its title.
    pub title: String,
    /// Raw cosine of the two notes.
    pub score: f32,
    /// The hubness-corrected score, when known.
    pub csls: Option<f32>,
    /// The best matching passages, one from each note, when the texts are at hand.
    pub quotes: Vec<QuoteView>,
}

/// Asks for tensions. A tension is a `PullsAgainst` edge with two non-empty passages; named
/// frontmatter relations and unconfirmed proposals are not returned unless asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TensionQuery {
    /// Only tensions that involve this note.
    #[serde(default)]
    pub note: Option<NoteKey>,
    /// Also return dismissed tensions.
    #[serde(default)]
    pub include_dismissed: bool,
    /// Also return unconfirmed proposals. Off by default: they belong in the Proposed queue.
    #[serde(default)]
    pub include_proposed: bool,
    /// At most this many (0 means 50).
    #[serde(default)]
    pub limit: usize,
}

/// Two grounded passages that pull against each other. `areas` and `keywords` come from the
/// passages and the notes' areas; an edge with no two quotes is not a tension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tension {
    /// The edge, with both quotes.
    pub edge: EdgeView,
    /// The areas the two notes are in, when they have them.
    pub areas: Option<(AreaId, AreaId)>,
    /// Words both quotes use, taken from the passages.
    pub keywords: Vec<String>,
}

/// Asks for the decision history of relations.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HistoryQuery {
    /// Only this edge.
    #[serde(default)]
    pub edge: Option<EdgeId>,
    /// Only edges that involve this note.
    #[serde(default)]
    pub note: Option<NoteKey>,
    /// Only events up to this time (Unix ms): what the log said then.
    #[serde(default)]
    pub as_of: Option<i64>,
}

/// One decision in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// `proposed`, `confirmed`, `dismissed` or `removed`.
    pub event: String,
    /// The edge.
    pub edge: EdgeId,
    /// The relation.
    #[serde(rename = "type")]
    pub ty: EdgeType,
    /// First note.
    pub a: NoteKey,
    /// Second note.
    pub b: NoteKey,
    /// Who decided.
    pub by: Option<Actor>,
    /// When, Unix ms.
    pub at: i64,
    /// The status the edge was in after the event.
    pub status_after: Status,
}

/// An area as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaView {
    /// Its number.
    pub id: AreaId,
    /// The hub note's title.
    pub label: String,
    /// The hub note.
    pub hub: NoteKey,
    /// Up to three keywords from the area's own text.
    pub keywords: Vec<String>,
    /// Number of notes.
    pub size: usize,
}

/// A note as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteView {
    /// Its path.
    pub path: NoteKey,
    /// Its title.
    pub title: String,
    /// Words in the note.
    pub words: usize,
    /// Its area.
    pub area: Option<AreaId>,
    /// Number of visible edges.
    pub degree: usize,
    /// True when it has no connection at all.
    pub loose: bool,
    /// True for source notes.
    pub is_source: bool,
    /// Ideas inside the note.
    pub ideas: usize,
}

/// Counts for the status strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphStats {
    /// Notes.
    pub notes: usize,
    /// Idea nodes.
    pub ideas: usize,
    /// Tag nodes.
    pub tags: usize,
    /// Cited URLs and DOIs.
    pub sources: usize,
    /// Visible edges by relation.
    pub edges: BTreeMap<EdgeType, usize>,
    /// Areas.
    pub areas: usize,
    /// Notes with no connection.
    pub loose: usize,
    /// Proposed relations waiting for you.
    pub proposed: usize,
}

/// A cell of a Cypher result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum CypherValue {
    /// Null.
    Null,
    /// True or false.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A float.
    Float(f64),
    /// Text.
    Text(String),
    /// A list.
    List(Vec<CypherValue>),
}

/// The rows a Cypher query returned.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CypherResult {
    /// Column names.
    pub columns: Vec<String>,
    /// Rows.
    pub rows: Vec<Vec<CypherValue>>,
}

/// Where a quote sits relative to a note's ideas, for relation checks (slice 5): a quote
/// proposed as evidence must fall inside one idea's range when the note has ideas.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IdeaCheck {
    /// The note has no ideas (or the engine does not know them): no range rule applies.
    NoIdeas,
    /// The range falls inside this idea.
    Inside(crate::IdeaRef),
    /// The note has ideas, but the range falls outside every one of them.
    Outside,
}
/// What the app and the AI tools ask of the graph. Object safe: hold it as `&dyn GraphEngine`.
///
/// ```
/// use delu_graph::{GraphData, GraphEngine, NeighbourQuery, NoteKey, PetGraphEngine};
///
/// fn count(engine: &dyn GraphEngine, key: &NoteKey) -> usize {
///     engine.neighbours(&NeighbourQuery::new(key.clone())).map_or(0, |h| h.len())
/// }
/// let engine = PetGraphEngine::new(GraphData::default());
/// assert_eq!(count(&engine, &NoteKey::new("a.md")?), 0);
/// assert_eq!(engine.name(), "petgraph");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub trait GraphEngine {
    /// A short name for logs ("petgraph", "relate").
    fn name(&self) -> &'static str;

    /// What this engine can do.
    fn capabilities(&self) -> Capabilities;

    /// Whether the char range `start..end` in `note`'s text falls inside an idea, and
    /// which one. The default (engines without idea nodes) is [`IdeaCheck::NoIdeas`].
    fn idea_range_check(
        &self,
        _note: &NoteKey,
        _start: usize,
        _end: usize,
        _text: &str,
    ) -> IdeaCheck {
        IdeaCheck::NoIdeas
    }

    /// The scoped decision for one idea pair of an edge, when the log has one.
    fn idea_decision(
        &self,
        _edge: &EdgeId,
        _a: Option<&crate::IdeaId>,
        _b: Option<&crate::IdeaId>,
    ) -> Option<crate::Decision> {
        None
    }

    /// Counts.
    fn stats(&self) -> GraphStats;

    /// One note.
    fn note(&self, key: &NoteKey) -> Option<NoteView>;

    /// An edge by id.
    fn edge(&self, id: &EdgeId) -> Option<EdgeView>;

    /// Neighbours, up to `depth` steps out.
    ///
    /// # Errors
    /// [`GraphError::UnknownNote`] if the note is not in the graph.
    fn neighbours(&self, q: &NeighbourQuery) -> Result<Vec<Hop>, GraphError>;

    /// Notes that share a tag or a cited source with `key` (`ty` is `Tagged` or `Cites`), with
    /// the shared hubs: "both cite Shoup".
    ///
    /// # Errors
    /// [`GraphError::UnknownNote`] if the note is not in the graph.
    fn shared(
        &self,
        key: &NoteKey,
        ty: EdgeType,
    ) -> Result<Vec<(NoteKey, Vec<Endpoint>)>, GraphError>;

    /// The cheapest chain of connections between two notes, if there is one.
    ///
    /// # Errors
    /// [`GraphError::UnknownNote`] if either note is not in the graph.
    fn path(&self, q: &PathQuery) -> Result<Option<Path>, GraphError>;

    /// Notes similar by meaning, best first. When `texts` is given, each hit carries the
    /// best matching passage from each note.
    ///
    /// # Errors
    /// [`GraphError::UnknownNote`] if the note is not in the graph.
    fn similar(
        &self,
        key: &NoteKey,
        limit: usize,
        texts: Option<&dyn NoteTexts>,
    ) -> Result<Vec<SimilarHit>, GraphError>;

    /// Passages similar to `text`, best first, at most `k`: pointers (note, block, byte
    /// range, score) over the retained block table, excluding `exclude`'s own rows and
    /// dropping scores below the similarity floor. The default is no hits: engines
    /// without a retained block table (the optional relate adapter) inherit it rather
    /// than breaking. An unavailable or wrong-dimension embedder, or `k == 0`, also
    /// gives no hits.
    fn query_similar_passages(
        &self,
        embedder: &dyn Embedder,
        exclude: &NoteKey,
        text: &str,
        k: usize,
    ) -> Vec<SimilarPassage> {
        let _ = (embedder, exclude, text, k);
        Vec::new()
    }

    /// Tensions, most recent first. Only edges with two grounded passages qualify; unconfirmed
    /// proposals are excluded unless [`TensionQuery::include_proposed`] is set.
    ///
    /// # Errors
    /// [`GraphError::UnknownNote`] if the filter names an unknown note.
    fn tensions(&self, q: &TensionQuery) -> Result<Vec<Tension>, GraphError>;

    /// The passages that show why an edge exists. Derived edges compute them on request; the
    /// default is the stored evidence.
    fn evidence(&self, id: &EdgeId, texts: &dyn NoteTexts) -> Vec<QuoteView> {
        let _ = texts;
        self.edge(id).map_or_else(Vec::new, |e| e.quotes)
    }

    /// The decision log: what you and the reader did to relations, oldest first.
    ///
    /// # Errors
    /// Engines that keep no history return [`GraphError::Unsupported`].
    fn history(&self, q: &HistoryQuery) -> Result<Vec<HistoryEntry>, GraphError>;

    /// The areas, largest first.
    fn areas(&self) -> Vec<AreaView>;

    /// The area a note is in.
    fn area_of(&self, key: &NoteKey) -> Option<AreaId>;

    /// Notes with no connection at all.
    fn loose_notes(&self) -> Vec<NoteKey>;

    /// Runs a read-only Cypher query. Only engines with the `cypher` capability answer it.
    ///
    /// # Errors
    /// [`GraphError::Unsupported`] on engines without Cypher; [`GraphError::Query`] for a
    /// query that does not run.
    fn cypher(&self, query: &str) -> Result<CypherResult, GraphError> {
        let _ = query;
        Err(GraphError::Unsupported("cypher"))
    }
}
