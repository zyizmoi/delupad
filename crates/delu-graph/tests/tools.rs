//! The reader's tools and the proposal check, over a built synthetic vault.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::float_cmp,
    clippy::assert_is_empty,
    clippy::items_after_statements
)]

use delu_ai::{DailyBudget, MicroUsd};
use delu_embed::HashingEmbedder;
use delu_graph::{
    BuildConfig, BuildInput, CheckOutcome, Decisions, Denied, Dropped, EdgeType, NoteKey,
    RawRelation, RelationEvent, RelationGate, StemResolver, TextIndex, ToolBox, ToolRequest,
    ToolResponse, build_graph, check_read_only, check_relation, synthetic_key_of, synthetic_vault,
};

fn built() -> (delu_graph::SyntheticVault, delu_graph::PetGraphEngine) {
    let v = synthetic_vault(120, 3);
    let engine = {
        let resolver = StemResolver::new(v.notes.iter().map(|n| &n.key));
        let key_of = synthetic_key_of(&v);
        let emb = HashingEmbedder::new(128);
        build_graph(
            &BuildInput {
                notes: &v.notes,
                resolver: &resolver,
                annotations: &v.annotations,
                key_of: &key_of,
                decisions: &Decisions::default(),
                embedder: Some(&emb),
                now: 1_000,
            },
            &BuildConfig::default(),
        )
        .engine
    };
    (v, engine)
}

fn quote_of(text: &str) -> String {
    text.lines()
        .find(|l| l.split_whitespace().count() > 8 && !l.starts_with('#'))
        .unwrap()
        .split('.')
        .next()
        .unwrap()
        .trim()
        .to_owned()
        + "."
}

#[test]
fn tools_are_bounded_and_read_only() {
    let (v, engine) = built();
    let texts = TextIndex::new(&v.notes);
    let tools = ToolBox::new(&engine, &texts);
    let note = v.notes[0].key.clone();
    let ToolResponse::GraphNeighbours { hops } = tools.call(&ToolRequest::GraphNeighbours {
        note: note.clone(),
        types: vec![],
        depth: Some(9),
        limit: Some(999),
    }) else {
        panic!("wrong response")
    };
    assert!(hops.len() <= 20 && hops.iter().all(|h| h.depth <= 2));
    let ToolResponse::GraphPath { path } = tools.call(&ToolRequest::GraphPath {
        from: note.clone(),
        to: v.notes[1].key.clone(),
        types: vec![],
        max_hops: Some(50),
    }) else {
        panic!("wrong response")
    };
    assert!(path.is_none_or(|p| p.steps.len() <= 6));
    let ToolResponse::GraphSimilar { hits } =
        tools.call(&ToolRequest::GraphSimilar { note, k: Some(99) })
    else {
        panic!("wrong response")
    };
    assert!(hits.len() <= 10);
    assert!(
        hits.iter()
            .flat_map(|h| &h.quotes)
            .all(|q| q.exact.chars().count() <= 200)
    );
    let bad = tools.call(&ToolRequest::GraphNeighbours {
        note: NoteKey::new("nope.md").unwrap(),
        types: vec![],
        depth: None,
        limit: None,
    });
    assert!(matches!(bad, ToolResponse::Error { .. }));
}

#[test]
fn cypher_is_refused_without_the_capability_and_writes_are_refused_always() {
    let (v, engine) = built();
    let texts = TextIndex::new(&v.notes);
    let r = ToolBox::new(&engine, &texts).call(&ToolRequest::GraphCypher {
        query: "MATCH (n) RETURN n".into(),
    });
    assert!(matches!(r, ToolResponse::Error { .. }));
    for q in [
        "CREATE (n)",
        "match (n) set n.x=1",
        "MATCH (n) DETACH DELETE n",
        "CALL db.x()",
        "MERGE (a)",
    ] {
        assert!(check_read_only(q).is_err(), "{q}");
    }
    assert!(
        check_read_only("MATCH (n {name: 'set delete'}) RETURN n").is_ok(),
        "words inside strings are data"
    );
    let json = serde_json::to_string(&ToolRequest::GraphCypher { query: "x".into() }).unwrap();
    assert!(json.contains("\"tool\":\"graph_cypher\""));
}

#[test]
fn a_good_reply_becomes_a_proposal_and_every_bad_one_is_dropped() {
    let (v, engine) = built();
    let (a, b) = (v.notes[0].key.clone(), v.notes[1].key.clone());
    let (qa, qb) = (quote_of(&v.notes[0].text), quote_of(&v.notes[1].text));
    let texts = TextIndex::new(&v.notes);
    let good = RawRelation {
        relation: "supports".into(),
        from: Some("b".into()),
        quote_a: qa.clone(),
        quote_b: qb.clone(),
        reason: "Does the second note lean on the first?".into(),
        confidence: "high".into(),
    };
    let run = |r: &RawRelation| check_relation(&engine, &texts, &a, &b, r, "mock", "e1", 5);
    let CheckOutcome::Proposed(ev) = run(&good) else {
        panic!("should pass")
    };
    let RelationEvent::Proposed {
        a: first,
        b: second,
        evidence,
        reason,
        ty,
        ..
    } = *ev
    else {
        panic!()
    };
    assert_eq!(
        (first, second, ty),
        (b.clone(), a.clone(), EdgeType::Supports),
        "from b flips the direction"
    );
    assert_eq!(evidence.len(), 2);
    assert_eq!(
        reason.unwrap().as_str(),
        "Does the second note lean on the first?"
    );

    let with = |f: &dyn Fn(&mut RawRelation)| {
        let mut r = good.clone();
        f(&mut r);
        run(&r)
    };
    assert_eq!(
        with(&|r| r.quote_a = "words that are not there".into()),
        CheckOutcome::Dropped(Dropped::QuoteNotFound)
    );
    assert_eq!(
        with(&|r| r.quote_b = "x ".repeat(150)),
        CheckOutcome::Dropped(Dropped::QuoteNotFound)
    );
    assert_eq!(
        with(&|r| r.reason = "One. Two.\nThree.".into()),
        CheckOutcome::Dropped(Dropped::BadReason)
    );
    assert_eq!(
        with(&|r| r.reason = "a".repeat(141)),
        CheckOutcome::Dropped(Dropped::BadReason)
    );
    let q = qa.clone();
    assert_eq!(
        with(&|r| r.reason = format!("{q} indeed")),
        CheckOutcome::Dropped(Dropped::BadReason)
    );
    assert_eq!(
        with(&|r| r.confidence = "low".into()),
        CheckOutcome::Dropped(Dropped::LowConfidence)
    );
    assert_eq!(
        with(&|r| r.relation = "none".into()),
        CheckOutcome::Dropped(Dropped::NoRelation)
    );
    assert_eq!(
        with(&|r| r.relation = "contradicts".into()),
        CheckOutcome::Dropped(Dropped::NoRelation)
    );
}

#[test]
fn a_decided_pair_is_not_proposed_again() {
    let (v, engine) = built();
    let (a, b) = (v.notes[0].key.clone(), v.notes[1].key.clone());
    let texts = TextIndex::new(&v.notes);
    let raw = RawRelation {
        relation: "pulls_against".into(),
        from: None,
        quote_a: quote_of(&v.notes[0].text),
        quote_b: quote_of(&v.notes[1].text),
        reason: "Can both of these hold?".into(),
        confidence: "medium".into(),
    };
    let CheckOutcome::Proposed(ev) = check_relation(&engine, &texts, &a, &b, &raw, "mock", "e1", 5)
    else {
        panic!()
    };
    let engine = engine.with_decisions(Decisions::fold(&[*ev]));
    assert_eq!(
        check_relation(&engine, &texts, &a, &b, &raw, "mock", "e2", 6),
        CheckOutcome::Dropped(Dropped::AlreadyDecided)
    );
}

#[test]
fn the_gate_counts_per_hour_and_shares_the_daily_dollar_cap() {
    let mut gate = RelationGate::new(6);
    assert_eq!(gate.cap(), 6);
    let mut budget = DailyBudget::new(MicroUsd(1_000));
    for i in 0..6 {
        gate.try_start(i, 0, &budget, MicroUsd(10)).unwrap();
    }
    assert_eq!(
        gate.try_start(7, 0, &budget, MicroUsd(10)),
        Err(Denied::HourlyCap)
    );
    budget.record(0, MicroUsd(995));
    assert_eq!(
        gate.try_start(4_000_000, 0, &budget, MicroUsd(10)),
        Err(Denied::DailyBudget),
        "reader spending counts"
    );
    assert!(
        gate.try_start(4_000_000, 1, &budget, MicroUsd(10)).is_ok(),
        "a new day starts empty"
    );
    assert_eq!(RelationGate::new(99).cap(), 12);
    assert_eq!(RelationGate::new(0).cap(), 1);
}
