//! A rename or a move carries every decision about the note (QA 31, "renaming drops its connections").
#![allow(clippy::unwrap_used)]

use delu_graph::{
    Actor, Decisions, EdgeId, EdgeType, GraphStore, NoteKey, PlaceNote, Places, RelationEvent,
    Status, Wrote,
};
use delu_ports::MemoryVault;
use futures::executor::block_on;

fn k(p: &str) -> NoteKey {
    NoteKey::new(p).unwrap()
}

fn note<'a>(path: &'a str, id: &'a str) -> PlaceNote<'a> {
    PlaceNote {
        path,
        id: Some(id),
        hash: 1,
    }
}

fn log() -> Vec<RelationEvent> {
    let sup = EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
    let sim = EdgeId::derive(EdgeType::SimilarTo, "a.md", "c.md", "");
    vec![
        RelationEvent::Confirmed {
            eid: "e1".into(),
            edge: sup,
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
        RelationEvent::Dismissed {
            eid: "e2".into(),
            edge: sim,
            ty: EdgeType::SimilarTo,
            a: k("c.md"),
            b: k("a.md"),
            a_idea: None,
            b_idea: None,
            basis: String::new(),
            by: Actor::User,
            at: 2,
        },
    ]
}

#[test]
fn confirmed_and_dismissed_relations_follow_a_renamed_and_a_moved_note() {
    let before = [note("a.md", "A"), note("b.md", "B"), note("c.md", "C")];
    let places = Places::default().reconcile(&before, ["a.md", "b.md", "c.md"]);
    // a is renamed, b moved into a folder.
    let after = [
        note("A renamed.md", "A"),
        note("Essays/b.md", "B"),
        note("c.md", "C"),
    ];
    let places = places.reconcile(&after, []);
    let d = Decisions::fold(&log()).follow(&places);
    let sup = EdgeId::derive(EdgeType::Supports, "A renamed.md", "Essays/b.md", "");
    let sim = EdgeId::derive(EdgeType::SimilarTo, "A renamed.md", "c.md", "");
    let s = d.get(&sup).unwrap();
    assert_eq!(
        (s.status, s.written.as_ref().map(|w| w.note.clone())),
        (Status::Confirmed, Some(k("A renamed.md")))
    );
    assert_eq!(d.get(&sim).map(|d| d.status), Some(Status::Dismissed));
    assert_eq!(
        d.iter().count(),
        2,
        "nothing is left pointing at a path that is gone"
    );
    // Renamed back: the old ids hold again.
    let places = places.reconcile(&before, []);
    let back = Decisions::fold(&log()).follow(&places);
    assert!(
        back.get(&EdgeId::derive(EdgeType::Supports, "a.md", "b.md", ""))
            .is_some()
    );
}

#[test]
fn the_places_file_is_kept_in_the_vault_and_the_log_is_not_rewritten() {
    let vault = MemoryVault::new();
    let store = GraphStore::new(&vault);
    for e in log() {
        block_on(store.append(&e)).unwrap();
    }
    let p = Places::default().reconcile(
        &[note("a.md", "A"), note("b.md", "B"), note("c.md", "C")],
        ["a.md", "b.md", "c.md"],
    );
    let p = p.reconcile(
        &[note("z.md", "A"), note("b.md", "B"), note("c.md", "C")],
        [],
    );
    block_on(store.save_places(&p)).unwrap();
    let raw = block_on(store.load()).unwrap().events;
    assert_eq!(
        raw,
        Decisions::fold(&log()).events().to_vec(),
        "the log keeps the old paths"
    );
    let followed = block_on(store.decisions_followed()).unwrap();
    assert!(
        followed
            .get(&EdgeId::derive(EdgeType::Supports, "z.md", "b.md", ""))
            .is_some()
    );
}
