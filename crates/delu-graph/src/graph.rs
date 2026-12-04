//! The in-memory graph data: a node table, an edge list and the indexes to find them.

use crate::{Edge, EdgeId, EdgeType, Node, NodeData, NodeId, NoteKey, NoteNode, SourceRef, Status};
use std::collections::HashMap;

/// Nodes and edges of the idea graph, before an engine indexes them.
///
/// ```
/// use delu_graph::{EdgeId, EdgeType, GraphData, NoteKey, Origin};
///
/// let mut g = GraphData::default();
/// let a = g.add_note(NoteKey::new("a.md")?, "A", 10, 1, false);
/// let b = g.add_note(NoteKey::new("b.md")?, "B", 20, 2, false);
/// let id = EdgeId::derive(EdgeType::LinksTo, "a.md", "b.md", "");
/// assert!(g.add_edge(delu_graph::Edge::new(EdgeType::LinksTo, a, b, Origin::Authored, id)));
/// assert_eq!((g.node_count(), g.edge_count()), (2, 1));
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GraphData {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    notes: HashMap<NoteKey, NodeId>,
    tags: HashMap<String, NodeId>,
    sources: HashMap<SourceRef, NodeId>,
    by_id: HashMap<EdgeId, usize>,
}

impl GraphData {
    fn push(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(Node { id, data });
        id
    }

    /// Adds a note node (or returns the existing one for the same key).
    pub fn add_note(
        &mut self,
        key: NoteKey,
        title: impl Into<String>,
        words: usize,
        content_hash: u64,
        is_source: bool,
    ) -> NodeId {
        if let Some(id) = self.notes.get(&key) {
            return *id;
        }
        let id = self.push(NodeData::Note(NoteNode {
            key: key.clone(),
            title: title.into(),
            words,
            content_hash,
            is_source,
        }));
        self.notes.insert(key, id);
        id
    }

    /// Gives a note its new path (a rename or a move), in place: its edges, its node and its title
    /// (when the title was only its file name) follow. False if no note is at `old`, or one is at `new`.
    ///
    /// ```
    /// use delu_graph::{GraphData, NoteKey};
    /// let (a, b) = (NoteKey::new("a.md")?, NoteKey::new("dir/a, renamed.md")?);
    /// let mut g = GraphData::default();
    /// let id = g.add_note(a.clone(), "a", 1, 1, false);
    /// assert!(g.rename_note(&a, &b));
    /// assert_eq!(g.note_id(&b), Some(id));
    /// assert_eq!(g.note_id(&a), None);
    /// assert_eq!(g.note(id).map(|n| n.title.as_str()), Some("a, renamed"));
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    pub fn rename_note(&mut self, old: &NoteKey, new: &NoteKey) -> bool {
        if self.notes.contains_key(new) {
            return false;
        }
        let Some(id) = self.notes.remove(old) else {
            return false;
        };
        self.notes.insert(new.clone(), id);
        if let Some(Node {
            data: NodeData::Note(n),
            ..
        }) = self.nodes.get_mut(id.index())
        {
            if n.title == old.title_hint() {
                new.title_hint().clone_into(&mut n.title);
            }
            n.key = new.clone();
        }
        true
    }

    /// Replaces what the graph knows about a note that was edited. False if `id` is not a note.
    pub fn update_note(
        &mut self,
        id: NodeId,
        title: impl Into<String>,
        words: usize,
        content_hash: u64,
        is_source: bool,
    ) -> bool {
        let Some(Node {
            data: NodeData::Note(n),
            ..
        }) = self.nodes.get_mut(id.index())
        else {
            return false;
        };
        n.title = title.into();
        n.words = words;
        n.content_hash = content_hash;
        n.is_source = is_source;
        true
    }

    /// Drops the edges for which `keep` is false and returns how many went. Nodes stay (node ids
    /// are positions), so a tag no note uses any more is left behind until the next full build.
    pub fn retain_edges(&mut self, keep: impl Fn(&Edge) -> bool) -> usize {
        let before = self.edges.len();
        self.edges.retain(|e| keep(e));
        self.by_id.clear();
        for (i, e) in self.edges.iter().enumerate() {
            self.by_id.insert(e.id.clone(), i);
        }
        before - self.edges.len()
    }

    /// The node of a tag, created on first use.
    pub fn tag_node(&mut self, name: &str) -> NodeId {
        if let Some(id) = self.tags.get(name) {
            return *id;
        }
        let id = self.push(NodeData::Tag(name.to_owned()));
        self.tags.insert(name.to_owned(), id);
        id
    }

    /// The node of a cited URL or DOI, created on first use.
    pub fn source_node(&mut self, source: SourceRef) -> NodeId {
        if let Some(id) = self.sources.get(&source) {
            return *id;
        }
        let id = self.push(NodeData::Source(source.clone()));
        self.sources.insert(source, id);
        id
    }

    /// Adds an edge unless one with the same id exists. Returns whether it was added.
    pub fn add_edge(&mut self, edge: Edge) -> bool {
        if self.by_id.contains_key(&edge.id) {
            return false;
        }
        self.by_id.insert(edge.id.clone(), self.edges.len());
        self.edges.push(edge);
        true
    }

    /// The node of a note.
    #[must_use]
    pub fn note_id(&self, key: &NoteKey) -> Option<NodeId> {
        self.notes.get(key).copied()
    }

    /// A node by id.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// The note behind a node id.
    #[must_use]
    pub fn note(&self, id: NodeId) -> Option<&NoteNode> {
        self.node(id).and_then(Node::note)
    }

    /// All nodes.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// All edges.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// An edge by id.
    #[must_use]
    pub fn edge(&self, id: &EdgeId) -> Option<&Edge> {
        self.by_id.get(id).and_then(|i| self.edges.get(*i))
    }

    /// An edge by id, for changing its status or evidence.
    pub fn edge_mut(&mut self, id: &EdgeId) -> Option<&mut Edge> {
        let i = *self.by_id.get(id)?;
        self.edges.get_mut(i)
    }

    /// Number of nodes of every kind.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of edges of every status.
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    /// Number of note nodes.
    #[must_use]
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    /// The note nodes, in the order they were added.
    pub fn note_nodes(&self) -> impl Iterator<Item = (NodeId, &NoteNode)> {
        self.nodes
            .iter()
            .filter_map(|n| n.note().map(|note| (n.id, note)))
    }

    /// The number of edges of `ty` that are visible.
    #[must_use]
    pub fn count_of(&self, ty: EdgeType) -> usize {
        self.edges
            .iter()
            .filter(|e| e.ty == ty && e.status.is_visible())
            .count()
    }

    /// Marks edges whose basis no longer matches as stale. `current` gives the basis an edge
    /// has now, or `None` to leave it alone. Returns how many changed.
    pub fn mark_stale(&mut self, current: impl Fn(&Edge) -> Option<String>) -> usize {
        let mut n = 0;
        for e in &mut self.edges {
            if e.status == Status::Dismissed {
                continue;
            }
            if let Some(b) = current(e)
                && !e.basis.is_empty()
                && e.basis != b
                && e.status != Status::Stale
            {
                e.status = Status::Stale;
                n += 1;
            }
        }
        n
    }
}
