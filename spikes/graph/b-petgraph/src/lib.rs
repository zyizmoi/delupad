//! Candidate B: petgraph for topology and traversal, plus our own vectors and text scan.
#![forbid(unsafe_code)]

use std::collections::VecDeque;

use graph_common::{Dataset, EMBED_DIM, Edge, Engine, NoteUpdate, RelKind, Res};
use petgraph::algo::{astar, page_rank};
use petgraph::stable_graph::{NodeIndex, StableUnGraph};
use petgraph::visit::{EdgeRef, NodeIndexable};

/// Edge weight: kind, original direction and payload (score and quotes are stored for the Connections and
/// Tensions views; no spike query reads them, hence the allow).
#[derive(Clone, Debug)]
#[allow(dead_code)]
struct Rel {
    kind: RelKind,
    from: u32,
    score: f32,
    quotes: Option<Box<(String, String)>>,
}

/// petgraph-backed engine. Node index == id for notes then tags.
pub struct PetEngine {
    g: StableUnGraph<(), Rel>,
    notes: usize,
    emb: Vec<f32>,
    text: Vec<String>,
}

fn ix(id: u32) -> NodeIndex {
    NodeIndex::new(id as usize)
}

impl PetEngine {
    fn add(&mut self, e: &Edge) {
        let (from, to) = e.ends();
        let (score, quotes) = match e {
            Edge::SimilarTo { score, .. } => (*score, None),
            Edge::Contradicts {
                quote_from,
                quote_to,
                ..
            } => (0.0, Some(Box::new((quote_from.clone(), quote_to.clone())))),
            _ => (0.0, None),
        };
        self.g.add_edge(
            ix(from),
            ix(to),
            Rel {
                kind: e.kind(),
                from,
                score,
                quotes,
            },
        );
    }

    fn set_note(&mut self, id: usize, title: &str, body: &str, emb: &[f32]) {
        self.text[id] = format!("{title} {body}");
        self.emb[id * EMBED_DIM..(id + 1) * EMBED_DIM].copy_from_slice(emb);
    }

    /// PageRank-style centrality (damping 0.85, 20 iterations): one call, extra to the spike API.
    pub fn centrality(&self) -> Vec<f32> {
        page_rank(&self.g, 0.85_f32, 20)
    }
}

impl Engine for PetEngine {
    const NAME: &'static str = "petgraph";

    fn load(ds: &Dataset) -> Res<Self> {
        let n = ds.notes.len();
        let mut me = Self {
            g: StableUnGraph::with_capacity(n + ds.tags as usize, ds.edges.len()),
            notes: n,
            emb: vec![0.0; n * EMBED_DIM],
            text: vec![String::new(); n],
        };
        for _ in 0..n + ds.tags as usize {
            me.g.add_node(());
        }
        for note in &ds.notes {
            if note.embedding.len() != EMBED_DIM {
                return Err(format!(
                    "note {} has {} dims",
                    note.id,
                    note.embedding.len()
                ));
            }
            me.set_note(note.id as usize, &note.title, &note.body, &note.embedding);
        }
        ds.edges.iter().for_each(|e| me.add(e));
        Ok(me)
    }

    fn neighbourhood(&self, id: u32, hops: u32, rels: &[RelKind]) -> Res<Vec<u32>> {
        let mut seen = vec![false; self.g.node_bound()];
        let mut out = Vec::new();
        let mut frontier = VecDeque::from([(ix(id), 0)]);
        seen[id as usize] = true;
        while let Some((n, d)) = frontier.pop_front() {
            if d == hops {
                continue;
            }
            for e in self.g.edges(n).filter(|e| rels.contains(&e.weight().kind)) {
                let other = if e.source() == n {
                    e.target()
                } else {
                    e.source()
                };
                if !seen[other.index()] {
                    seen[other.index()] = true;
                    out.push(other.index() as u32);
                    frontier.push_back((other, d + 1));
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    fn shortest_path(&self, from: u32, to: u32, max_hops: u32) -> Res<Option<Vec<u32>>> {
        let found = astar(&self.g, ix(from), |n| n == ix(to), |_| 1u32, |_| 0);
        Ok(found
            .filter(|(cost, _)| *cost <= max_hops)
            .map(|(_, path)| path.into_iter().map(|n| n.index() as u32).collect()))
    }

    fn top_k_similar(&self, query: &[f32], k: usize) -> Res<Vec<(u32, f32)>> {
        let mut scored: Vec<(u32, f32)> = self
            .emb
            .as_chunks::<EMBED_DIM>()
            .0
            .iter()
            .enumerate()
            .map(|(i, v)| (i as u32, v.iter().zip(query).map(|(a, b)| a * b).sum()))
            .collect();
        let by_score = |a: &(u32, f32), b: &(u32, f32)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
        if scored.len() > k {
            scored.select_nth_unstable_by(k, by_score);
            scored.truncate(k);
        }
        scored.sort_by(by_score);
        Ok(scored)
    }

    fn search(&self, query: &str, limit: usize) -> Res<Vec<u32>> {
        let terms: Vec<&str> = query.split_whitespace().collect();
        let mut hits: Vec<(usize, u32)> = self
            .text
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let score = t.split(' ').filter(|w| terms.contains(w)).count();
                (score > 0).then_some((score, i as u32))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(hits.into_iter().take(limit).map(|h| h.1).collect())
    }

    fn update_note(&mut self, u: &NoteUpdate) -> Res<()> {
        let id = u.note.id as usize;
        if id >= self.notes || u.note.embedding.len() != EMBED_DIM {
            return Err(format!("bad note {id}"));
        }
        self.set_note(id, &u.note.title, &u.note.body, &u.note.embedding);
        let stale: Vec<_> = self
            .g
            .edges(ix(u.note.id))
            .filter(|e| {
                e.weight().from == u.note.id
                    && matches!(e.weight().kind, RelKind::LinksTo | RelKind::SimilarTo)
            })
            .map(|e| e.id())
            .collect();
        stale.into_iter().for_each(|e| {
            self.g.remove_edge(e);
        });
        for &to in &u.links {
            self.add(&Edge::LinksTo {
                from: u.note.id,
                to,
            });
        }
        for &(to, score) in &u.similar {
            self.add(&Edge::SimilarTo {
                from: u.note.id,
                to,
                score,
            });
        }
        Ok(())
    }
}
