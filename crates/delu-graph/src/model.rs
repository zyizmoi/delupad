//! The typed property graph: nodes, edges and what an edge must say about where it came from.

use crate::{EdgeId, IdeaId, NodeId, NoteKey, Reason, Weight};
use delu_annot::Anchor;
use serde::{Deserialize, Serialize};
use std::fmt;

/// What kind of relation an edge is. The data names are the `snake_case` names of the variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EdgeType {
    /// `[[wikilinks]]` and Markdown links you wrote.
    LinksTo,
    /// `![[…]]` embeds.
    Embeds,
    /// A note carries a tag (the other end is a tag node).
    Tagged,
    /// A note cites a source: a source note, a URL or a DOI.
    Cites,
    /// A relation you wrote under a frontmatter key such as `related` or `up`.
    RelatesTo,
    /// Found by meaning, from local embeddings.
    SimilarTo,
    /// Two notes ask the same question.
    SameQuestion,
    /// Two passages cannot both be true ("disagrees").
    PullsAgainst,
    /// One note backs up another.
    Supports,
    /// One note expands on another.
    ExpandsOn,
}

impl EdgeType {
    /// Every type, in display order.
    pub const ALL: [EdgeType; 10] = [
        Self::LinksTo,
        Self::Embeds,
        Self::Tagged,
        Self::Cites,
        Self::RelatesTo,
        Self::SimilarTo,
        Self::SameQuestion,
        Self::PullsAgainst,
        Self::Supports,
        Self::ExpandsOn,
    ];

    /// The `snake_case` name used in logs and tool calls.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LinksTo => "links_to",
            Self::Embeds => "embeds",
            Self::Tagged => "tagged",
            Self::Cites => "cites",
            Self::RelatesTo => "relates_to",
            Self::SimilarTo => "similar_to",
            Self::SameQuestion => "same_question",
            Self::PullsAgainst => "pulls_against",
            Self::Supports => "supports",
            Self::ExpandsOn => "expands_on",
        }
    }

    /// Parses a `snake_case` name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == name)
    }

    /// The label the UI shows for this relation, in the user's vocabulary.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::LinksTo => "linked",
            Self::Embeds => "embeds",
            Self::Tagged => "shares tag",
            Self::Cites => "cites",
            Self::RelatesTo => "related",
            Self::SimilarTo => "similar topic",
            Self::SameQuestion => "same question",
            Self::PullsAgainst => "disagrees",
            Self::Supports => "agrees",
            Self::ExpandsOn => "expands on",
        }
    }

    /// True if the relation has a direction (from one note to another).
    #[must_use]
    pub fn is_directed(self) -> bool {
        !matches!(
            self,
            Self::SimilarTo | Self::SameQuestion | Self::PullsAgainst
        )
    }

    /// True for the types a person can confirm, and so write into a note's frontmatter.
    #[must_use]
    pub fn is_confirmable(self) -> bool {
        matches!(
            self,
            Self::SameQuestion | Self::PullsAgainst | Self::Supports | Self::ExpandsOn
        )
    }

    /// The frontmatter key a confirmed relation of this type is written under: the relation
    /// type in `snake_case`: only `supports`, `expands_on`, `pulls_against` and `same_question`.
    /// Legacy keys (`contradicts`, `elaborates`, `related`, `up`) are read, never written.
    /// `None` for types derived from the text and never written.
    #[must_use]
    pub fn frontmatter_key(self) -> Option<&'static str> {
        match self {
            Self::Supports => Some("supports"),
            Self::ExpandsOn => Some("expands_on"),
            Self::PullsAgainst => Some("pulls_against"),
            Self::SameQuestion => Some("same_question"),
            Self::RelatesTo
            | Self::SimilarTo
            | Self::LinksTo
            | Self::Embeds
            | Self::Tagged
            | Self::Cites => None,
        }
    }

    /// Which side of the compass the local graph puts this relation on.
    #[must_use]
    pub fn compass(self) -> Compass {
        match self {
            Self::Supports | Self::ExpandsOn => Compass::West,
            Self::PullsAgainst => Compass::East,
            Self::SameQuestion => Compass::North,
            _ => Compass::South,
        }
    }
}

impl fmt::Display for EdgeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The four sectors of the local graph: agreement west, tension east, questions north,
/// context south.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Compass {
    /// Backs up, expands on.
    West,
    /// Pulls against.
    East,
    /// Same question.
    North,
    /// Links, cites, similar and everything else.
    South,
}

/// Who made an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Origin {
    /// You wrote it (a link, a tag, a frontmatter key).
    Authored,
    /// Delu computed it on this device.
    Computed,
    /// The second reader found it.
    Reader,
}

/// Where an edge stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Status {
    /// In force. Authored and computed edges start here.
    Live,
    /// Proposed by the reader and waiting for you.
    Proposed,
    /// You confirmed it (and it was written to the note's frontmatter).
    Confirmed,
    /// You said these are not related.
    Dismissed,
    /// One of its notes changed since it was derived, so it will be derived again.
    Stale,
    /// A confirmed relation you took back. Not proposed again until a passage changes.
    Removed,
}

impl Status {
    /// True if the edge should be shown and followed.
    #[must_use]
    pub fn is_visible(self) -> bool {
        matches!(self, Self::Live | Self::Confirmed | Self::Proposed)
    }
}

/// A verbatim quote from one note, as a W3C text-quote anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The note the quote is in.
    pub note: NoteKey,
    /// Index of the block the quote is in.
    pub block: u32,
    /// The quote and where it sits (char offsets in the note text).
    pub anchor: Anchor,
    /// True when the quote is the capped start of its block: an excerpt, not the
    /// whole passage. Display only — the quote stays verbatim either way.
    #[serde(default)]
    pub cut: bool,
}

impl Evidence {
    /// The quoted text.
    #[must_use]
    pub fn quote(&self) -> &str {
        &self.anchor.exact
    }
}

/// How alike two notes are, for a similar edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Similarity {
    /// Cosine of the unit note vectors before centring.
    pub cosine: f32,
    /// The hubness-corrected score (CSLS) the edge was ranked by.
    pub csls: f32,
    /// True when each note is in the other's nearest neighbours.
    pub mutual: bool,
}

/// One note's statement of a relation: a line in its header.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stated {
    /// The note whose header holds the line.
    pub note: NodeId,
    /// The frontmatter key, exactly as written.
    pub key: String,
}

/// An edge. It has no field for replacement or suggested text for a note: the only free text it
/// can carry is the reader's own one-line [`Reason`], which is shown, never written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Edge {
    /// Stable id.
    pub id: EdgeId,
    /// The relation.
    pub ty: EdgeType,
    /// The source (for undirected types, the lower node id).
    pub from: NodeId,
    /// The target.
    pub to: NodeId,
    /// Who made it.
    pub origin: Origin,
    /// Where it stands.
    pub status: Status,
    /// Strength, 0..=1.
    pub weight: Weight,
    /// Verbatim quotes that say why.
    pub evidence: Vec<Evidence>,
    /// Hash of the text the edge was derived from. When it changes the edge goes stale.
    pub basis: String,
    /// When it was derived or decided, Unix ms (an injected clock).
    pub at: i64,
    /// The model that proposed it, for reader edges.
    pub model: Option<String>,
    /// For similar edges, the scores.
    pub similarity: Option<Similarity>,
    /// For a relation the notes' headers state: every note that states it, by node and
    /// then key. An undirected edge sorts its ends and two notes' statements share its
    /// id, so one edge (one line) holds them all.
    #[serde(default)]
    pub stated: Vec<Stated>,
    /// The reader's one-line reason or question, for display only.
    pub reason: Option<Reason>,
}

impl Edge {
    /// A live edge with no evidence yet.
    #[must_use]
    pub fn new(ty: EdgeType, from: NodeId, to: NodeId, origin: Origin, id: EdgeId) -> Self {
        let (from, to) = if ty.is_directed() || from <= to {
            (from, to)
        } else {
            (to, from)
        };
        Self {
            id,
            ty,
            from,
            to,
            origin,
            status: Status::Live,
            weight: Weight::ONE,
            evidence: Vec::new(),
            basis: String::new(),
            at: 0,
            model: None,
            similarity: None,
            stated: Vec::new(),
            reason: None,
        }
    }

    /// The other end of the edge, seen from `node`.
    #[must_use]
    pub fn other(&self, node: NodeId) -> Option<NodeId> {
        if self.from == node {
            Some(self.to)
        } else if self.to == node {
            Some(self.from)
        } else {
            None
        }
    }
}

/// A URL or DOI cited by notes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceRef {
    /// What kind of source it is.
    pub kind: SourceKind,
    /// The normalised URL or DOI.
    pub key: String,
}

/// Kinds of cited source outside the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SourceKind {
    /// A web address.
    Url,
    /// A DOI such as `10.1000/xyz123`.
    Doi,
}

/// A note as the graph knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct NoteNode {
    /// Where it lives.
    pub key: NoteKey,
    /// First heading, else the file name.
    pub title: String,
    /// Words in the note.
    pub words: usize,
    /// Hash of the note text (to see what changed).
    pub content_hash: u64,
    /// True for notes that are sources (`type: source`, or in a source folder).
    pub is_source: bool,
}

/// One idea inside a note: a range of the note's prose that makes one point
/// (`docs/plans/graph-idea-nodes.md` 1.2, 5.1). The label is not stored: it is derived from
/// the note text and this range when shown, so it can never drift from the user's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct IdeaNode {
    /// The durable id (`IdeaId::derive` over note key, text hash and occurrence).
    pub id: IdeaId,
    /// The parent note node this idea sits in.
    pub note: NodeId,
    /// Byte range of the idea in the note source.
    pub bytes: std::ops::Range<u32>,
    /// Hash of the idea's normalised plain text (whitespace collapsed, ends trimmed).
    pub hash: u64,
    /// Block index of the heading the idea sits under, or `u32::MAX` when none.
    pub heading_block: u32,
    /// True when the idea came from a list item.
    pub list_item: bool,
}

impl IdeaNode {
    /// A new idea node under `note`.
    #[must_use]
    pub fn new(
        id: IdeaId,
        note: NodeId,
        bytes: std::ops::Range<u32>,
        hash: u64,
        heading_block: u32,
        list_item: bool,
    ) -> Self {
        Self {
            id,
            note,
            bytes,
            hash,
            heading_block,
            list_item,
        }
    }
}

/// The durable record of an idea, as stored in decision-log events: which idea a decision
/// was about, and where it sat when the decision was made. The heading is the user's words,
/// copied for the record and never written back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdeaRef {
    /// The idea's note.
    pub note: NoteKey,
    /// The idea's durable id.
    pub id: IdeaId,
    /// The text hash the decision was made from.
    pub hash: u64,
    /// Anchor over the idea range: char offsets in the note, the first 200 chars of plain
    /// text as `exact`, 32 chars of source context each side.
    pub anchor: Anchor,
    /// Heading text the idea sat under, verbatim; empty when none.
    #[serde(default)]
    pub heading: String,
}

/// What a node is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NodeData {
    /// A note.
    Note(NoteNode),
    /// A tag, without the `#`.
    Tag(String),
    /// A URL or DOI.
    Source(SourceRef),
    /// One idea inside a note.
    Idea(IdeaNode),
}

/// One node of the graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Node {
    /// Its place in the node table.
    pub id: NodeId,
    /// What it is.
    pub data: NodeData,
}

impl Node {
    /// The note, if this node is one.
    #[must_use]
    pub fn note(&self) -> Option<&NoteNode> {
        match &self.data {
            NodeData::Note(n) => Some(n),
            _ => None,
        }
    }

    /// A short label made only of the user's words: a title, a tag or a source key.
    #[must_use]
    pub fn label(&self) -> &str {
        match &self.data {
            NodeData::Note(n) => &n.title,
            NodeData::Tag(t) => t,
            NodeData::Source(s) => &s.key,
            NodeData::Idea(_) => "",
        }
    }
}

/// Which frontmatter keys mean which relation. The defaults read the keys from the spec's
/// settings table plus the canonical `snake_case` names.
///
/// ```
/// use delu_graph::{EdgeType, RelationKeys};
/// let keys = RelationKeys::default();
/// assert_eq!(keys.type_of("up"), Some(EdgeType::RelatesTo));
/// assert_eq!(keys.type_of("pulls_against"), Some(EdgeType::PullsAgainst));
/// assert_eq!(keys.type_of("title"), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationKeys {
    map: Vec<(String, EdgeType)>,
}

impl Default for RelationKeys {
    fn default() -> Self {
        let pairs = [
            ("supports", EdgeType::Supports),
            ("expands_on", EdgeType::ExpandsOn),
            ("elaborates", EdgeType::ExpandsOn),
            ("pulls_against", EdgeType::PullsAgainst),
            ("contradicts", EdgeType::PullsAgainst),
            ("same_question", EdgeType::SameQuestion),
            ("related", EdgeType::RelatesTo),
            ("up", EdgeType::RelatesTo),
        ];
        Self {
            map: pairs.iter().map(|(k, t)| ((*k).to_owned(), *t)).collect(),
        }
    }
}

impl RelationKeys {
    /// Adds or replaces a key mapping.
    pub fn set(&mut self, key: impl Into<String>, ty: EdgeType) {
        let key = key.into();
        if let Some(slot) = self.map.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = ty;
        } else {
            self.map.push((key, ty));
        }
    }

    /// The relation a key stands for.
    #[must_use]
    pub fn type_of(&self, key: &str) -> Option<EdgeType> {
        self.map.iter().find(|(k, _)| k == key).map(|(_, t)| *t)
    }

    /// Every mapped key and its relation.
    pub fn iter(&self) -> impl Iterator<Item = (&str, EdgeType)> {
        self.map.iter().map(|(k, t)| (k.as_str(), *t))
    }
}
