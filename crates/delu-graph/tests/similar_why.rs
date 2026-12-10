//! A computed Similar edge explains itself from note text, without storing the quotes.
#![allow(clippy::unwrap_used, clippy::many_single_char_names)]

use delu_annot::Anchor;
use delu_embed::HashingEmbedder;
use delu_graph::{
    Edge, EdgeId, EdgeType, EmbeddedNote, ExtractConfig, GraphData, GraphEngine, NoteKey,
    NoteSource, Origin, PetGraphEngine, QuoteView, SimilarConfig, SimilarityIndex, StemResolver,
    TextIndex, embed_notes, ingest,
};

const DIM: usize = 64;

const A: &str = "The cost of each space is folded into rents and paid by everyone in the city.";
const B: &str = "Free parking is a subsidy paid by everyone through the rents of the city.";

fn similar_graph() -> (PetGraphEngine, NoteSource, NoteSource, SimilarityIndex) {
    let notes = vec![
        NoteSource::new(NoteKey::new("a.md").unwrap(), A),
        NoteSource::new(NoteKey::new("b.md").unwrap(), B),
        NoteSource::new(
            NoteKey::new("c.md").unwrap(),
            "A bicycle recipe needs flour, a saddle and a sourdough starter.",
        ),
    ];
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut data = GraphData::default();
    let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut data);
    let embedded: Vec<EmbeddedNote> = embed_notes(&HashingEmbedder::new(DIM), &parsed, None);
    let rows: Vec<(delu_graph::NodeId, EmbeddedNote)> =
        parsed.iter().map(|p| p.node).zip(embedded).collect();
    let config = SimilarConfig {
        pcs_removed: 0,
        min_cosine: 0.0,
        ..SimilarConfig::default()
    };
    let index = SimilarityIndex::build(rows, DIM, config);
    assert!(!index.pairs().is_empty(), "fixture needs a similar edge");
    index.add_edges(&mut data, 10, &|_, _| String::new());
    (
        PetGraphEngine::new(data).with_similarity(index.clone()),
        notes[0].clone(),
        notes[1].clone(),
        index,
    )
}

#[test]
fn a_similar_edge_answers_why_with_its_best_pair() {
    let (engine, a, b, _) = similar_graph();
    let id = EdgeId::derive(EdgeType::SimilarTo, a.key.as_str(), b.key.as_str(), "");
    let sources = [a.clone(), b.clone()];
    let texts = TextIndex::new(&sources);
    let quotes = engine.evidence(&id, &texts);
    assert_eq!(quotes.len(), 2, "one passage from each note");
    assert!(quotes.iter().all(|q| !q.exact.is_empty()));
    assert!(quotes.iter().any(|q| q.note == a.key));
    assert!(quotes.iter().any(|q| q.note == b.key));
    assert!(
        quotes.iter().any(|q| q.exact.contains("rents")),
        "the passage is grounded in the writer's words: {quotes:?}"
    );
}

#[test]
fn stored_quotes_win_when_the_edge_has_them() {
    let mut data = GraphData::default();
    let a = data.add_note(NoteKey::new("a.md").unwrap(), "A", 4, 1, false);
    let b = data.add_note(NoteKey::new("b.md").unwrap(), "B", 4, 2, false);
    let id = EdgeId::derive(EdgeType::PullsAgainst, "a.md", "b.md", "anchors");
    let mut edge = Edge::new(EdgeType::PullsAgainst, a, b, Origin::Authored, id.clone());
    let stored = QuoteView {
        note: NoteKey::new("a.md").unwrap(),
        block: 1,
        exact: "a stored quote".into(),
        cut: false,
    };
    edge.evidence.push(delu_graph::Evidence {
        note: stored.note.clone(),
        block: stored.block,
        anchor: Anchor {
            exact: stored.exact.clone(),
            prefix: String::new(),
            suffix: String::new(),
            start: 0,
            end: stored.exact.len(),
            block_hash: None,
        },
        cut: false,
    });
    data.add_edge(edge);
    let engine = PetGraphEngine::new(data);
    let texts: std::collections::HashMap<NoteKey, String> = std::collections::HashMap::new();
    assert_eq!(engine.evidence(&id, &texts), vec![stored]);
}
