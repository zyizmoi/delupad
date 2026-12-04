//! Candidate A: the idea graph on relate (embedded Cypher), in memory, default-features = false.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use graph_common::{Dataset, Edge, Engine, NoteUpdate, RelKind, Res};
use relate::{Connection, Database, OpenOptions, Value};

/// relate-backed engine. The `Database` must outlive the connection.
pub struct RelateEngine {
    _db: Database,
    conn: RefCell<Connection>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn int(v: u32) -> Value {
    Value::Int(i64::from(v))
}
fn text(s: &str) -> Value {
    Value::String(s.into())
}
fn floats(v: &[f32]) -> Value {
    Value::List(Arc::new(
        v.iter().map(|x| Value::Float(f64::from(*x))).collect(),
    ))
}
fn map<const N: usize>(kv: [(&str, Value); N]) -> Value {
    Value::Map(Arc::new(
        kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
    ))
}
fn list(rows: Vec<Value>) -> Value {
    Value::List(Arc::new(rows))
}
fn params<const N: usize>(kv: [(&str, Value); N]) -> BTreeMap<String, Value> {
    kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}
fn rel_name(k: RelKind) -> &'static str {
    match k {
        RelKind::LinksTo => "LINKS_TO",
        RelKind::SimilarTo => "SIMILAR_TO",
        RelKind::Contradicts => "CONTRADICTS",
        RelKind::SameQuestion => "SAME_QUESTION",
        RelKind::Tagged => "TAGGED",
    }
}

impl RelateEngine {
    fn run(&self, q: &str, p: BTreeMap<String, Value>) -> Res<Vec<Vec<Value>>> {
        self.conn
            .borrow_mut()
            .query_with_params(q, p)
            .map(|r| r.rows)
            .map_err(err)
    }
    fn ids(&self, q: &str, p: BTreeMap<String, Value>) -> Res<Vec<u32>> {
        let rows = self.run(q, p)?;
        Ok(rows
            .iter()
            .filter_map(|r| r.first()?.as_int())
            .filter_map(|i| u32::try_from(i).ok())
            .collect())
    }

    /// Open an in-memory store and load the dataset; `max_depth` raises relate's traversal-hop cap (default 500, ceiling 2000).
    pub fn load_with(ds: &Dataset, max_depth: Option<u32>) -> Res<Self> {
        let opts = OpenOptions {
            max_traversal_depth: max_depth,
            ..OpenOptions::default()
        };
        let db = Database::open_with(":memory:", opts).map_err(err)?;
        let conn = db.connect().map_err(err)?;
        let me = Self {
            _db: db,
            conn: RefCell::new(conn),
        };
        for q in [
            "CREATE CONSTRAINT note_id IF NOT EXISTS FOR (n:Note) REQUIRE n.id IS UNIQUE",
            "CREATE CONSTRAINT tag_id IF NOT EXISTS FOR (t:Tag) REQUIRE t.id IS UNIQUE",
            "CREATE VECTOR INDEX note_e IF NOT EXISTS FOR (n:Note) ON (n.embedding) \
             OPTIONS {indexConfig: {`vector.dimensions`: 256, `vector.similarity_function`: 'cosine'}}",
            "CREATE FULLTEXT INDEX note_t IF NOT EXISTS FOR (n:Note) ON EACH [n.title, n.body]",
        ] {
            me.run(q, BTreeMap::new())?;
        }
        for chunk in ds.notes.chunks(1000) {
            let rows = chunk
                .iter()
                .map(|n| {
                    map([
                        ("id", int(n.id)),
                        ("title", text(&n.title)),
                        ("body", text(&n.body)),
                        ("e", floats(&n.embedding)),
                    ])
                })
                .collect();
            me.run(
                &format!("UNWIND $rows AS r CREATE (:Note {NOTE_PROPS})"),
                params([("rows", list(rows))]),
            )?;
        }
        let n = ds.notes.len() as u32;
        let tag_rows = (n..n + ds.tags).map(|t| map([("id", int(t))])).collect();
        me.run(
            "UNWIND $rows AS r CREATE (:Tag {id: r.id})",
            params([("rows", list(tag_rows))]),
        )?;
        for kind in [
            RelKind::LinksTo,
            RelKind::SimilarTo,
            RelKind::Contradicts,
            RelKind::SameQuestion,
            RelKind::Tagged,
        ] {
            let rows: Vec<Value> = ds
                .edges
                .iter()
                .filter(|e| e.kind() == kind)
                .map(|e| {
                    let (a, b) = e.ends();
                    match e {
                        Edge::SimilarTo { score, .. } => map([
                            ("a", int(a)),
                            ("b", int(b)),
                            ("score", Value::Float(f64::from(*score))),
                        ]),
                        Edge::Contradicts {
                            quote_from,
                            quote_to,
                            ..
                        } => map([
                            ("a", int(a)),
                            ("b", int(b)),
                            ("qa", text(quote_from)),
                            ("qb", text(quote_to)),
                        ]),
                        _ => map([("a", int(a)), ("b", int(b))]),
                    }
                })
                .collect();
            let (props, label) = match kind {
                RelKind::SimilarTo => (" {score: r.score}", "Note"),
                RelKind::Contradicts => (" {quoteFrom: r.qa, quoteTo: r.qb}", "Note"),
                RelKind::Tagged => ("", "Tag"),
                _ => ("", "Note"),
            };
            let q = format!(
                "UNWIND $rows AS r MATCH (a:Note {{id: r.a}}), (b:{label} {{id: r.b}}) CREATE (a)-[:{}{props}]->(b)",
                rel_name(kind)
            );
            for chunk in rows.chunks(5000) {
                me.run(&q, params([("rows", list(chunk.to_vec()))]))?;
            }
        }
        Ok(me)
    }
}

const NOTE_PROPS: &str =
    "{id: r.id, title: r.title, body: r.body, embedding: vector(r.e, 256, FLOAT32)}";

impl Engine for RelateEngine {
    const NAME: &'static str = "relate";

    fn load(ds: &Dataset) -> Res<Self> {
        Self::load_with(ds, None)
    }

    fn neighbourhood(&self, id: u32, hops: u32, rels: &[RelKind]) -> Res<Vec<u32>> {
        let types: Vec<&str> = rels.iter().map(|k| rel_name(*k)).collect();
        let q = format!(
            "MATCH (a:Note {{id: $id}})-[:{}*1..{hops}]-(b) WHERE b.id <> $id RETURN DISTINCT b.id AS id",
            types.join("|")
        );
        let mut v = self.ids(&q, params([("id", int(id))]))?;
        v.sort_unstable();
        Ok(v)
    }

    fn shortest_path(&self, from: u32, to: u32, max_hops: u32) -> Res<Option<Vec<u32>>> {
        let q = format!(
            "MATCH (a:Note {{id: $a}}), (b:Note {{id: $b}}) \
             MATCH p = shortestPath((a)-[*..{max_hops}]-(b)) RETURN [x IN nodes(p) | x.id] AS ids"
        );
        let rows = self.run(&q, params([("a", int(from)), ("b", int(to))]))?;
        let Some(Value::List(ids)) = rows.first().and_then(|r| r.first()) else {
            return Ok(None);
        };
        Ok(Some(
            ids.iter()
                .filter_map(|v| u32::try_from(v.as_int()?).ok())
                .collect(),
        ))
    }

    fn top_k_similar(&self, query: &[f32], k: usize) -> Res<Vec<(u32, f32)>> {
        let q = "MATCH (n:Note) SEARCH n IN (VECTOR INDEX note_e FOR $v LIMIT $k) SCORE AS s \
                 RETURN n.id AS id, s ORDER BY s DESC, id";
        let rows = self.run(
            q,
            params([("v", floats(query)), ("k", Value::Int(k as i64))]),
        )?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                Some((
                    u32::try_from(r.first()?.as_int()?).ok()?,
                    r.get(1)?.as_number()? as f32,
                ))
            })
            .collect())
    }

    fn search(&self, query: &str, limit: usize) -> Res<Vec<u32>> {
        let q = "MATCH (n:Note) SEARCH n IN (FULLTEXT INDEX note_t FOR $q LIMIT $k) SCORE AS s \
                 RETURN n.id AS id ORDER BY s DESC, id";
        self.ids(
            q,
            params([("q", text(query)), ("k", Value::Int(limit as i64))]),
        )
    }

    fn update_note(&mut self, u: &NoteUpdate) -> Res<()> {
        let id = int(u.note.id);
        let links = u.links.iter().map(|t| int(*t)).collect();
        let similar = u
            .similar
            .iter()
            .map(|(t, s)| map([("t", int(*t)), ("s", Value::Float(f64::from(*s)))]))
            .collect();
        let mut conn = self.conn.borrow_mut();
        conn.begin().map_err(err)?;
        let steps: [(&str, BTreeMap<String, Value>); 4] = [
            (
                "MATCH (n:Note {id: $id}) SET n.title = $title, n.body = $body, n.embedding = vector($e, 256, FLOAT32)",
                params([
                    ("id", id.clone()),
                    ("title", text(&u.note.title)),
                    ("body", text(&u.note.body)),
                    ("e", floats(&u.note.embedding)),
                ]),
            ),
            (
                "MATCH (:Note {id: $id})-[r:LINKS_TO|SIMILAR_TO]->() DELETE r",
                params([("id", id.clone())]),
            ),
            (
                "MATCH (a:Note {id: $id}) UNWIND $links AS t MATCH (b:Note {id: t}) CREATE (a)-[:LINKS_TO]->(b)",
                params([("id", id.clone()), ("links", list(links))]),
            ),
            (
                "MATCH (a:Note {id: $id}) UNWIND $sim AS s MATCH (b:Note {id: s.t}) CREATE (a)-[:SIMILAR_TO {score: s.s}]->(b)",
                params([("id", id), ("sim", list(similar))]),
            ),
        ];
        for (q, p) in steps {
            if let Err(e) = conn.query_with_params(q, p) {
                // Dropping the connection also rolls back, but be explicit.
                let _ = conn.rollback();
                return Err(err(e));
            }
        }
        conn.commit().map(|_| ()).map_err(err)
    }
}
