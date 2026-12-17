//! The rules behind one Connections card per pair of notes (ai-connections §3, §5.1, §5.2,
//! §5.5), the marks a person can make, the candidate filter and the last line of the list.
//!
//! Marks are built by the real extraction from Markdown text, never by hand-made edges:
//! a fixture that writes evidence extraction never writes hid three faults.
#![allow(
    clippy::unwrap_used,
    clippy::many_single_char_names,
    clippy::float_cmp,
    clippy::items_after_statements,
    clippy::assert_is_empty,
    clippy::manual_assert_eq
)]

use delu_annot::Anchor;
use delu_graph::{
    Actor, AiFact, Card, CardSource, CardWord, Cards, ChangeHere, Decisions, Edge, EdgeId,
    EdgeType, Evidence, ExtractConfig, FilesFact, FindAnswer, FindConfidence, GraphData,
    LastLineFacts, LinePair, LogPick, MarkKey, NoteKey, NoteOp, NoteSource, Offer, Origin,
    PetGraphEngine, Pick, PickEffect, RelationEvent, RelationKey, Seen, SimilarFact, Sitting,
    Status, StemResolver, Undo, UndoRefused, Weight, Wrote, cards, check_candidates, hidden_edges,
    ingest, last_line, pick_effect, saved_finds,
};

/// The edges the drawing leaves out, as the app asks for them.
fn hidden(data: &GraphData, log: &Decisions, finds: bool) -> Vec<EdgeId> {
    let seen = Seen {
        finds,
        saved_finds: true,
    };
    hidden_edges(data, &Cards::new(data, log, &[], seen))
}

fn k(path: &str) -> NoteKey {
    NoteKey::new(path).unwrap()
}

fn evidence(note: &NoteKey, text: &str) -> Evidence {
    Evidence {
        note: note.clone(),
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

/// A vault built by the real extraction: the graph is what reading these Markdown notes
/// makes, in the order given (the order decides node ids).
fn vault(notes: &[(&str, &str)]) -> GraphData {
    let sources: Vec<NoteSource> = notes
        .iter()
        .map(|(path, text)| NoteSource::new(k(path), *text))
        .collect();
    let keys: Vec<NoteKey> = sources.iter().map(|s| s.key.clone()).collect();
    let resolver = StemResolver::new(keys.iter());
    let mut data = GraphData::default();
    let _ = ingest(&sources, &resolver, &ExtractConfig::default(), 0, &mut data);
    data
}

fn hash_of(data: &GraphData, key: &NoteKey) -> u64 {
    let id = data.note_id(key).unwrap();
    data.note(id).unwrap().content_hash
}

/// The whole-note basis of a pair, as a proposal or a dismissal records it.
fn pair_basis(data: &GraphData, a: &NoteKey, b: &NoteKey) -> String {
    format!("{:016x}{:016x}", hash_of(data, a), hash_of(data, b))
}

/// A device or reader edge: extraction never writes these, the similar builder and the
/// reader do.
fn add_edge(
    data: &mut GraphData,
    ty: EdgeType,
    from: &NoteKey,
    to: &NoteKey,
    origin: Origin,
    status: Status,
    weight: f32,
) -> EdgeId {
    let id = EdgeId::derive(ty, from.as_str(), to.as_str(), "");
    let f = data.note_id(from).unwrap();
    let t = data.note_id(to).unwrap();
    let mut e = Edge::new(ty, f, t, origin, id.clone());
    e.status = status;
    e.weight = Weight::new(weight);
    data.add_edge(e);
    id
}

/// A reader edge with the basis of the pair's current text.
fn reader_edge(
    data: &mut GraphData,
    ty: EdgeType,
    from: &NoteKey,
    to: &NoteKey,
    status: Status,
    weight: f32,
) -> EdgeId {
    let basis = pair_basis(data, from, to);
    let id = add_edge(data, ty, from, to, Origin::Reader, status, weight);
    data.edge_mut(&id).unwrap().basis = basis;
    id
}

fn proposed(
    a: &NoteKey,
    b: &NoteKey,
    ty: EdgeType,
    confidence: f32,
    basis: &str,
    at: i64,
) -> RelationEvent {
    RelationEvent::Proposed {
        eid: format!("p-{}-{ty}-{at}", a.as_str()),
        edge: EdgeId::derive(ty, a.as_str(), b.as_str(), ""),
        ty,
        a: a.clone(),
        b: b.clone(),
        a_idea: None,
        b_idea: None,
        evidence: vec![
            evidence(a, "A passage that says one thing."),
            evidence(b, "A passage that says another."),
        ],
        by: Actor::Ai,
        model: Some("mock".into()),
        reason: Some(delu_graph::Reason::new("Do these agree?").unwrap()),
        confidence: Weight::new(confidence),
        basis: basis.to_owned(),
        at,
    }
}

fn dismissed(a: &NoteKey, b: &NoteKey, ty: EdgeType, basis: &str, at: i64) -> RelationEvent {
    RelationEvent::Dismissed {
        eid: format!("d-{}-{ty}-{at}", a.as_str()),
        edge: EdgeId::derive(ty, a.as_str(), b.as_str(), ""),
        ty,
        a: a.clone(),
        b: b.clone(),
        a_idea: None,
        b_idea: None,
        basis: basis.to_owned(),
        by: Actor::User,
        at,
    }
}

fn confirmed(a: &NoteKey, b: &NoteKey, ty: EdgeType, key: &str, at: i64) -> RelationEvent {
    RelationEvent::Confirmed {
        eid: format!("c-{}-{ty}-{at}", a.as_str()),
        edge: EdgeId::derive(ty, a.as_str(), b.as_str(), ""),
        ty,
        a: a.clone(),
        b: b.clone(),
        a_idea: None,
        b_idea: None,
        wrote: Wrote {
            note: a.clone(),
            key: key.to_owned(),
            target: b.title_hint().to_owned(),
        },
        by: Actor::User,
        at,
    }
}

fn card_of(
    open: &NoteKey,
    other: &NoteKey,
    data: &GraphData,
    decisions: &Decisions,
) -> Option<Card> {
    card_in(open, other, data, decisions, &[])
}

fn card_in(
    open: &NoteKey,
    other: &NoteKey,
    data: &GraphData,
    decisions: &Decisions,
    skipped: &[String],
) -> Option<Card> {
    let all = cards(open, data, decisions, skipped, true);
    assert!(
        all.iter().filter(|c| c.other() == other).count() <= 1,
        "one card per pair"
    );
    all.into_iter().find(|c| c.other() == other)
}

/// The effect of pressing a row the card offers.
fn effect(card: &Card, pick: Pick) -> PickEffect {
    let picks = card.picks();
    let chosen = picks
        .choose(pick)
        .unwrap_or_else(|| panic!("{pick:?} is not offered"));
    pick_effect(chosen)
}

fn mark_key(raw: &str, ty: EdgeType) -> MarkKey {
    MarkKey::new(raw, ty)
}

// ---- one thing per pair (§5.5, §3)

#[test]
fn a_link_and_device_finds_make_one_card_that_says_linked() {
    let mut data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    add_edge(
        &mut data,
        EdgeType::SameQuestion,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.8,
    );
    let cards = cards(&a, &data, &Decisions::default(), &[], true);
    assert_eq!(cards.len(), 1, "one note, one card");
    assert_eq!(
        cards[0].word(),
        CardWord::Linked,
        "a link wins over the device"
    );
    assert_eq!(cards[0].change(), &ChangeHere::Yes);
    let sources = cards[0].sources();
    assert!(sources.iter().any(|s| matches!(s, CardSource::Link { .. })));
    assert!(
        sources
            .iter()
            .any(|s| matches!(s, CardSource::SimilarTopic))
    );
    assert!(
        sources
            .iter()
            .any(|s| matches!(s, CardSource::SameQuestion))
    );
}

#[test]
fn embeds_count_as_links() {
    let data = vault(&[("a.md", "# A\n\n![[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.sources().iter().any(
        |s| matches!(s, CardSource::Link { kind, .. } if *kind == delu_graph::LinkKind::Embed)
    ));
}

#[test]
fn the_word_is_the_same_whichever_note_is_open() {
    // pulls_against is undirected: the edge loses the written direction.
    let data = vault(&[
        ("a.md", "---\npulls_against: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let from_a = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let from_b = card_of(&b, &a, &data, &Decisions::default()).unwrap();
    assert_eq!(from_a.word(), CardWord::Disagrees);
    assert_eq!(
        from_b.word(),
        CardWord::Disagrees,
        "the same word from both notes"
    );
}

#[test]
fn both_notes_that_say_a_word_hold_it() {
    // §5.1 "Marks in both notes": two statements about one undirected line, whichever
    // note is read first.
    for key in ["pulls_against", "same_question"] {
        let (x, y) = (
            format!("---\n{key}: [[b]]\n---\n\nA\n"),
            format!("---\n{key}: [[a]]\n---\n\nB\n"),
        );
        let (a, b) = (k("a.md"), k("b.md"));
        for data in [
            vault(&[("a.md", &x), ("b.md", &y)]),
            vault(&[("b.md", &y), ("a.md", &x)]),
        ] {
            assert_eq!(data.edge_count(), 1, "one line");
            for (open, other) in [(&a, &b), (&b, &a)] {
                let card = card_of(open, other, &data, &Decisions::default()).unwrap();
                assert_eq!(card.marks_here().len(), 1, "{key}");
                assert_eq!(card.marks_there().len(), 1, "{key}");
                assert_eq!(card.change(), &ChangeHere::Yes);
            }
        }
    }
}

#[test]
fn a_mark_takes_the_place_of_a_link() {
    let data = vault(&[
        ("a.md", "---\npulls_against: [[b]]\n---\n\n[[b]]\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Disagrees);
}

#[test]
fn a_find_takes_the_place_of_a_link() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
    assert!(card.find().is_some());
}

#[test]
fn a_low_confidence_answer_is_never_a_relation() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let low = proposed(&a, &b, EdgeType::Supports, 0.4, &basis, 1);
    assert!(card_of(&a, &b, &data, &Decisions::fold(&[low])).is_none());
    let medium = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[medium])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
}

#[test]
fn a_low_confidence_tension_is_not_a_relation_but_a_medium_one_is() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let id = add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Origin::Reader,
        Status::Live,
        0.4,
    );
    assert!(card_of(&a, &b, &data, &Decisions::default()).is_none());
    data.edge_mut(&id).unwrap().weight = Weight::new(0.6);
    let all = cards(&a, &data, &Decisions::default(), &[], true);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].word(), CardWord::Disagrees);
}

#[test]
fn two_marks_that_differ_say_disagrees() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "---\npulls_against: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let from_a = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let from_b = card_of(&b, &a, &data, &Decisions::default()).unwrap();
    assert_eq!(from_a.word(), CardWord::Disagrees, "tension first");
    assert_eq!(from_b.word(), CardWord::Disagrees);
}

#[test]
fn a_dismissed_find_leaves_but_the_link_stays() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = dismissed(&a, &b, EdgeType::Supports, &pair_basis(&data, &a, &b), 1);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.find().is_none());
}

#[test]
fn a_find_whose_passage_changed_is_dropped() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let old = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        "00000000000000000000000000000000",
        1,
    );
    assert!(card_of(&a, &b, &data, &Decisions::fold(&[old])).is_none());
}

#[test]
fn the_delu_question_stays_only_while_its_relation_stands() {
    let question = |a_text: &str| {
        let data = vault(&[("a.md", a_text), ("b.md", "# B\n\nB\n")]);
        let (a, b) = (k("a.md"), k("b.md"));
        let ev = proposed(
            &a,
            &b,
            EdgeType::Supports,
            0.6,
            &pair_basis(&data, &a, &b),
            1,
        );
        card_of(&a, &b, &data, &Decisions::fold(&[ev]))
            .unwrap()
            .question()
            .is_some()
    };
    assert!(question("---\n---\n\nA\n"), "a find alone asks");
    assert!(
        question("---\nsupports: [[b]]\n---\n\nA\n"),
        "the person picks the same relation: the question stays"
    );
    assert!(
        !question("---\npulls_against: [[b]]\n---\n\nA\n"),
        "the person picks another one: the question goes"
    );
}

#[test]
fn a_device_same_question_alone_is_a_similar_topic() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SameQuestion,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.8,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(
        card.word(),
        CardWord::SimilarTopic,
        "Same question is the legend word of the ? line, not a card word (§2)"
    );
}

// ---- marks (§5.1)

/// The four kinds a mark can stand for, and the frontmatter key that writes each.
const KINDS: [(&str, EdgeType); 4] = [
    ("supports", EdgeType::Supports),
    ("pulls_against", EdgeType::PullsAgainst),
    ("expands_on", EdgeType::ExpandsOn),
    ("same_question", EdgeType::SameQuestion),
];

#[test]
fn a_mark_belongs_to_the_note_that_holds_it() {
    // B1: an undirected edge sorts its ends, so the holder cannot be read from `from`.
    // Both ingestion orders, all four kinds.
    for (key, _) in KINDS {
        for reversed in [false, true] {
            let a_text = format!("---\n{key}: [[b]]\n---\n\nA\n");
            let b_text = "# B\n\nB\n";
            let data = if reversed {
                vault(&[("b.md", b_text), ("a.md", &a_text)])
            } else {
                vault(&[("a.md", &a_text), ("b.md", b_text)])
            };
            let (a, b) = (k("a.md"), k("b.md"));
            let here = card_of(&a, &b, &data, &Decisions::default()).unwrap();
            assert_eq!(
                here.change(),
                &ChangeHere::Yes,
                "{key} is written in a (order reversed: {reversed})"
            );
            assert_eq!(here.marks_here().len(), 1);
            assert!(here.marks_there().is_empty());
            let there = card_of(&b, &a, &data, &Decisions::default()).unwrap();
            assert_eq!(
                there.change(),
                &ChangeHere::OnlyInOtherNote(a.clone()),
                "{key} seen from b"
            );
            assert!(there.marks_here().is_empty());
            assert_eq!(there.marks_there().len(), 1);
            assert_eq!(there.word(), here.word());
        }
    }
}

#[test]
fn a_mark_in_the_other_note_refuses_every_relation_pick() {
    let data = vault(&[
        ("a.md", "# A\n\nA\n"),
        ("b.md", "---\nsupports: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let picks = card.picks();
    assert!(picks.open_other(), "the menu offers Open that note");
    for pick in [
        Pick::Agrees,
        Pick::Disagrees,
        Pick::RemovedFromThisNote,
        Pick::JustSimilarTopic,
        Pick::JustLinked,
        Pick::TakeBack,
    ] {
        assert!(
            picks.choose(pick).is_none(),
            "{pick:?} is shown but disabled"
        );
    }
    assert!(picks.rows().iter().all(|r| !r.is_enabled()));
    assert!(
        picks
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::RemovedFromThisNote),
        "the last row is there, disabled, and names what remains"
    );
}

#[test]
fn picking_agrees_writes_supports_in_this_note() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, pick } = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    assert_eq!(pick, Pick::Agrees);
    assert_eq!(change.note(), &a);
    assert_eq!(change.ops().len(), 1);
    assert!(matches!(
        change.ops()[0],
        NoteOp::Add { key: RelationKey::Supports, ref target } if target == &b
    ));
}

#[test]
fn picking_disagrees_writes_pulls_against_in_this_note() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, pick } = effect(&card, Pick::Disagrees) else {
        panic!("a pick that marks writes");
    };
    assert_eq!(pick, Pick::Disagrees);
    assert_eq!(change.note(), &a);
    assert!(matches!(
        change.ops(),
        [NoteOp::Add { key: RelationKey::PullsAgainst, target }] if target == &b
    ));
}

#[test]
fn picking_the_other_one_moves_the_key_in_one_change() {
    let data = vault(&[
        ("a.md", "---\npulls_against: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(
        change.ops(),
        &[
            NoteOp::Remove {
                key: mark_key("pulls_against", EdgeType::PullsAgainst),
                target: b.clone()
            },
            NoteOp::Add {
                key: RelationKey::Supports,
                target: b.clone()
            },
        ]
    );
    assert_eq!(effect(&card, Pick::Agrees).undo(), Some(Undo::Note));
}

#[test]
fn taking_the_only_mark_back_removes_it_and_the_card_goes() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, pick } = effect(&card, Pick::TakeBack) else {
        panic!("taking a mark back writes");
    };
    assert_eq!(pick, Pick::TakeBack, "nothing remains, so the card goes");
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: mark_key("supports", EdgeType::Supports),
            target: b.clone()
        }]
    );
    assert_eq!(effect(&card, Pick::TakeBack).undo(), Some(Undo::Note));
}

#[test]
fn a_pick_that_is_not_offered_has_no_row() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let picks = card.picks();
    assert!(
        picks.choose(Pick::JustLinked).is_none(),
        "no mark to take back"
    );
    assert!(picks.choose(Pick::JustSimilarTopic).is_none());
    assert!(picks.choose(Pick::NotRelated).is_none(), "no find");
    assert!(picks.choose(Pick::Agrees).is_some());
    assert!(picks.choose(Pick::Disagrees).is_some());
}

#[test]
fn picking_the_found_agreement_writes_its_key_in_this_note() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    // Delu found that b supports a.
    let ev = proposed(
        &b,
        &a,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &b, &a),
        1,
    );
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("keeping a find writes the person's key");
    };
    assert_eq!(change.note(), &a, "always the open note");
    assert!(matches!(
        change.ops(),
        [NoteOp::Add { key: RelationKey::Supports, target }] if target == &b
    ));
}

#[test]
fn picking_what_is_already_there_says_already_marked() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(
        effect(&card, Pick::Agrees),
        PickEffect::Nothing(delu_graph::NothingWhy::AlreadyMarked(RelationKey::Supports))
    );
}

#[test]
fn marks_in_both_notes_leave_the_menu_here() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "---\npulls_against: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.change(), &ChangeHere::Yes);
    assert_eq!(card.marks_here().len(), 1);
    assert_eq!(card.marks_there().len(), 1);
    assert_eq!(card.word(), CardWord::Disagrees, "tension first");
}

#[test]
fn taking_a_mark_back_changes_only_this_note() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "---\npulls_against: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::RemovedFromThisNote) else {
        panic!("this note's mark can be taken back");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: mark_key("supports", EdgeType::Supports),
            target: b.clone()
        }]
    );
}

#[test]
fn not_related_on_a_mark_only_card_does_nothing() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks().choose(Pick::NotRelated).is_none(),
        "a card with a mark is not a find"
    );
}

#[test]
fn a_dismissed_reader_edge_is_not_a_find() {
    let mut data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    reader_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Status::Dismissed,
        0.9,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.find().is_none());
}

#[test]
fn an_idea_level_similar_edge_is_a_note_pair_candidate() {
    use delu_graph::{IdeaId, IdeaNode};
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let (na, nb) = (data.note_id(&a).unwrap(), data.note_id(&b).unwrap());
    let ia = data.add_idea(IdeaNode::new(
        IdeaId::derive(&a, 1, 0),
        na,
        0..4,
        1,
        u32::MAX,
        false,
    ));
    let ib = data.add_idea(IdeaNode::new(
        IdeaId::derive(&b, 1, 0),
        nb,
        0..4,
        1,
        u32::MAX,
        false,
    ));
    let id = EdgeId::derive(EdgeType::SimilarTo, "a.md", "b.md", "ideas");
    let mut e = Edge::new(EdgeType::SimilarTo, ia, ib, Origin::Computed, id);
    e.weight = Weight::new(0.7);
    data.add_edge(e);
    let found = check_candidates(&data, &Decisions::default(), &[]);
    assert_eq!(found.len(), 1);
    assert_eq!((&found[0].a, &found[0].b), (&a, &b));
}

/// An older build's log after Confirm: the proposal, then what it wrote.
fn confirmed_log(data: &GraphData, a: &NoteKey, b: &NoteKey, ty: EdgeType) -> Decisions {
    let basis = pair_basis(data, a, b);
    let key = ty.to_string();
    Decisions::fold(&[
        proposed(a, b, ty, 0.6, &basis, 1),
        confirmed(a, b, ty, &key, 2),
    ])
}

/// The card, and the lines the graph draws for the pair with their relation.
fn shown(
    a: &NoteKey,
    b: &NoteKey,
    data: &GraphData,
    log: &Decisions,
) -> (Option<Card>, Vec<EdgeType>) {
    let mut graph = data.clone();
    log.apply(&mut graph);
    let gone = hidden(&graph, log, true);
    let lines = graph
        .edges()
        .iter()
        .filter(|e| e.status.is_visible() && !gone.contains(&e.id))
        .map(|e| e.ty)
        .collect();
    (card_of(a, b, &graph, log), lines)
}

#[test]
fn an_old_confirm_counts_while_the_header_says_it() {
    let data = vault(&[
        ("a.md", "---\npulls_against: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let log = confirmed_log(&data, &a, &b, EdgeType::PullsAgainst);
    let (card, lines) = shown(&a, &b, &data, &log);
    let card = card.expect("a card");
    assert_eq!(card.word(), CardWord::Disagrees);
    assert_eq!(card.marks_here().len(), 1);
    assert_eq!(card.marks_here()[0].as_str(), "pulls_against");
    assert_eq!(card.change(), &ChangeHere::Yes);
    assert!(card.question().is_some(), "Delu's question stays with it");
    assert_eq!(lines, [EdgeType::PullsAgainst]);
}

#[test]
fn after_a_pick_the_header_is_the_word_and_the_old_confirm_has_no_tick() {
    // What the note holds after "Agrees" on a card an older build had confirmed.
    let data = vault(&[
        ("a.md", "---\nsupports: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let log = confirmed_log(&data, &a, &b, EdgeType::PullsAgainst);
    let (card, lines) = shown(&a, &b, &data, &log);
    let card = card.expect("a card");
    assert_eq!(card.word(), CardWord::Agrees);
    let ticked: Vec<Pick> = card
        .picks()
        .rows()
        .iter()
        .filter(|r| r.is_ticked())
        .map(|r| r.pick())
        .collect();
    assert_eq!(ticked, [Pick::Agrees]);
    assert_eq!(card.marks_here().len(), 1);
    assert!(
        card.question().is_none(),
        "the relation it asked about is gone"
    );
    assert_eq!(lines, [EdgeType::Supports]);
}

#[test]
fn a_header_line_deleted_by_hand_takes_the_old_confirm_with_it() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let with_find = confirmed_log(&data, &a, &b, EdgeType::PullsAgainst);
    // A log that lost its proposal keeps only what was written.
    let alone = Decisions::fold(&[confirmed(
        &a,
        &b,
        EdgeType::PullsAgainst,
        "pulls_against",
        2,
    )]);
    for log in [&with_find, &alone] {
        let (card, lines) = shown(&a, &b, &data, log);
        assert!(card.is_none(), "{card:?}");
        assert!(lines.is_empty(), "{lines:?}");
    }
    // A later build reads the same log again after the edge was applied once.
    let mut graph = data.clone();
    with_find.apply(&mut graph);
    with_find.apply(&mut graph);
    assert!(card_of(&a, &b, &graph, &with_find).is_none());
    // The similar line is not the person's word, and stays.
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let (card, lines) = shown(&a, &b, &data, &with_find);
    assert_eq!(card.expect("a card").word(), CardWord::SimilarTopic);
    assert_eq!(lines, [EdgeType::SimilarTo]);
    // Taken back, so not checked again from the same passages.
    assert!(check_candidates(&data, &with_find, &[]).is_empty());
    let other = Decisions::fold(&[
        proposed(
            &a,
            &b,
            EdgeType::PullsAgainst,
            0.6,
            "00000000000000000000000000000000",
            1,
        ),
        confirmed(&a, &b, EdgeType::PullsAgainst, "pulls_against", 2),
    ]);
    assert_ne!(basis, "00000000000000000000000000000000");
    assert_eq!(
        check_candidates(&data, &other, &[]).len(),
        1,
        "the passages changed"
    );
}

#[test]
fn two_finds_of_different_words_put_the_tension_first() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let agree = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 1);
    let disagree = proposed(&a, &b, EdgeType::PullsAgainst, 0.6, &basis, 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[agree, disagree])).unwrap();
    assert_eq!(card.word(), CardWord::Disagrees);
    assert!(
        card.find().is_some(),
        "the ticked relation is the shown one"
    );
}

#[test]
fn a_link_from_the_other_note_is_one_card_that_names_where_it_is() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\n[[a]]\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert_eq!(
        card.sources(),
        &[CardSource::Link {
            from: b.clone(),
            kind: delu_graph::LinkKind::Link,
        }]
    );
}

#[test]
fn both_link_directions_are_one_card_with_both_sentences() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\n[[a]]\n")]);
    let (a, _b) = (k("a.md"), k("b.md"));
    let all = cards(&a, &data, &Decisions::default(), &[], true);
    assert_eq!(all.len(), 1);
    let links = all[0]
        .sources()
        .iter()
        .filter(|s| matches!(s, CardSource::Link { .. }))
        .count();
    assert_eq!(links, 2);
}

#[test]
fn a_low_find_is_no_source_of_a_card_a_link_makes() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let low = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.4,
        &pair_basis(&data, &a, &b),
        1,
    );
    let card = card_of(&a, &b, &data, &Decisions::fold(&[low])).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(
        !card
            .sources()
            .iter()
            .any(|s| matches!(s, CardSource::Found(_))),
        "a low answer is never shown as a relation"
    );
}

#[test]
fn the_persons_word_beats_a_find_of_another_word() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::PullsAgainst,
        0.9,
        &pair_basis(&data, &a, &b),
        1,
    );
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees, "the person's word stands");
    assert!(card.question().is_none());
}

// ---- the old keys and the exact write (B3, H1)

#[test]
fn an_old_key_is_taken_back_by_its_own_name() {
    let data = vault(&[
        ("a.md", "---\ncontradicts: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Disagrees);
    let here = card.marks_here();
    assert_eq!(here.len(), 1);
    assert_eq!(here[0].as_str(), "contradicts");
    assert_eq!(here[0].ty(), EdgeType::PullsAgainst);
    let PickEffect::Note { change, pick } = effect(&card, Pick::TakeBack) else {
        panic!("taking a mark back writes");
    };
    assert_eq!(pick, Pick::TakeBack);
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: mark_key("contradicts", EdgeType::PullsAgainst),
            target: b.clone()
        }]
    );
}

#[test]
fn an_old_key_can_be_switched_to_a_new_one() {
    let data = vault(&[
        ("a.md", "---\nelaborates: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::ExpandsOn);
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("a mark can be switched");
    };
    assert_eq!(
        change.ops(),
        &[
            NoteOp::Remove {
                key: mark_key("elaborates", EdgeType::ExpandsOn),
                target: b.clone()
            },
            NoteOp::Add {
                key: RelationKey::Supports,
                target: b.clone()
            },
        ]
    );
}

#[test]
fn undo_reverses_the_exact_edit_after_the_note_moved_on() {
    let src = "---\ntitle: A\npulls_against:\n  - \"[[b]]\"\n---\n\nBody\n";
    let data = vault(&[("a.md", src), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    let applied = change.apply(src).unwrap();
    let after = applied.text().to_owned();
    assert!(after.contains("supports"), "the new key is in the text");
    // The person types elsewhere in the note since.
    let typed = after
        .replace("title: A", "title: A, revised")
        .replace("Body", "Body, with a second thought");
    let undone = applied.undo(&typed).unwrap();
    assert_eq!(
        undone,
        src.replace("title: A", "title: A, revised")
            .replace("Body", "Body, with a second thought"),
        "the undo reverses the pick and keeps the person's typing"
    );
}

#[test]
fn undo_refuses_when_the_same_lines_changed() {
    let src = "---\ntitle: A\npulls_against: [[b]]\n---\n\nBody\n";
    let data = vault(&[("a.md", src), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    let applied = change.apply(src).unwrap();
    let after = applied.text().to_owned();
    // The person changes the very lines the pick wrote.
    let meddled = after.replace("[[b]]", "[[b|bee]]");
    assert_ne!(meddled, after);
    assert_eq!(
        applied.undo(&meddled),
        Err(UndoRefused::LinesChanged),
        "a typed refusal, never a half write"
    );
}

#[test]
fn a_pick_writes_nothing_when_one_op_fails() {
    let src = "---\npulls_against: [[b]]\nsupports: |\n  a block\n---\n\nA\n";
    let data = vault(&[("a.md", src), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note { change, .. } = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    assert!(change.ops().len() > 1, "a remove and an add");
    assert!(
        change.apply(src).is_err(),
        "the second op fails, so the pick produces no text at all"
    );
}

// ---- Not related (B2)

#[test]
fn not_related_takes_the_device_card_and_line_too() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let basis = pair_basis(&data, &a, &b);
    let ev = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 1);
    let d = dismissed(&a, &b, EdgeType::Supports, &basis, 2);
    let decisions = Decisions::fold(&[ev, d]);
    assert!(
        card_of(&a, &b, &data, &decisions).is_none(),
        "the device's card goes with the find"
    );
    assert!(check_candidates(&data, &decisions, &[]).is_empty());
}

#[test]
fn not_related_keeps_a_link() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let ev = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 1);
    let d = dismissed(&a, &b, EdgeType::Supports, &basis, 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev, d])).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.find().is_none());
}

// ---- basis and candidates (H2, H3, L4, L5, L6)

#[test]
fn a_line_written_again_is_drawn_whatever_the_old_log_said_of_it() {
    let data = vault(&[
        ("a.md", "---\npulls_against: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let taken = RelationEvent::Removed {
        eid: "r1".into(),
        edge: EdgeId::derive(EdgeType::PullsAgainst, a.as_str(), b.as_str(), ""),
        ty: EdgeType::PullsAgainst,
        a: a.clone(),
        b: b.clone(),
        a_idea: None,
        b_idea: None,
        by: Actor::User,
        undo: false,
        at: 3,
    };
    let log = Decisions::fold(&[
        confirmed(&a, &b, EdgeType::PullsAgainst, "pulls_against", 2),
        taken,
    ]);
    let (card, lines) = shown(&a, &b, &data, &log);
    assert_eq!(card.expect("a card").word(), CardWord::Disagrees);
    assert_eq!(lines, [EdgeType::PullsAgainst]);
}

#[test]
fn a_card_of_a_note_that_is_not_open_writes_no_note() {
    let data = vault(&[
        ("a.md", "---\npulls_against: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    // A mark: from the note without it, as when that note is the open one.
    let card = card_of(&b, &a, &data, &Decisions::default())
        .unwrap()
        .not_open();
    assert_eq!(card.change(), &ChangeHere::NotOpen(a.clone()));
    let picks = card.picks();
    assert!(picks.open_other(), "Open that note");
    assert!(picks.rows().iter().all(|r| !r.is_enabled()));
    // Even seen from the note that holds the mark, nothing is offered to write it.
    let card = card_of(&a, &b, &data, &Decisions::default())
        .unwrap()
        .not_open();
    assert!(card.picks().rows().iter().all(|r| !r.is_enabled()));
}

#[test]
fn a_find_between_two_notes_that_are_not_open_can_only_be_sent_away() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let log = Decisions::fold(&[proposed(
        &a,
        &b,
        EdgeType::PullsAgainst,
        0.9,
        &pair_basis(&data, &a, &b),
        1,
    )]);
    let card = card_of(&a, &b, &data, &log).unwrap().not_open();
    let picks = card.picks();
    let on: Vec<Pick> = picks
        .rows()
        .iter()
        .filter(|r| r.is_enabled())
        .map(|r| r.pick())
        .collect();
    // What is left writes to `.delu/` only.
    assert_eq!(on, [Pick::NotRelated]);
    assert!(picks.choose(Pick::Disagrees).is_none());
    assert!(picks.open_other());
}

#[test]
fn two_different_marks_are_one_line_and_one_tension() {
    let data = vault(&[
        ("a.md", "---\nsupports: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "---\npulls_against: \"[[a]]\"\n---\n# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let (card, lines) = shown(&a, &b, &data, &Decisions::default());
    assert_eq!(card.expect("a card").word(), CardWord::Disagrees);
    assert_eq!(lines, [EdgeType::PullsAgainst], "one line");
}

#[test]
fn the_same_mark_in_both_notes_is_one_line() {
    let data = vault(&[
        ("a.md", "---\nsupports: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "---\nsupports: \"[[a]]\"\n---\n# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let (_, lines) = shown(&a, &b, &data, &Decisions::default());
    assert_eq!(lines, [EdgeType::Supports]);
}

/// The one rule for a tension: a pair whose card says Disagrees, once.
#[test]
fn a_tension_is_every_pair_whose_card_says_disagrees() {
    let mut data = vault(&[
        ("a.md", "---\nsupports: \"[[b]]\"\n---\n# A\n\nA\n"),
        ("b.md", "---\npulls_against: \"[[a]]\"\n---\n# B\n\nB\n"),
        ("c.md", "---\npulls_against: \"[[d]]\"\n---\n# C\n\nC\n"),
        ("d.md", "# D\n\nD\n"),
        ("e.md", "# E\n\nA passage that says one thing.\n"),
        ("f.md", "# F\n\nA passage that says another.\n"),
        ("g.md", "---\nsupports: \"[[h]]\"\n---\n# G\n\nG\n"),
        ("h.md", "# H\n\nH\n"),
    ]);
    let (e, f) = (k("e.md"), k("f.md"));
    let log = Decisions::fold(&[proposed(
        &e,
        &f,
        EdgeType::PullsAgainst,
        0.9,
        &pair_basis(&data, &e, &f),
        7,
    )]);
    log.apply(&mut data);
    let found = Cards::new(&data, &log, &[], Seen::all());
    let pairs: Vec<(&str, &str)> = found
        .tensions()
        .map(|c| (c.open().as_str(), c.other().as_str()))
        .collect();
    assert_eq!(
        pairs,
        [("a.md", "b.md"), ("c.md", "d.md"), ("e.md", "f.md")]
    );
    let tensions: Vec<Card> = found.tensions().cloned().collect();
    let engine = PetGraphEngine::new(data).with_decisions(log);
    let list = engine.tensions_of_cards(&tensions);
    let quotes: Vec<usize> = list.iter().map(|t| t.edge.quotes.len()).collect();
    assert_eq!(quotes, [2, 0, 0], "newest first, and no quote is made up");
    assert_eq!(
        list[0].edge.quotes[0].exact,
        "A passage that says one thing."
    );
    assert_eq!(list[0].edge.reason.as_deref(), Some("Do these agree?"));
}

/// "Not related" about one passage, as this build and older ones log it: a `p:` basis of
/// two passage hashes, on the similar edge, with no ideas.
fn passage_dismissal(a: &NoteKey, b: &NoteKey, at: i64) -> RelationEvent {
    dismissed(
        a,
        b,
        EdgeType::SimilarTo,
        "p:0123456789abcdef0123456789abcdef",
        at,
    )
}

#[test]
fn not_related_about_one_passage_leaves_the_two_notes_alone() {
    let mut vault = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let line = add_edge(
        &mut vault,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let basis = pair_basis(&vault, &a, &b);
    // The dismissal before the find, and after it.
    for (passage_at, find_at) in [(1, 2), (2, 1)] {
        let mut data = vault.clone();
        let decisions = Decisions::fold(&[
            passage_dismissal(&a, &b, passage_at),
            proposed(&a, &b, EdgeType::PullsAgainst, 0.9, &basis, find_at),
        ]);
        decisions.apply(&mut data);
        let card = card_of(&a, &b, &data, &decisions).expect("the card stays");
        assert_eq!(card.word(), CardWord::Disagrees, "the find stands");
        assert!(card.find().is_some());
        assert!(
            card.sources().contains(&CardSource::SimilarTopic),
            "the two notes are still alike"
        );
        assert!(!hidden(&data, &decisions, true).contains(&line));
    }
}

#[test]
fn not_related_about_one_passage_leaves_the_pair_worth_a_check() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let decisions = Decisions::fold(&[passage_dismissal(&a, &b, 1)]);
    decisions.apply(&mut data);
    assert_eq!(check_candidates(&data, &decisions, &[]).len(), 1);
    assert_eq!(
        decisions.events().len(),
        1,
        "the log keeps it: the passage stays hidden where passages are listed"
    );
    // The same, told one event at a time, as a running app tells it.
    let mut running = Decisions::default();
    running.apply_event(passage_dismissal(&a, &b, 1));
    assert_eq!(running, decisions);
}

#[test]
fn a_dismissed_low_find_keeps_its_pair_away() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    reader_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Status::Dismissed,
        0.4,
    );
    assert!(
        check_candidates(&data, &Decisions::default(), &[]).is_empty(),
        "an explicit answer counts whatever its confidence"
    );
}

#[test]
fn a_confidence_bands_weight_is_its_lowest() {
    for band in [
        FindConfidence::Low,
        FindConfidence::Medium,
        FindConfidence::High,
    ] {
        assert_eq!(FindConfidence::from_weight(band.weight()), band);
    }
    assert_eq!(FindConfidence::Medium.weight(), Weight::new(0.5));
    assert_eq!(FindConfidence::High.weight(), Weight::new(0.8));
}

#[test]
fn an_empty_skipped_folder_skips_nothing() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    assert_eq!(check_candidates(&data, &Decisions::default(), &[]).len(), 1);
    assert_eq!(
        check_candidates(&data, &Decisions::default(), &[String::new()]).len(),
        1,
        "an empty name is no folder"
    );
}

#[test]
fn a_stale_reader_find_is_not_shown() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let id = add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Origin::Reader,
        Status::Live,
        0.9,
    );
    data.edge_mut(&id).unwrap().basis = "00000000000000000000000000000000".into();
    assert!(card_of(&a, &b, &data, &Decisions::default()).is_none());
    let current = pair_basis(&data, &a, &b);
    data.edge_mut(&id).unwrap().basis = current;
    assert!(card_of(&a, &b, &data, &Decisions::default()).is_some());
}

#[test]
fn a_skipped_folder_hides_an_old_find() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("Journal/b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("Journal/b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    let decisions = Decisions::fold(&[ev]);
    assert!(card_in(&a, &b, &data, &decisions, &[]).is_some());
    assert!(
        card_in(&a, &b, &data, &decisions, &["Journal".to_owned()]).is_none(),
        "no similar-topic line for or from a skipped note"
    );
}

// ---- what the last row says (L1, L2, L3, L8, L9)

#[test]
fn the_last_row_names_what_remains() {
    // A mark only: nothing remains.
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks()
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::TakeBack)
    );

    // A mark and a link: the link remains.
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\n[[b]]\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks()
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::JustLinked)
    );
    let PickEffect::Note { pick, .. } = effect(&card, Pick::JustLinked) else {
        panic!("taking the mark back writes");
    };
    assert_eq!(pick, Pick::JustLinked);

    // A mark and a similar source: a similar topic remains.
    let mut data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks()
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::JustSimilarTopic)
    );

    // A mark in the other note: it remains, and the message says removed from this note.
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "---\npulls_against: [[a]]\n---\n\nB\n"),
    ]);
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks()
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::RemovedFromThisNote)
    );
}

#[test]
fn a_note_that_cannot_be_written_keeps_its_words_and_loses_the_menu() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let all = cards(&a, &data, &Decisions::default(), &[], false);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].change(), &ChangeHere::CannotChange);
    assert!(all[0].picks().rows().is_empty(), "no menu at all");
    // The same note, writable: the menu is there.
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.change(), &ChangeHere::Yes);
    assert!(!card.picks().rows().is_empty());
}

#[test]
fn a_mark_of_expands_on_has_its_own_ticked_row() {
    let data = vault(&[
        ("a.md", "---\nexpands_on: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let picks = card.picks();
    assert!(
        picks
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::KeepRelation(RelationKey::ExpandsOn) && r.is_ticked()),
        "the person's own Expands on is ticked"
    );
    assert_eq!(
        effect(&card, Pick::KeepRelation(RelationKey::ExpandsOn)),
        PickEffect::Nothing(delu_graph::NothingWhy::AlreadyMarked(
            RelationKey::ExpandsOn
        ))
    );
}

#[test]
fn the_same_word_in_both_notes_takes_back_here_only() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "---\nsupports: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
    assert_eq!(card.marks_here().len(), 1);
    assert_eq!(card.marks_there().len(), 1);
    let PickEffect::Note { change, pick } = effect(&card, Pick::RemovedFromThisNote) else {
        panic!("this note's mark can be taken back");
    };
    assert_eq!(pick, Pick::RemovedFromThisNote);
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: mark_key("supports", EdgeType::Supports),
            target: b.clone()
        }]
    );
}

#[test]
fn a_neutral_pick_on_a_find_leaves_a_link() {
    let data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    let chosen = effect(&card, Pick::JustLinked);
    assert_eq!(chosen, PickEffect::Log(LogPick::JustLinked));
    assert_eq!(chosen.undo(), Some(Undo::RestoreRelation));
}

#[test]
fn a_related_link_is_a_link() {
    let data = vault(&[
        ("a.md", "---\nrelated: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert_eq!(
        card.sources(),
        &[CardSource::Link {
            from: a.clone(),
            kind: delu_graph::LinkKind::Link,
        }]
    );
}

#[test]
fn one_find_is_shown_and_gets_the_only_find_row() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let agree = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 1);
    let expands = proposed(&a, &b, EdgeType::ExpandsOn, 0.9, &basis, 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[agree, expands])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees, "the tension-first order");
    let shown = card.find().unwrap();
    assert_eq!(shown.relation(), EdgeType::Supports);
    // The card keeps each find once: what it shows is borrowed from its sources.
    assert!(
        card.sources()
            .iter()
            .any(|s| matches!(s, CardSource::Found(f) if std::ptr::eq(f.as_ref(), shown)))
    );
    assert!(
        std::mem::size_of::<CardSource>() <= 64,
        "a source stays small"
    );
    let ticked: Vec<Pick> = card
        .picks()
        .rows()
        .iter()
        .filter(|r| r.is_ticked())
        .map(|r| r.pick())
        .collect();
    assert_eq!(ticked, vec![Pick::Agrees], "one find, one row");
}

// ---- candidates (§3, §4.2, §5.1)

#[test]
fn a_marked_pair_is_never_a_candidate() {
    let mut data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    assert!(check_candidates(&data, &Decisions::default(), &[]).is_empty());
}

#[test]
fn a_marked_pair_is_never_a_candidate_from_either_note() {
    let mut data = vault(&[
        ("a.md", "# A\n\nA\n"),
        ("b.md", "---\nexpands_on: [[a]]\n---\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SameQuestion,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.8,
    );
    assert!(check_candidates(&data, &Decisions::default(), &[]).is_empty());
}

#[test]
fn skipped_folders_are_left_out() {
    let mut data = GraphData::default();
    let (a, b) = (k("a.md"), k("Journal/b.md"));
    data.add_note(a.clone(), "A", 4, 0x11, false);
    data.add_note(b.clone(), "B", 4, 0x22, false);
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    assert!(check_candidates(&data, &Decisions::default(), &[]).len() == 1);
    assert!(check_candidates(&data, &Decisions::default(), &["Journal".to_owned()]).is_empty());
}

#[test]
fn a_find_whose_passage_changed_no_longer_blocks_its_pair() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let current = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    assert!(check_candidates(&data, &Decisions::fold(&[current]), &[]).is_empty());
    let changed = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        "00000000000000000000000000000000",
        2,
    );
    assert_eq!(
        check_candidates(&data, &Decisions::fold(&[changed]), &[]).len(),
        1
    );
}

#[test]
fn a_dismissed_pair_does_not_come_back_until_a_passage_changes() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let same = dismissed(&a, &b, EdgeType::SimilarTo, &pair_basis(&data, &a, &b), 1);
    assert!(check_candidates(&data, &Decisions::fold(&[same]), &[]).is_empty());
    let changed = dismissed(
        &a,
        &b,
        EdgeType::SimilarTo,
        "00000000000000000000000000000000",
        2,
    );
    assert_eq!(
        check_candidates(&data, &Decisions::fold(&[changed]), &[]).len(),
        1
    );
}

#[test]
fn similar_and_same_question_pairs_are_candidates_best_first() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.5,
    );
    add_edge(
        &mut data,
        EdgeType::SameQuestion,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.8,
    );
    let found = check_candidates(&data, &Decisions::default(), &[]);
    assert_eq!(found.len(), 1, "the same pair is one candidate");
    assert_eq!(
        found[0].score,
        Weight::new(0.8),
        "the best score of the pair"
    );
}

#[test]
fn a_link_does_not_remove_a_candidate() {
    let mut data = vault(&[("a.md", "# A\n\n[[b]]\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    assert_eq!(check_candidates(&data, &Decisions::default(), &[]).len(), 1);
}

// ---- the last line of the list (§5.2)

fn facts(ai: AiFact, similar: SimilarFact, files: FilesFact) -> LastLineFacts {
    LastLineFacts {
        ai,
        similar,
        files,
        dismissed: None,
        sitting: Sitting::Fresh,
    }
}

#[test]
fn the_last_line_has_one_offer_per_case_of_the_table() {
    // No AI.
    assert_eq!(
        last_line(&facts(AiFact::None, SimilarFact::Off, FilesFact::Missing)),
        Some(Offer::TurnOnSimilar { download: true })
    );
    assert_eq!(
        last_line(&facts(AiFact::None, SimilarFact::Off, FilesFact::There)),
        Some(Offer::TurnOnSimilar { download: false })
    );
    assert_eq!(
        last_line(&facts(AiFact::None, SimilarFact::On, FilesFact::There)),
        Some(Offer::SetUp)
    );
    // AI on.
    assert_eq!(
        last_line(&facts(AiFact::On, SimilarFact::On, FilesFact::There)),
        None,
        "no line and no space"
    );
    assert_eq!(
        last_line(&facts(AiFact::On, SimilarFact::Off, FilesFact::Missing)),
        Some(Offer::TurnOnBoth { download: true })
    );
    assert_eq!(
        last_line(&facts(AiFact::On, SimilarFact::Off, FilesFact::There)),
        Some(Offer::TurnOnBoth { download: false })
    );
    // AI connected and switched off.
    assert_eq!(
        last_line(&facts(AiFact::Off, SimilarFact::On, FilesFact::There)),
        Some(Offer::TurnOnAgree)
    );
    assert_eq!(
        last_line(&facts(AiFact::Off, SimilarFact::Off, FilesFact::Missing)),
        Some(Offer::TurnOnBoth { download: true })
    );
}

#[test]
fn a_dismissed_pair_hides_the_line_until_a_fact_changes() {
    let mut f = facts(AiFact::On, SimilarFact::Off, FilesFact::Missing);
    f.dismissed = LinePair::new(AiFact::On, SimilarFact::Off);
    assert_eq!(last_line(&f), None);
    f.similar = SimilarFact::On;
    assert_eq!(
        last_line(&f),
        None,
        "AI on and similar on has no line anyway"
    );
    f.ai = AiFact::Off;
    assert_eq!(
        last_line(&f),
        Some(Offer::TurnOnAgree),
        "a change in either fact brings the line that fits"
    );
}

#[test]
fn files_there_or_missing_is_no_part_of_the_dismissed_pair() {
    let mut f = facts(AiFact::None, SimilarFact::Off, FilesFact::Missing);
    f.dismissed = LinePair::new(AiFact::None, SimilarFact::Off);
    assert_eq!(last_line(&f), None);
    f.files = FilesFact::There;
    assert_eq!(last_line(&f), None);
}

#[test]
fn set_up_waits_after_similar_notes_were_turned_on_with_no_ai() {
    let mut f = facts(AiFact::None, SimilarFact::On, FilesFact::There);
    f.sitting = Sitting::JustTurnedOn;
    assert_eq!(last_line(&f), None);
    f.sitting = Sitting::SawListWithFiles;
    assert_eq!(last_line(&f), Some(Offer::SetUp));
    f.sitting = Sitting::Fresh;
    assert_eq!(last_line(&f), Some(Offer::SetUp));
}

#[test]
fn a_line_pair_exists_for_every_pair_but_one() {
    for ai in [AiFact::None, AiFact::On, AiFact::Off] {
        for similar in [SimilarFact::On, SimilarFact::Off] {
            match LinePair::new(ai, similar) {
                None => assert_eq!((ai, similar), (AiFact::On, SimilarFact::On)),
                Some(pair) => {
                    assert_eq!((pair.ai(), pair.similar()), (ai, similar));
                }
            }
        }
    }
}

// ---- old saved proposals and answers (§7, slice 4)

#[test]
fn a_dismissed_proposal_stays_not_related_and_a_low_one_is_not_lost() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let p = proposed(&a, &b, EdgeType::Supports, 0.4, &basis, 1);
    let d = dismissed(&a, &b, EdgeType::Supports, &basis, 2);
    let saved = saved_finds(&Decisions::fold(&[p, d]), &data);
    assert_eq!(saved.len(), 1, "an answer never drops its find");
    assert_eq!(saved[0].answer(), FindAnswer::NotRelated);
    assert_eq!(saved[0].find().confidence(), FindConfidence::Low);
}

#[test]
fn a_saved_find_whose_passages_changed_is_outdated() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let stale = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        "00000000000000000000000000000000",
        1,
    );
    let saved = saved_finds(&Decisions::fold(&[stale]), &data);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].answer(), FindAnswer::Outdated);
    let current = proposed(
        &a,
        &b,
        EdgeType::Supports,
        0.6,
        &pair_basis(&data, &a, &b),
        2,
    );
    let saved = saved_finds(&Decisions::fold(&[current]), &data);
    assert_eq!(saved[0].answer(), FindAnswer::Open);
}

#[test]
fn a_taken_back_answer_reads_as_taken_back() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let basis = pair_basis(&data, &a, &b);
    let p = proposed(&a, &b, EdgeType::Supports, 0.6, &basis, 1);
    let c = confirmed(&a, &b, EdgeType::Supports, "supports", 2);
    let r = RelationEvent::Removed {
        eid: "r1".into(),
        edge: EdgeId::derive(EdgeType::Supports, a.as_str(), b.as_str(), ""),
        ty: EdgeType::Supports,
        a: a.clone(),
        b: b.clone(),
        a_idea: None,
        b_idea: None,
        by: Actor::User,
        undo: false,
        at: 3,
    };
    let saved = saved_finds(&Decisions::fold(&[p, c, r]), &data);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].answer(), FindAnswer::TakenBack);
}

#[test]
fn taking_a_mark_back_settles_the_find_too() {
    let data = vault(&[
        ("a.md", "---\nsupports: [[b]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::PullsAgainst,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    let PickEffect::NoteAndSettle { change, log } = effect(&card, Pick::TakeBack) else {
        panic!("a mark with a find under it settles it");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(log, LogPick::TakeBack);
    assert_eq!(
        effect(&card, Pick::TakeBack).undo(),
        Some(Undo::NoteAndRestore)
    );
}

#[test]
fn a_find_of_another_kind_gets_its_own_ticked_row() {
    let data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(
        &a,
        &b,
        EdgeType::ExpandsOn,
        0.6,
        &pair_basis(&data, &a, &b),
        1,
    );
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    let picks = card.picks();
    assert!(
        picks
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::KeepRelation(RelationKey::ExpandsOn) && r.is_ticked()),
        "Expands on is its own row, ticked, at the top"
    );
    assert_eq!(
        picks.rows()[0].pick(),
        Pick::KeepRelation(RelationKey::ExpandsOn)
    );
    let PickEffect::Note { change, .. } = effect(&card, Pick::KeepRelation(RelationKey::ExpandsOn))
    else {
        panic!("keeping the find writes its key");
    };
    assert_eq!(change.note(), &a);
    assert!(matches!(
        change.ops(),
        [NoteOp::Add { key: RelationKey::ExpandsOn, target }] if target == &b
    ));
}

/// Two notes have one find drawn and counted, whichever way round each path named them: the
/// tension, then the surest (§3).
#[test]
fn two_finds_for_the_same_notes_leave_one_in_the_graph() {
    for (from, to) in [("a.md", "b.md"), ("b.md", "a.md")] {
        let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
        let (a, b) = (k("a.md"), k("b.md"));
        let margin = reader_edge(&mut data, EdgeType::PullsAgainst, &a, &b, Status::Live, 0.7);
        let pair = reader_edge(
            &mut data,
            EdgeType::Supports,
            &k(from),
            &k(to),
            Status::Proposed,
            0.9,
        );
        let hidden = hidden(&data, &Decisions::default(), true);
        assert_eq!(hidden, vec![pair], "the tension is the one shown");
        assert!(!hidden.contains(&margin));
        let all = cards(&a, &data, &Decisions::default(), &[], true);
        assert_eq!(all.len(), 1, "one card");
    }
}

/// A low answer is never a relation: below the medium band it is drawn nowhere.
#[test]
fn a_low_find_is_not_drawn_and_a_medium_one_is() {
    assert_eq!(
        FindConfidence::from_weight(Weight::new(0.49)),
        FindConfidence::Low
    );
    assert_eq!(
        FindConfidence::from_weight(Weight::new(0.5)),
        FindConfidence::Medium
    );
    for (weight, drawn) in [(0.4, false), (0.6, true)] {
        let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
        let (a, b) = (k("a.md"), k("b.md"));
        let id = reader_edge(
            &mut data,
            EdgeType::PullsAgainst,
            &a,
            &b,
            Status::Live,
            weight,
        );
        let hidden = hidden(&data, &Decisions::default(), true);
        assert_eq!(!hidden.contains(&id), drawn, "weight {weight}");
        assert_eq!(
            cards(&a, &data, &Decisions::default(), &[], true).len(),
            usize::from(drawn)
        );
    }
}

/// With what Delu finds switched off, no find is drawn or on a card; the person's mark stays.
/// An edge already out of the drawing is still what its card stood on.
#[test]
fn switched_off_leaves_marks_and_no_finds() {
    let mut data = vault(&[
        ("a.md", "---\nsupports: [[c]]\n---\n\nA\n"),
        ("b.md", "# B\n\nB\n"),
        ("c.md", "# C\n\nC\n"),
    ]);
    let (a, b) = (k("a.md"), k("b.md"));
    let id = reader_edge(&mut data, EdgeType::PullsAgainst, &a, &b, Status::Live, 0.7);
    let log = Decisions::default();
    assert_eq!(hidden(&data, &log, false), vec![id.clone()]);
    let off = Seen {
        finds: false,
        saved_finds: true,
    };
    let shown = Cards::new(&data, &log, &[], off).of(&a, true);
    assert_eq!(shown.len(), 1, "the mark alone");
    assert_eq!(shown[0].other(), &k("c.md"));
}

/// A margin note dismissed answers the find, and leaves the similar topic where it was.
#[test]
fn a_dismissed_margin_note_leaves_the_similar_topic() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.9,
    );
    reader_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Status::Dismissed,
        0.7,
    );
    let pair = reader_edge(&mut data, EdgeType::Supports, &a, &b, Status::Proposed, 0.9);
    let log = Decisions::default();
    let all = cards(&a, &data, &log, &[], true);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].word(), CardWord::SimilarTopic);
    assert_eq!(hidden(&data, &log, true), vec![pair]);
}

/// Not related takes the device's line with the find.
#[test]
fn not_related_takes_the_similar_line_too() {
    let mut data = vault(&[("a.md", "# A\n\nA\n"), ("b.md", "# B\n\nB\n")]);
    let (a, b) = (k("a.md"), k("b.md"));
    let similar = add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.9,
    );
    let log = Decisions::fold(&[dismissed(
        &a,
        &b,
        EdgeType::Supports,
        &pair_basis(&data, &a, &b),
        2,
    )]);
    log.apply(&mut data);
    assert!(hidden(&data, &log, true).contains(&similar));
    assert!(cards(&a, &data, &log, &[], true).is_empty());
}
