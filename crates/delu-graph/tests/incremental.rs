//! Updating a similarity index in place gives what a full build gives for the same vectors.

use delu_embed::{Embedder, HashingEmbedder};
use delu_graph::{
    EmbeddedNote, ExtractConfig, GraphData, NodeId, NoteSource, RankMode, SimilarConfig,
    SimilarityBuilder, SimilarityIndex, StemResolver, embed_notes, ingest, synthetic_vault,
};

const DIM: usize = 64;

fn rows(notes: &[NoteSource]) -> Vec<(NodeId, EmbeddedNote)> {
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut data = GraphData::default();
    let parsed = ingest(notes, &resolver, &ExtractConfig::default(), 0, &mut data);
    let embedded = embed_notes(&HashingEmbedder::new(DIM), &parsed, None);
    parsed.iter().map(|p| p.node).zip(embedded).collect()
}

fn same_index(a: &SimilarityIndex, b: &SimilarityIndex, nodes: &[NodeId]) {
    assert_eq!(a.pairs(), b.pairs(), "the edges differ");
    assert_eq!(a.indexed_notes(), b.indexed_notes());
    for n in nodes {
        assert_eq!(
            a.neighbours(*n),
            b.neighbours(*n),
            "neighbours of {n:?} differ"
        );
    }
    for w in nodes.windows(2) {
        for mode in [RankMode::Raw, RankMode::Centred, RankMode::Csls] {
            assert_eq!(a.score(w[0], w[1], mode), b.score(w[0], w[1], mode));
        }
    }
}

fn edited(notes: &[NoteSource], edits: &[(usize, String)]) -> Vec<NoteSource> {
    let mut out = notes.to_vec();
    for (i, text) in edits {
        out[*i] = NoteSource::new(out[*i].key.clone(), text.clone());
    }
    out
}

#[test]
fn delu_update_in_place_equals_a_full_build_with_the_same_centring() {
    let n = 400;
    let v = synthetic_vault(n, 11);
    let before = rows(&v.notes);
    let mut index = SimilarityIndex::build(before.clone(), DIM, SimilarConfig::default());
    // One note takes another's text, one is emptied, one is a small tweak, one is moved across topics.
    let edits = vec![
        (3, v.notes[250].text.clone()),
        (77, String::new()),
        (
            150,
            format!("{} Also, one more sentence about rents.", v.notes[150].text),
        ),
        (399, v.notes[1].text.clone()),
    ];
    let after_notes = edited(&v.notes, &edits);
    let after = rows(&after_notes);
    let changes: Vec<_> = edits.iter().map(|(i, _)| after[*i].clone()).collect();
    let stats = index.update(changes, &|_, _| false);
    assert_eq!(stats.notes, 4);
    assert!(
        stats.rescanned >= 4 && stats.rescanned < n,
        "rescanned {}",
        stats.rescanned
    );
    let full = SimilarityBuilder::with_centring(
        after.clone(),
        DIM,
        SimilarConfig::default(),
        index.centring().clone(),
    )
    .run();
    let nodes: Vec<NodeId> = after.iter().map(|(n, _)| *n).collect();
    assert!(!full.pairs().is_empty(), "the check needs edges to compare");
    same_index(&index, &full, &nodes);
    assert_eq!(index.edits_since_fit(), 4);
}

#[test]
fn delu_update_one_note_at_a_time_and_with_a_dismissed_pair_equals_a_full_build() {
    let v = synthetic_vault(300, 5);
    let mut index = SimilarityIndex::build(rows(&v.notes), DIM, SimilarConfig::default());
    let first = index.pairs().first().copied();
    let skip_pair = first.map(|p| (p.a, p.b));
    let skip = move |a: NodeId, b: NodeId| {
        skip_pair.is_some_and(|(x, y)| (a, b) == (x, y) || (a, b) == (y, x))
    };
    let mut notes = v.notes.clone();
    for step in 0..6_usize {
        let i = (step * 53 + 7) % notes.len();
        let donor = (i * 17 + 31) % notes.len();
        notes = edited(
            &notes,
            &[(
                i,
                format!(
                    "{}\n\n{}",
                    notes[donor].text, "A new paragraph about parking permits."
                ),
            )],
        );
        let now = rows(&notes);
        index.update(vec![now[i].clone()], &skip);
        let full = SimilarityBuilder::with_centring(
            now.clone(),
            DIM,
            SimilarConfig::default(),
            index.centring().clone(),
        )
        .run_skipping(&skip);
        let ids: Vec<NodeId> = now.iter().map(|(n, _)| *n).collect();
        same_index(&index, &full, &ids);
    }
    if let Some((a, b)) = skip_pair {
        assert!(
            !index.pairs().iter().any(|p| (p.a, p.b) == (a, b)),
            "a dismissed pair stays out"
        );
    }
}

#[test]
fn delu_an_update_with_no_changes_only_selects_again() {
    let v = synthetic_vault(120, 3);
    let mut index = SimilarityIndex::build(rows(&v.notes), DIM, SimilarConfig::default());
    let pairs = index.pairs().to_vec();
    let stats = index.update(Vec::new(), &|_, _| false);
    assert_eq!(
        (stats.notes, stats.rescanned, stats.added, stats.removed),
        (0, 0, 0, 0)
    );
    assert_eq!(index.pairs(), pairs.as_slice());
    assert!(!index.needs_refit());
}

#[test]
fn delu_an_unknown_node_is_ignored_and_refit_is_asked_for_after_many_edits() {
    let v = synthetic_vault(100, 9);
    let before = rows(&v.notes);
    let mut index = SimilarityIndex::build(before.clone(), DIM, SimilarConfig::default());
    let mut ghosts = GraphData::default();
    let mut ghost = None;
    for i in 0..300 {
        let key = delu_graph::NoteKey::new(format!("g{i}.md")).unwrap();
        ghost = Some(ghosts.add_note(key, "g", 1, 1, false));
    }
    let ghost = ghost.unwrap();
    let stats = index.update(vec![(ghost, before[0].1.clone())], &|_, _| false);
    assert_eq!(stats.notes, 0);
    for i in 0..40 {
        index.update(vec![before[i % 100].clone()], &|_, _| false);
    }
    assert!(index.needs_refit(), "{} edits", index.edits_since_fit());
    let _ = HashingEmbedder::new(DIM).dim();
}
