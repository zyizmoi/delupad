//! The same library gives the same graph: building twice, or with the notes listed in another order
//! (a browser's storage lists them as it likes), gives the same relations and the same areas.

use delu_embed::HashingEmbedder;
use delu_graph::{
    BuildConfig, BuildInput, Decisions, GraphEngine, NoteSource, StemResolver, build_graph,
    synthetic_vault,
};

/// The sorted edge ids and the stats of one build.
fn shape(notes: &[NoteSource]) -> (Vec<String>, usize, usize) {
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let embedder = HashingEmbedder::new(64);
    let decisions = Decisions::default();
    let built = build_graph(
        &BuildInput {
            notes,
            resolver: &resolver,
            annotations: &[],
            key_of: &|_| None,
            decisions: &decisions,
            embedder: Some(&embedder),
            now: 0,
        },
        &BuildConfig::default(),
    );
    let mut ids: Vec<String> = built
        .engine
        .data()
        .edges()
        .iter()
        .map(|e| format!("{:?}", e.id))
        .collect();
    ids.sort();
    let stats = built.engine.stats();
    (ids, stats.areas, stats.notes)
}

#[test]
fn building_twice_gives_the_same_graph() {
    let v = synthetic_vault(240, 5);
    assert_eq!(shape(&v.notes), shape(&v.notes));
}

#[test]
fn the_order_the_notes_are_listed_in_does_not_change_the_graph() {
    let v = synthetic_vault(240, 5);
    let mut reversed = v.notes.clone();
    reversed.reverse();
    let mut rotated = v.notes.clone();
    rotated.rotate_left(97);
    let base = shape(&v.notes);
    assert_eq!(base, shape(&reversed), "reversed");
    assert_eq!(base, shape(&rotated), "rotated");
}
