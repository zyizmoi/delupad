//! Slice 3 of graph-idea-nodes: the decision log carries idea refs (`a_idea`/`b_idea`)
//! without moving the note-level fact. Old lines read as note-level; new lines round-trip;
//! a rename rewrites refs at fold time; a dismissal lapses when its basis changes.

use delu_annot::Anchor;
use delu_graph::{
    Actor, ConfirmRequest, Decisions, EdgeId, EdgeType, GraphStore, IdeaId, IdeaRef, NoteKey,
    PlaceNote, Places, RelationEvent, Status, StemResolver, Wrote, confirm_relation, merge_logs,
    parse_log, to_log,
};
use delu_ports::{MemoryVault, Vault};
use futures::executor::block_on;

fn k(p: &str) -> NoteKey {
    NoteKey::new(p).expect("key")
}

fn idea_ref(note: &str, seed: u64) -> IdeaRef {
    IdeaRef {
        note: k(note),
        id: IdeaId::derive(&k(note), seed, 0),
        hash: seed,
        anchor: Anchor {
            exact: "quoted words from the note".into(),
            prefix: String::new(),
            suffix: String::new(),
            start: 0,
            end: 26,
            block_hash: None,
        },
        heading: "The bill".into(),
    }
}

fn edge() -> EdgeId {
    EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "")
}

fn proposed(eid: &str, at: i64, basis: &str, a: IdeaRef, b: IdeaRef) -> RelationEvent {
    RelationEvent::Proposed {
        eid: eid.into(),
        edge: edge(),
        ty: EdgeType::Supports,
        a: k("a.md"),
        b: k("b.md"),
        a_idea: Some(a),
        b_idea: Some(b),
        evidence: vec![],
        by: Actor::Ai,
        model: Some("mock".into()),
        reason: None,
        confidence: delu_graph::Weight::new(0.8),
        basis: basis.into(),
        at,
    }
}

#[test]
fn old_lines_read_as_note_level() {
    let line = r#"{"ev":"dismissed","eid":"e1","edge":"x","type":"supports","a":"a.md","b":"b.md","basis":"p:1","by":"user","at":5}"#;
    let parsed = parse_log(line);
    assert_eq!(parsed.events.len(), 1);
    assert!(parsed.events[0].a_idea().is_none());
    assert!(parsed.events[0].b_idea().is_none());
    // A None ref is not written at all, so an older Delu sees today's line shape.
    let ev = RelationEvent::Dismissed {
        eid: "e2".into(),
        edge: edge(),
        ty: EdgeType::Supports,
        a: k("a.md"),
        b: k("b.md"),
        a_idea: None,
        b_idea: None,
        basis: "p:1".into(),
        by: Actor::User,
        at: 6,
    };
    let out = to_log(&[ev]).expect("log");
    assert!(!out.contains("a_idea"), "{out}");
}

#[test]
fn new_lines_round_trip_with_refs() {
    let ev = proposed("e1", 5, "p:aaa", idea_ref("a.md", 11), idea_ref("b.md", 22));
    let text = to_log(std::slice::from_ref(&ev)).expect("log");
    assert!(text.contains("a_idea"), "{text}");
    let parsed = parse_log(&text);
    assert_eq!(parsed.events, vec![ev]);
}

#[test]
fn merge_keeps_refs() {
    let a = proposed("e1", 1, "p:1", idea_ref("a.md", 11), idea_ref("b.md", 22));
    let b = proposed("e2", 2, "p:1", idea_ref("a.md", 33), idea_ref("b.md", 44));
    let la = to_log(&[a]).expect("log");
    let lb = to_log(&[b]).expect("log");
    let merged = merge_logs(&la, &lb).expect("merge");
    let parsed = parse_log(&merged);
    assert_eq!(parsed.events.len(), 2);
    assert!(parsed.events.iter().all(|e| e.a_idea().is_some()));
    assert_eq!(merge_logs(&merged, &lb).expect("merge"), merged);
}

#[test]
fn dismissal_lapses_when_basis_changes_and_pairs_stay_scoped() {
    let (ra1, rb1) = (idea_ref("a.md", 11), idea_ref("b.md", 22));
    let (ra2, rb2) = (idea_ref("a.md", 33), idea_ref("b.md", 44));
    let events = vec![
        proposed("e1", 1, "p:aaa", ra1.clone(), rb1.clone()),
        RelationEvent::Dismissed {
            eid: "e2".into(),
            edge: edge(),
            ty: EdgeType::Supports,
            a: k("a.md"),
            b: k("b.md"),
            a_idea: Some(ra1.clone()),
            b_idea: Some(rb1.clone()),
            basis: "p:aaa".into(),
            by: Actor::User,
            at: 2,
        },
        // A different idea pair of the same notes is its own record.
        proposed("e3", 3, "p:bbb", ra2.clone(), rb2.clone()),
    ];
    let d = Decisions::fold(&events);
    assert_eq!(d.for_edge(&edge()).len(), 2);
    assert_eq!(
        d.get_idea(&edge(), &ra1.id, &rb1.id).map(|x| x.status),
        Some(Status::Dismissed)
    );
    assert_eq!(
        d.get_idea(&edge(), &ra2.id, &rb2.id).map(|x| x.status),
        Some(Status::Proposed)
    );
    // The same pair proposed again from changed text: the dismissal has lapsed.
    let mut events2 = events.clone();
    events2.push(proposed("e4", 4, "p:ccc", ra1.clone(), rb1.clone()));
    let d2 = Decisions::fold(&events2);
    assert_eq!(
        d2.get_idea(&edge(), &ra1.id, &rb1.id).map(|x| x.status),
        Some(Status::Proposed)
    );
}

#[test]
fn rename_rewrites_refs_at_fold() {
    let ra = idea_ref("a.md", 11);
    let rb = idea_ref("b.md", 22);
    let ev = proposed("e1", 1, "p:aaa", ra.clone(), rb.clone());
    let places = Places::default().reconcile(
        &[PlaceNote {
            path: "a.md",
            id: Some("x"),
            hash: 1,
        }],
        ["a.md"],
    );
    let places = places.reconcile(
        &[PlaceNote {
            path: "Essays/a.md",
            id: Some("x"),
            hash: 1,
        }],
        [],
    );
    let moved = Decisions::fold(&[ev]).follow(&places);
    let new_edge = EdgeId::derive(EdgeType::Supports, "Essays/a.md", "b.md", "");
    let d = moved
        .get_idea(&new_edge, &ra.id, &rb.id)
        .expect("decision followed the rename");
    assert_eq!(
        d.a_idea.as_ref().map(|r| r.note.as_str()),
        Some("Essays/a.md")
    );
    assert_eq!(d.a.as_str(), "Essays/a.md");
}

#[test]
fn confirmed_with_refs_writes_the_same_frontmatter_key() {
    let vault = MemoryVault::new();
    let (a, b) = (k("Essay.md"), k("Lots.md"));
    block_on(vault.write(a.path(), b"---\nstatus: draft\n---\nBody\n")).expect("write");
    let r = StemResolver::new([&a, &b].into_iter());
    let ra = idea_ref("Essay.md", 11);
    let rb = idea_ref("Lots.md", 22);
    let req = ConfirmRequest {
        edge: EdgeId::derive(EdgeType::Supports, "Essay.md", "Lots.md", ""),
        ty: EdgeType::Supports,
        a: a.clone(),
        b: b.clone(),
        from_note: a.clone(),
        eid: "e1".into(),
        a_idea: Some(ra.clone()),
        b_idea: Some(rb),
        now: 5,
    };
    let done =
        block_on(confirm_relation(&vault, &GraphStore::new(&vault), &r, &req)).expect("confirm");
    let text = String::from_utf8(block_on(vault.read(a.path())).expect("read")).expect("utf8");
    assert_eq!(
        text,
        "---\nstatus: draft\nsupports:\n  - \"[[Lots]]\"\n---\nBody\n"
    );
    match &done.event {
        RelationEvent::Confirmed { a_idea, wrote, .. } => {
            assert_eq!(a_idea.as_ref().map(|x| x.id.clone()), Some(ra.id));
            assert_eq!(wrote.key, "supports");
        }
        other => panic!("expected confirmed, got {other:?}"),
    }
    // The written record is unchanged in shape: note, key, target only.
    let _wrote = Wrote {
        note: a,
        key: "supports".into(),
        target: "Lots".into(),
    };
}

/// M1 (review round 1): after a rename, a decision is still found by the ids the
/// rebuild produces: refs re-keyed to the new path pair by text hash and keep ids.
#[test]
fn decision_found_by_rebuilt_ids_after_rename() {
    use delu_graph::{ExtractConfig, GraphData, StemResolver, ingest_with_previous};
    use std::collections::HashMap;
    let text_a = "# A\n\nParking mandates are a hidden tax on every renter in the city today.\n";
    let notes1 = vec![
        delu_graph::NoteSource::new(k("a.md"), text_a),
        delu_graph::NoteSource::new(
            k("b.md"),
            "# B\n\nMinimum lot sizes are the same trick here.\n",
        ),
    ];
    let resolver1 = StemResolver::new(notes1.iter().map(|n| &n.key));
    let mut g1 = GraphData::default();
    let parsed1 = ingest_with_previous(
        &notes1,
        &resolver1,
        &ExtractConfig::default(),
        0,
        &mut g1,
        &HashMap::new(),
    );
    let draft_a = parsed1[0].ideas[0].clone();
    let ref_a = delu_graph::idea_ref(
        &k("a.md"),
        g1.ideas_of(parsed1[0].node)
            .next()
            .expect("idea")
            .1
            .id
            .clone(),
        &draft_a,
        text_a,
        "",
    );
    let ev = proposed("e1", 1, "p:x", ref_a.clone(), idea_ref("b.md", 5));
    let places = Places::default()
        .reconcile(
            &[PlaceNote {
                path: "a.md",
                id: Some("x"),
                hash: 1,
            }],
            ["a.md"],
        )
        .reconcile(
            &[PlaceNote {
                path: "Essays/a.md",
                id: Some("x"),
                hash: 1,
            }],
            [],
        );
    let moved = Decisions::fold(&[ev]).follow(&places);
    let mut ref_a2 = ref_a.clone();
    ref_a2.note = k("Essays/a.md");
    let mut previous: HashMap<NoteKey, Vec<delu_graph::IdeaRef>> = HashMap::new();
    previous.insert(k("Essays/a.md"), vec![ref_a2]);
    let notes2 = vec![
        delu_graph::NoteSource::new(k("Essays/a.md"), text_a),
        delu_graph::NoteSource::new(
            k("b.md"),
            "# B\n\nMinimum lot sizes are the same trick here.\n",
        ),
    ];
    let resolver2 = StemResolver::new(notes2.iter().map(|n| &n.key));
    let mut g2 = GraphData::default();
    let parsed2 = ingest_with_previous(
        &notes2,
        &resolver2,
        &ExtractConfig::default(),
        0,
        &mut g2,
        &previous,
    );
    let rebuilt_id = g2
        .ideas_of(parsed2[0].node)
        .next()
        .expect("rebuilt idea")
        .1
        .id
        .clone();
    assert_eq!(
        rebuilt_id, ref_a.id,
        "rename keeps the idea id by hash pairing"
    );
    let new_edge = EdgeId::derive(EdgeType::Supports, "Essays/a.md", "b.md", "");
    let b_id = moved
        .get(&new_edge)
        .and_then(|d| d.b_idea.as_ref())
        .map(|r| r.id.clone())
        .expect("b ref");
    assert_eq!(
        moved
            .get_idea(&new_edge, &rebuilt_id, &b_id)
            .map(|d| d.status),
        Some(Status::Proposed),
        "decision found by the ids the rebuild produces"
    );
}

/// M2 (review round 1): the note-level projection is explicit — a confirmation wins
/// over a later scoped proposal, so `get(edge)` keeps `written` for take-back.
#[test]
fn confirmed_wins_over_a_later_scoped_proposal() {
    let (ra, rb) = (idea_ref("a.md", 11), idea_ref("b.md", 22));
    let events = vec![
        RelationEvent::Confirmed {
            eid: "e1".into(),
            edge: edge(),
            ty: EdgeType::Supports,
            a: k("a.md"),
            b: k("b.md"),
            a_idea: None,
            b_idea: None,
            wrote: Wrote {
                note: k("a.md"),
                key: "supports".into(),
                target: "b".into(),
            },
            by: Actor::User,
            at: 1,
        },
        proposed("e2", 2, "p:bbb", ra.clone(), rb.clone()),
    ];
    let d = Decisions::fold(&events);
    let cur = d.get(&edge()).expect("projection");
    assert_eq!(cur.status, Status::Confirmed);
    assert!(cur.written.is_some(), "take-back keeps the written record");
    assert_eq!(
        d.get_idea(&edge(), &ra.id, &rb.id).map(|x| x.status),
        Some(Status::Proposed),
        "scoped record still visible"
    );
    let mut events2 = events.clone();
    events2.push(RelationEvent::Removed {
        eid: "e3".into(),
        edge: edge(),
        ty: EdgeType::Supports,
        a: k("a.md"),
        b: k("b.md"),
        a_idea: None,
        b_idea: None,
        by: Actor::User,
        undo: false,
        at: 3,
    });
    let d2 = Decisions::fold(&events2);
    assert_eq!(
        d2.get(&edge()).map(|x| x.status),
        Some(Status::Removed),
        "same-record removal wins over the stale confirmation"
    );
}

/// M2: a scoped dismissal lapses only when its basis changes; the same basis
/// re-proposed stays dismissed. A split's child pair is a new record, proposed once.
#[test]
fn scoped_dismissal_lapses_only_on_basis_change() {
    let (ra, rb) = (idea_ref("a.md", 11), idea_ref("b.md", 22));
    let dismissed = RelationEvent::Dismissed {
        eid: "e2".into(),
        edge: edge(),
        ty: EdgeType::Supports,
        a: k("a.md"),
        b: k("b.md"),
        a_idea: Some(ra.clone()),
        b_idea: Some(rb.clone()),
        basis: "p:aaa".into(),
        by: Actor::User,
        at: 2,
    };
    let base = vec![
        proposed("e1", 1, "p:aaa", ra.clone(), rb.clone()),
        dismissed,
    ];
    let mut same = base.clone();
    same.push(proposed("e3", 3, "p:aaa", ra.clone(), rb.clone()));
    let d = Decisions::fold(&same);
    assert_eq!(
        d.get_idea(&edge(), &ra.id, &rb.id).map(|x| x.status),
        Some(Status::Dismissed),
        "same-basis re-proposal stays dismissed"
    );
    let mut changed = base.clone();
    changed.push(proposed("e4", 3, "p:bbb", ra.clone(), rb.clone()));
    let d = Decisions::fold(&changed);
    assert_eq!(
        d.get_idea(&edge(), &ra.id, &rb.id).map(|x| x.status),
        Some(Status::Proposed),
        "changed basis lapses the dismissal"
    );
    let (ca, cb) = (idea_ref("a.md", 111), idea_ref("b.md", 222));
    let mut child = base;
    child.push(proposed("e5", 4, "p:ccc", ca.clone(), cb.clone()));
    let d = Decisions::fold(&child);
    assert_eq!(d.for_edge(&edge()).len(), 2);
    assert_eq!(
        d.get_idea(&edge(), &ca.id, &cb.id).map(|x| x.status),
        Some(Status::Proposed)
    );
    assert_eq!(
        d.get_idea(&edge(), &ra.id, &rb.id).map(|x| x.status),
        Some(Status::Dismissed)
    );
}
