//! The Cypher adapter agrees with petgraph on the typed queries and answers Cypher.
#![cfg(feature = "relate")]
#![allow(clippy::unwrap_used)]

use delu_embed::HashingEmbedder;
use delu_graph::{
    BuildConfig, BuildInput, CypherValue, Decisions, GraphEngine, NeighbourQuery, PathQuery,
    RelateEngine, StemResolver, build_graph, synthetic_key_of, synthetic_vault,
};

#[test]
fn both_engines_agree_and_cypher_works() {
    let v = synthetic_vault(60, 2);
    let resolver = StemResolver::new(v.notes.iter().map(|n| &n.key));
    let key_of = synthetic_key_of(&v);
    let emb = HashingEmbedder::new(64);
    let built = build_graph(
        &BuildInput {
            notes: &v.notes,
            resolver: &resolver,
            annotations: &v.annotations,
            key_of: &key_of,
            decisions: &Decisions::default(),
            embedder: Some(&emb),
            now: 1,
        },
        &BuildConfig::default(),
    );
    let pet = built.engine.clone();
    let rel = RelateEngine::load(built.engine).unwrap();
    assert!(rel.capabilities().cypher && !pet.capabilities().cypher);
    let k = v.notes[0].key.clone();
    assert_eq!(
        pet.neighbours(&NeighbourQuery::new(k.clone())).unwrap(),
        rel.neighbours(&NeighbourQuery::new(k.clone())).unwrap()
    );
    let q = PathQuery::new(k, v.notes[7].key.clone());
    assert_eq!(pet.path(&q).unwrap(), rel.path(&q).unwrap());

    let n = rel
        .cypher("MATCH (n:Node {kind: 'Note'}) RETURN count(n) AS c")
        .unwrap();
    assert_eq!(n.rows[0][0], CypherValue::Int(60));
    let links = rel
        .cypher("MATCH (:Node)-[r:LINKS_TO]->(:Node) RETURN count(r)")
        .unwrap();
    let want = i64::try_from(
        pet.stats()
            .edges
            .get(&delu_graph::EdgeType::LinksTo)
            .copied()
            .unwrap_or(0),
    )
    .unwrap();
    assert_eq!(links.rows[0][0], CypherValue::Int(want));
    assert!(pet.cypher("MATCH (n) RETURN n").is_err());
    assert!(rel.cypher("MATCH (n) SET n.x = 1").is_err());
    assert!(rel.cypher("MATCH (a)-[*]->(b) RETURN b").is_err());
}
