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
        gate.try_start(i, 1, 0, &budget, MicroUsd(10)).unwrap();
    }
    assert_eq!(
        gate.try_start(7, 1, 0, &budget, MicroUsd(10)),
        Err(Denied::HourlyCap)
    );
    budget.record(0, MicroUsd(995));
    assert_eq!(
        gate.try_start(4_000_000, 1, 0, &budget, MicroUsd(10)),
        Err(Denied::DailyBudget),
        "reader spending counts"
    );
    assert!(
        gate.try_start(4_000_000, 1, 1, &budget, MicroUsd(10))
            .is_ok(),
        "a new day starts empty"
    );
    assert_eq!(RelationGate::new(99).cap(), 12);
    assert_eq!(RelationGate::new(0).cap(), 1);
}

#[test]
fn the_gate_counts_pairs_and_is_filled_again_after_a_restart() {
    let budget = DailyBudget::new(MicroUsd(1_000_000));
    let now = 10_000_000;
    let mut gate = RelationGate::new(6);
    gate.restore(now, now - 1_000, 5);
    gate.restore(now, now - 1_000, 5); // the same call, read again
    gate.restore(now, now - 3_600_000, 5); // over an hour old
    gate.restore(now, now + 1_000, 5); // dated after now
    assert_eq!(gate.used(now), 5);
    assert_eq!(
        gate.try_start(now, 2, 0, &budget, MicroUsd(10)),
        Err(Denied::HourlyCap),
        "two pairs do not fit in the one left"
    );
    gate.try_start(now, 1, 0, &budget, MicroUsd(10)).unwrap();
    assert_eq!(gate.used(now), 6);
    gate.release(now);
    assert_eq!(gate.used(now), 5, "a call that never left is not counted");
}

fn idea_engine(
    notes: Vec<(String, String)>,
    decisions: &Decisions,
) -> (Vec<delu_graph::NoteSource>, delu_graph::PetGraphEngine) {
    let notes: Vec<delu_graph::NoteSource> = notes
        .into_iter()
        .map(|(k, t)| delu_graph::NoteSource::new(NoteKey::new(&k).unwrap(), t))
        .collect();
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let emb = HashingEmbedder::new(128);
    let engine = build_graph(
        &BuildInput {
            notes: &notes,
            resolver: &resolver,
            annotations: &[],
            key_of: &|_| None,
            decisions,
            embedder: Some(&emb),
            now: 1_000,
        },
        &BuildConfig::default(),
    )
    .engine;
    (notes, engine)
}

/// Slice 5: a valid reply logs idea refs and a `p:` basis of the idea hashes.
#[test]
fn idea_pair_reply_logs_refs_and_passage_basis() {
    let qa = "Parking mandates are a hidden tax on every renter in the city.";
    let qb = "Minimum lot sizes are the same trick applied to houses.";
    let (notes, engine) = idea_engine(
        vec![
            ("a.md".into(), format!("# A\n\n{qa}\n")),
            ("b.md".into(), format!("# B\n\n{qb}\n")),
        ],
        &Decisions::default(),
    );
    let texts = TextIndex::new(&notes);
    let (a, b) = (NoteKey::new("a.md").unwrap(), NoteKey::new("b.md").unwrap());
    let raw = RawRelation {
        relation: "supports".into(),
        from: Some("a".into()),
        quote_a: qa.into(),
        quote_b: qb.into(),
        reason: "Does the second note lean on the first?".into(),
        confidence: "high".into(),
    };
    let CheckOutcome::Proposed(ev) = check_relation(&engine, &texts, &a, &b, &raw, "mock", "e1", 5)
    else {
        panic!("should pass")
    };
    let RelationEvent::Proposed {
        a_idea,
        b_idea,
        basis,
        ..
    } = *ev
    else {
        panic!()
    };
    let (Some(ra), Some(rb)) = (a_idea, b_idea) else {
        panic!("refs attached")
    };
    assert_eq!(basis, format!("p:{:016x}{:016x}", ra.hash, rb.hash));
}

/// Slice 5: a quote found in the note but outside every idea (here: the heading)
/// is dropped, even though it grounds to a block.
#[test]
fn quote_outside_idea_range_is_dropped() {
    let (notes, engine) = idea_engine(
        vec![
            (
                "a.md".into(),
                "# Parking mandates are a hidden tax heading\n\nBody paragraph with enough words to make an idea here.\n".into(),
            ),
            (
                "b.md".into(),
                "# B\n\nMinimum lot sizes are the same trick applied to houses here.\n".into(),
            ),
        ],
        &Decisions::default(),
    );
    let texts = TextIndex::new(&notes);
    let (a, b) = (NoteKey::new("a.md").unwrap(), NoteKey::new("b.md").unwrap());
    let raw = RawRelation {
        relation: "supports".into(),
        from: Some("a".into()),
        quote_a: "Parking mandates are a hidden tax heading".into(),
        quote_b: "Minimum lot sizes are the same trick applied to houses here.".into(),
        reason: "Does the second note lean on the first?".into(),
        confidence: "high".into(),
    };
    assert_eq!(
        check_relation(&engine, &texts, &a, &b, &raw, "mock", "e1", 5),
        CheckOutcome::Dropped(Dropped::QuoteNotFound)
    );
}

/// Slice 5: a dismissed idea pair is not re-proposed from the same basis, but is
/// once the idea text (hence its hash and the basis) has changed.
#[test]
fn dismissed_idea_pair_blocks_until_its_basis_changes() {
    use delu_annot::Anchor;
    use delu_graph::{Actor, IdeaRef};
    let qa = "Parking mandates are a hidden tax on every renter in the city.";
    let qb = "Minimum lot sizes are the same trick applied to houses.";
    let mk_notes = |qa: &str| {
        vec![
            ("a.md".to_string(), format!("# A\n\n{qa}\n")),
            ("b.md".to_string(), format!("# B\n\n{qb}\n")),
        ]
    };
    let (_n, engine0) = idea_engine(mk_notes(qa), &Decisions::default());
    let data0 = engine0.data();
    let idea_of = |d: &delu_graph::GraphData, key: &str| {
        let note = d.note_id(&NoteKey::new(key).unwrap()).unwrap();
        d.ideas_of(note).next().unwrap().1.clone()
    };
    let (ia, ib) = (idea_of(data0, "a.md"), idea_of(data0, "b.md"));
    let mref = |note: &str, i: &delu_graph::IdeaNode| IdeaRef {
        note: NoteKey::new(note).unwrap(),
        id: i.id.clone(),
        hash: i.hash,
        anchor: Anchor {
            exact: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            start: 0,
            end: 0,
            block_hash: None,
        },
        heading: String::new(),
    };
    let edge_id = delu_graph::EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
    let dismissed = RelationEvent::Dismissed {
        eid: "d1".into(),
        edge: edge_id,
        ty: EdgeType::Supports,
        a: NoteKey::new("a.md").unwrap(),
        b: NoteKey::new("b.md").unwrap(),
        a_idea: Some(mref("a.md", &ia)),
        b_idea: Some(mref("b.md", &ib)),
        basis: format!("p:{:016x}{:016x}", ia.hash, ib.hash),
        by: Actor::User,
        at: 1,
    };
    let decisions = Decisions::fold(&[dismissed]);
    let raw = RawRelation {
        relation: "supports".into(),
        from: Some("a".into()),
        quote_a: qa.into(),
        quote_b: qb.into(),
        reason: "Does the second note lean on the first?".into(),
        confidence: "high".into(),
    };
    let (notes, engine) = idea_engine(mk_notes(qa), &decisions);
    let texts = TextIndex::new(&notes);
    let (a, b) = (notes[0].key.clone(), notes[1].key.clone());
    assert_eq!(
        check_relation(&engine, &texts, &a, &b, &raw, "mock", "e2", 5),
        CheckOutcome::Dropped(Dropped::AlreadyDecided),
        "same basis stays dismissed"
    );
    let qa2 = "Parking mandates are a hidden tax on every renter in the whole country.";
    let (notes2, engine2) = idea_engine(mk_notes(qa2), &decisions);
    let texts2 = TextIndex::new(&notes2);
    let raw2 = RawRelation {
        quote_a: qa2.into(),
        ..raw.clone()
    };
    let out = check_relation(&engine2, &texts2, &a, &b, &raw2, "mock", "e3", 6);
    assert!(
        matches!(out, CheckOutcome::Proposed(_)),
        "changed basis lapses: {out:?}"
    );
}

/// S5-1 (review round 4): a half-scoped pair (one note has ideas, the other none)
/// lapses by its note-level basis like any note-level decision.
#[test]
fn half_scoped_dismissal_lapses_on_note_basis_change() {
    use delu_graph::Actor;
    let qa = "Parking mandates are a hidden tax on every renter in the city.";
    let code_b = "fn lot() { return minimum; }";
    let mk = |code: &str| {
        vec![
            ("a.md".to_string(), format!("# A\n\n{qa}\n")),
            ("b.md".to_string(), format!("# B\n\n```rust\n{code}\n```\n")),
        ]
    };
    let (notes, engine) = idea_engine(mk(code_b), &Decisions::default());
    let texts = TextIndex::new(&notes);
    let (a, b) = (notes[0].key.clone(), notes[1].key.clone());
    let raw = RawRelation {
        relation: "supports".into(),
        from: Some("a".into()),
        quote_a: qa.into(),
        quote_b: code_b.into(),
        reason: "Does the second note lean on the first?".into(),
        confidence: "high".into(),
    };
    let CheckOutcome::Proposed(ev) = check_relation(&engine, &texts, &a, &b, &raw, "mock", "e1", 5)
    else {
        panic!("half-scoped proposal passes")
    };
    let RelationEvent::Proposed {
        a_idea,
        b_idea,
        basis,
        edge,
        ..
    } = &*ev
    else {
        panic!()
    };
    assert!(a_idea.is_some() && b_idea.is_none(), "half-scoped refs");
    assert!(!basis.starts_with("p:"), "note-level basis: {basis}");
    let dismissed = RelationEvent::Dismissed {
        eid: "d1".into(),
        edge: edge.clone(),
        ty: EdgeType::Supports,
        a: a.clone(),
        b: b.clone(),
        a_idea: a_idea.clone(),
        b_idea: None,
        basis: basis.clone(),
        by: Actor::User,
        at: 2,
    };
    let decisions = Decisions::fold(&[(*ev).clone(), dismissed]);
    let (notes2, engine2) = idea_engine(mk(code_b), &decisions);
    let texts2 = TextIndex::new(&notes2);
    assert_eq!(
        check_relation(&engine2, &texts2, &a, &b, &raw, "mock", "e2", 6),
        CheckOutcome::Dropped(Dropped::AlreadyDecided),
        "same note basis stays dismissed"
    );
    let (notes3, engine3) = idea_engine(mk("fn lot() { return maximum; }"), &decisions);
    let texts3 = TextIndex::new(&notes3);
    let raw3 = RawRelation {
        quote_b: "fn lot() { return maximum; }".into(),
        ..raw.clone()
    };
    assert!(
        matches!(
            check_relation(&engine3, &texts3, &a, &b, &raw3, "mock", "e3", 7),
            CheckOutcome::Proposed(_)
        ),
        "changed note basis lapses the half-scoped dismissal"
    );
}
