//! A tension is two grounded passages, not every edge named `pulls_against`.
#![allow(clippy::unwrap_used, clippy::many_single_char_names)]

use delu_annot::Anchor;
use delu_graph::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, GraphEngine, NeighbourQuery, NoteKey, Origin,
    PetGraphEngine, Status, TensionQuery,
};

fn quote(note: &str, text: &str) -> Evidence {
    Evidence {
        note: NoteKey::new(note).unwrap(),
        block: 0,
        anchor: Anchor {
            exact: text.into(),
            prefix: String::new(),
            suffix: String::new(),
            start: 0,
            end: text.len(),
            block_hash: None,
        },
        cut: false,
    }
}

fn with_edge(
    status: Status,
    evidence: Vec<Evidence>,
    key: Option<&str>,
) -> (PetGraphEngine, EdgeId) {
    let mut data = GraphData::default();
    let a = data.add_note(NoteKey::new("a.md").unwrap(), "A", 4, 1, false);
    let b = data.add_note(NoteKey::new("b.md").unwrap(), "B", 4, 2, false);
    let id = EdgeId::derive(EdgeType::PullsAgainst, "a.md", "b.md", "");
    let mut edge = Edge::new(EdgeType::PullsAgainst, a, b, Origin::Authored, id.clone());
    edge.status = status;
    edge.evidence = evidence;
    edge.key = key.map(str::to_owned);
    data.add_edge(edge);
    (PetGraphEngine::new(data), id)
}

#[test]
fn a_named_pull_against_is_not_a_tension() {
    let (engine, _) = with_edge(Status::Live, Vec::new(), Some("contradicts"));
    assert!(
        engine
            .tensions(&TensionQuery::default())
            .unwrap()
            .is_empty(),
        "a named relation has no passages to show"
    );
    let hops = engine
        .neighbours(&NeighbourQuery::new(NoteKey::new("a.md").unwrap()))
        .unwrap();
    assert_eq!(hops.len(), 1, "it stays visible as a relation");
}

#[test]
fn a_proposal_is_not_a_tension_until_confirmed() {
    let evidence = vec![
        quote("a.md", "parking is free at the point of use"),
        quote("b.md", "parking is paid for by everyone"),
    ];
    let (engine, _) = with_edge(Status::Proposed, evidence.clone(), None);
    assert!(
        engine
            .tensions(&TensionQuery::default())
            .unwrap()
            .is_empty(),
        "an unconfirmed proposal stays in the Proposed queue"
    );
    let query = TensionQuery {
        include_proposed: true,
        ..TensionQuery::default()
    };
    let found = engine.tensions(&query).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].edge.quotes,
        evidence
            .iter()
            .map(|e| delu_graph::QuoteView {
                note: e.note.clone(),
                block: e.block,
                exact: e.anchor.exact.clone(),
                cut: e.cut,
            })
            .collect::<Vec<_>>()
    );

    let (confirmed, _) = with_edge(Status::Confirmed, evidence, None);
    assert_eq!(
        confirmed.tensions(&TensionQuery::default()).unwrap().len(),
        1
    );
}
