//! Notes that ask the same question.
//!
//! Question sentences (ending in "?", at least five words, in prose) are embedded on their own.
//! Two notes are linked when a question in one and a question in the other are in each other's
//! nearest three and their cosine is at least 0.75. The quotes are the questions themselves.

use crate::vectors::Int8Matrix;
use crate::{Edge, EdgeId, EdgeType, Evidence, GraphData, NoteKey, Origin, ParsedNote, Weight};
use delu_embed::Embedder;
use std::collections::HashMap;

/// Settings for same-question edges.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestionConfig {
    /// Lowest cosine of two questions.
    pub min_cosine: f32,
    /// How many nearest questions each question looks at.
    pub top: usize,
    /// Notes in these folders are left out.
    pub ignore_folders: Vec<String>,
}

impl Default for QuestionConfig {
    fn default() -> Self {
        Self {
            min_cosine: 0.75,
            top: 3,
            ignore_folders: vec!["Journal".to_owned()],
        }
    }
}

/// Adds a [`EdgeType::SameQuestion`] edge for every pair of notes that ask the same question.
/// Returns how many were added.
///
/// ```
/// use delu_embed::HashingEmbedder;
/// use delu_graph::{ExtractConfig, GraphData, NoteKey, NoteSource, QuestionConfig, StemResolver,
///     add_same_question_edges, ingest};
///
/// let notes = vec![
///     NoteSource::new(NoteKey::new("a.md")?, "# A\n\nWho pays for the kerb when parking is free?\n"),
///     NoteSource::new(NoteKey::new("b.md")?, "# B\n\nWho pays for the kerb when parking is free?\n"),
/// ];
/// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
/// let mut g = GraphData::default();
/// let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
/// let added = add_same_question_edges(&mut g, &HashingEmbedder::new(128), &parsed, &QuestionConfig::default(), 0);
/// assert_eq!(added, 2, "one note edge and the idea-level edge");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub fn add_same_question_edges(
    data: &mut GraphData,
    embedder: &dyn Embedder,
    parsed: &[ParsedNote],
    cfg: &QuestionConfig,
    now: i64,
) -> usize {
    let dim = embedder.dim();
    let mut m = Int8Matrix::new(dim);
    let mut owner: Vec<(usize, usize)> = Vec::new();
    for (ni, p) in parsed.iter().enumerate() {
        if cfg.ignore_folders.iter().any(|f| p.key.path().is_within(f)) {
            continue;
        }
        for (qi, q) in p.questions.iter().enumerate() {
            m.push(&embedder.embed(&q.anchor.exact));
            owner.push((ni, qi));
        }
    }
    let lists: Vec<Vec<(u32, f32)>> = (0..m.len())
        .map(|i| {
            let mine = owner.get(i).map(|o| o.0);
            m.top_k_where(i, cfg.top, |j| owner.get(j).map(|o| o.0) != mine)
        })
        .collect();
    // Best pair per pair of notes.
    let mut best: HashMap<(usize, usize), (usize, usize, f32)> = HashMap::new();
    for (i, list) in lists.iter().enumerate() {
        for (j, c) in list {
            let j = *j as usize;
            let mutual = lists
                .get(j)
                .is_some_and(|l| l.iter().any(|(x, _)| *x as usize == i));
            if !mutual || *c < cfg.min_cosine {
                continue;
            }
            let (Some(oi), Some(oj)) = (owner.get(i), owner.get(j)) else {
                continue;
            };
            let key = (oi.0.min(oj.0), oi.0.max(oj.0));
            let pair = if oi.0 <= oj.0 { (i, j) } else { (j, i) };
            let entry = best.entry(key).or_insert((pair.0, pair.1, *c));
            let order = c.total_cmp(&entry.2);
            if order.is_gt() || (order.is_eq() && pair < (entry.0, entry.1)) {
                *entry = (pair.0, pair.1, *c);
            }
        }
    }
    let mut keys: Vec<_> = best.into_iter().collect();
    keys.sort_by_key(|(k, _)| *k);
    let mut added = 0;
    for ((a, b), (qa, qb, c)) in keys {
        let (Some(pa), Some(pb)) = (parsed.get(a), parsed.get(b)) else {
            continue;
        };
        let evidence = [(pa, qa), (pb, qb)].map(|(p, q)| {
            owner
                .get(q)
                .and_then(|(_, qi)| p.questions.get(*qi))
                .map(|q| Evidence {
                    note: p.key.clone(),
                    block: q.block,
                    anchor: q.anchor.clone(),
                    cut: false,
                })
        });
        let [Some(ea), Some(eb)] = evidence else {
            continue;
        };
        let id = EdgeId::derive(EdgeType::SameQuestion, pa.key.as_str(), pb.key.as_str(), "");
        let mut e = Edge::new(
            EdgeType::SameQuestion,
            pa.node,
            pb.node,
            Origin::Computed,
            id,
        );
        e.weight = Weight::new(c);
        e.evidence = vec![ea.clone(), eb.clone()];
        e.at = now;
        e.basis = format!("{:016x}{:016x}", pa.hash, pb.hash);
        added += usize::from(data.add_edge(e));
        // The same pair at idea level, when both questions sit in ideas.
        let idea_node = |p: &ParsedNote, qid: usize| -> Option<(crate::NodeId, crate::IdeaId)> {
            let qi = p.questions.get(qid)?.idea?;
            data.ideas_of(p.node)
                .filter(|(_, i)| !i.bytes.is_empty())
                .nth(qi)
                .map(|(nid, i)| (nid, i.id.clone()))
        };
        let qia = owner.get(qa).map(|(_, qi)| *qi);
        let qib = owner.get(qb).map(|(_, qi)| *qi);
        if let (Some((na, ida)), Some((nb, idb))) = (
            qia.and_then(|x| idea_node(pa, x)),
            qib.and_then(|x| idea_node(pb, x)),
        ) {
            let key = if ida.as_str() <= idb.as_str() {
                format!("{ida}:{idb}")
            } else {
                format!("{idb}:{ida}")
            };
            let mut ie = Edge::new(
                EdgeType::SameQuestion,
                na,
                nb,
                Origin::Computed,
                EdgeId::derive(
                    EdgeType::SameQuestion,
                    pa.key.as_str(),
                    pb.key.as_str(),
                    &key,
                ),
            );
            ie.weight = Weight::new(c);
            ie.evidence = vec![ea.clone(), eb.clone()];
            ie.at = now;
            ie.basis = format!("{:016x}{:016x}", pa.hash, pb.hash);
            added += usize::from(data.add_edge(ie));
        }
    }
    added
}

/// The note keys of the two questions behind a same-question edge, for display.
#[must_use]
pub fn question_pair(edge: &Edge) -> Option<(&NoteKey, &str, &NoteKey, &str)> {
    match edge.evidence.as_slice() {
        [a, b] if edge.ty == EdgeType::SameQuestion => {
            Some((&a.note, a.quote(), &b.note, b.quote()))
        }
        _ => None,
    }
}
