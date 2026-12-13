//! The optional Cypher adapter (cargo feature `relate`).
//!
//! [`RelateEngine`] loads the same graph into relate, Neo4j's embedded Cypher engine, in memory and
//! read-only to the outside, and adds [`GraphEngine::cypher`]. The typed queries (neighbours, path,
//! similar, tensions, history, areas) are answered by the petgraph engine it wraps, so both engines
//! agree by construction and nothing in the app needs Cypher. The adapter is not built for the web or
//! Android: the spike measured 110 dependencies, an extra thread, Rust 1.99 and about 400 MB more
//! memory at 20,000 notes.

use crate::engine::{
    AreaView, Capabilities, CypherResult, CypherValue, EdgeView, Endpoint, GraphEngine, GraphStats,
    HistoryEntry, HistoryQuery, Hop, NeighbourQuery, NoteView, Path, PathQuery, SimilarHit,
    Tension, TensionQuery,
};
use crate::{
    EdgeId, EdgeType, GraphError, NodeData, NoteKey, NoteTexts, PetGraphEngine, check_read_only,
};
use relate::{Connection, Database, OpenOptions, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Longest variable-length path a query may ask for. The spike found a trap in a browser past about
/// 400 hops; the spec fences Cypher at 12.
pub const MAX_CYPHER_HOPS: u32 = 12;

/// The petgraph engine plus a relate database over the same notes and edges.
#[allow(missing_debug_implementations)]
// Reason: relate's handles have no Debug.
pub struct RelateEngine {
    inner: PetGraphEngine,
    _db: Database,
    conn: RefCell<Connection>,
}

fn err(e: impl std::fmt::Display) -> GraphError {
    GraphError::Query(e.to_string())
}

fn map<const N: usize>(kv: [(&str, Value); N]) -> Value {
    Value::Map(Arc::new(
        kv.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    ))
}

fn rel_name(ty: EdgeType) -> String {
    ty.as_str().to_uppercase()
}

impl RelateEngine {
    /// Loads `inner`'s notes, tags, sources and visible edges into relate.
    ///
    /// # Errors
    /// [`GraphError::Query`] if relate cannot open or load.
    pub fn load(inner: PetGraphEngine) -> Result<Self, GraphError> {
        let db = Database::open_with(":memory:", OpenOptions::default()).map_err(err)?;
        let conn = db.connect().map_err(err)?;
        let me = Self {
            inner,
            _db: db,
            conn: RefCell::new(conn),
        };
        let data = me.inner.data();
        let nodes: Vec<Value> = data
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let (label, name) = match &n.data {
                    NodeData::Note(x) => ("Note", x.key.as_str().to_owned()),
                    NodeData::Tag(t) => ("Tag", t.clone()),
                    NodeData::Source(s) => ("Source", s.key.clone()),
                    // Ideas are skipped at load in v1 (graph-idea-nodes 5.4): the relate
                    // engine loads note nodes only.
                    NodeData::Idea(_) => return None,
                };
                let title = n.note().map_or_else(|| name.clone(), |x| x.title.clone());
                Some(map([
                    ("id", Value::Int(i64::try_from(i).unwrap_or(0))),
                    ("label", Value::String(label.into())),
                    ("name", Value::String(name.into())),
                    ("title", Value::String(title.into())),
                ]))
            })
            .collect();
        me.run(
            "UNWIND $rows AS r CREATE (:Node {id: r.id, kind: r.label, name: r.name, title: r.title})",
            BTreeMap::from([("rows".to_owned(), Value::List(Arc::new(nodes)))]),
        )?;
        for ty in EdgeType::ALL {
            let rows: Vec<Value> = data
                .edges()
                .iter()
                .filter(|e| e.ty == ty && e.status.is_visible())
                .map(|e| {
                    map([
                        ("a", Value::Int(i64::try_from(e.from.index()).unwrap_or(0))),
                        ("b", Value::Int(i64::try_from(e.to.index()).unwrap_or(0))),
                        ("w", Value::Float(f64::from(e.weight.get()))),
                        (
                            "status",
                            Value::String(format!("{:?}", e.status).to_lowercase().into()),
                        ),
                        ("at", Value::Int(e.at)),
                    ])
                })
                .collect();
            if rows.is_empty() {
                continue;
            }
            let q = format!(
                "UNWIND $rows AS r MATCH (a:Node {{id: r.a}}), (b:Node {{id: r.b}}) \
                 CREATE (a)-[:{} {{weight: r.w, status: r.status, at: r.at}}]->(b)",
                rel_name(ty)
            );
            me.run(
                &q,
                BTreeMap::from([("rows".to_owned(), Value::List(Arc::new(rows)))]),
            )?;
        }
        Ok(me)
    }

    fn run(&self, q: &str, p: BTreeMap<String, Value>) -> Result<Vec<Vec<Value>>, GraphError> {
        self.conn
            .borrow_mut()
            .query_with_params(q, p)
            .map(|r| r.rows)
            .map_err(err)
    }

    /// The wrapped petgraph engine.
    #[must_use]
    pub fn inner(&self) -> &PetGraphEngine {
        &self.inner
    }
}

fn value(v: &Value) -> CypherValue {
    match v {
        Value::Null => CypherValue::Null,
        Value::Bool(b) => CypherValue::Bool(*b),
        Value::Int(i) => CypherValue::Int(*i),
        Value::Float(f) => CypherValue::Float(*f),
        Value::String(s) => CypherValue::Text(s.to_string()),
        Value::List(l) => CypherValue::List(l.iter().map(value).collect()),
        other => CypherValue::Text(format!("{other:?}")),
    }
}

/// Refuses a query that asks for more than [`MAX_CYPHER_HOPS`] hops, or for an unbounded
/// variable-length path.
///
/// ```
/// # #[cfg(feature = "relate")] {
/// use delu_graph::check_hops;
/// assert!(check_hops("MATCH (a)-[*1..3]->(b) RETURN b").is_ok());
/// assert!(check_hops("MATCH (a)-[*]->(b) RETURN b").is_err());
/// assert!(check_hops("MATCH (a)-[*1..400]->(b) RETURN b").is_err());
/// # }
/// ```
///
/// # Errors
/// [`GraphError::Query`] when the bound is missing or too large.
pub fn check_hops(query: &str) -> Result<(), GraphError> {
    let bytes: Vec<char> = query.chars().collect();
    for (i, c) in bytes.iter().enumerate() {
        if *c != '*' {
            continue;
        }
        // Only a star inside [ ... ] is a hop bound.
        let before: String = bytes[..i].iter().collect();
        let open = before.rfind('[');
        let close = before.rfind(']');
        if open.is_none() || close.is_some_and(|c| Some(c) > open) {
            continue;
        }
        let rest: String = bytes[i + 1..]
            .iter()
            .take_while(|c| **c != ']' && **c != ')')
            .collect();
        let hi = rest.rsplit("..").next().unwrap_or("").trim();
        let bound = if rest.contains("..") { hi } else { rest.trim() };
        match bound.parse::<u32>() {
            Ok(n) if n <= MAX_CYPHER_HOPS => {}
            _ => {
                return Err(GraphError::Query(format!(
                    "variable-length paths need an upper bound of at most {MAX_CYPHER_HOPS}"
                )));
            }
        }
    }
    Ok(())
}

impl GraphEngine for RelateEngine {
    fn name(&self) -> &'static str {
        "relate"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            cypher: true,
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
        self.inner.idea_range_check(note, start, end, text)
    }

    fn idea_decision(
        &self,
        edge: &EdgeId,
        a: Option<&crate::IdeaId>,
        b: Option<&crate::IdeaId>,
    ) -> Option<crate::Decision> {
        self.inner.idea_decision(edge, a, b)
    }

    fn stats(&self) -> GraphStats {
        self.inner.stats()
    }
    fn note(&self, key: &NoteKey) -> Option<NoteView> {
        self.inner.note(key)
    }
    fn edge(&self, id: &EdgeId) -> Option<EdgeView> {
        self.inner.edge(id)
    }
    fn neighbours(&self, q: &NeighbourQuery) -> Result<Vec<Hop>, GraphError> {
        self.inner.neighbours(q)
    }
    fn shared(
        &self,
        key: &NoteKey,
        ty: EdgeType,
    ) -> Result<Vec<(NoteKey, Vec<Endpoint>)>, GraphError> {
        self.inner.shared(key, ty)
    }
    fn path(&self, q: &PathQuery) -> Result<Option<Path>, GraphError> {
        self.inner.path(q)
    }
    fn similar(
        &self,
        key: &NoteKey,
        limit: usize,
        texts: Option<&dyn NoteTexts>,
    ) -> Result<Vec<SimilarHit>, GraphError> {
        self.inner.similar(key, limit, texts)
    }
    fn tensions(&self, q: &TensionQuery) -> Result<Vec<Tension>, GraphError> {
        self.inner.tensions(q)
    }
    fn history(&self, q: &HistoryQuery) -> Result<Vec<HistoryEntry>, GraphError> {
        self.inner.history(q)
    }
    fn areas(&self) -> Vec<AreaView> {
        self.inner.areas()
    }
    fn area_of(&self, key: &NoteKey) -> Option<crate::AreaId> {
        self.inner.area_of(key)
    }
    fn loose_notes(&self) -> Vec<NoteKey> {
        self.inner.loose_notes()
    }
    fn cypher(&self, query: &str) -> Result<CypherResult, GraphError> {
        check_read_only(query)?;
        check_hops(query)?;
        let r = self
            .conn
            .borrow_mut()
            .query_with_params(query, BTreeMap::new())
            .map_err(err)?;
        Ok(CypherResult {
            columns: r.header.columns.iter().map(ToString::to_string).collect(),
            rows: r
                .rows
                .iter()
                .map(|row| row.iter().map(value).collect())
                .collect(),
        })
    }
}
