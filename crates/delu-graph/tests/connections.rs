//! The rules behind one Connections card per pair of notes (ai-connections §3, §5.1, §5.2,
//! §5.5), the marks a person can make, the candidate filter and the last line of the list.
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
    Actor, AiFact, CardSource, CardWord, ChangeHere, Decisions, Edge, EdgeId, EdgeType, Evidence,
    FilesFact, FindAnswer, FindConfidence, GraphData, LastLineFacts, LinePair, NoteKey, NoteOp,
    Offer, Origin, Pick, PickEffect, RelationEvent, RelationKey, SimilarFact, Sitting, Status,
    Weight, Wrote, cards, check_candidates, last_line, pick_effect, saved_finds,
};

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

/// Two notes, a and b, with content hashes 0x11 and 0x22.
fn pair() -> (GraphData, NoteKey, NoteKey) {
    let mut data = GraphData::default();
    let (a, b) = (k("a.md"), k("b.md"));
    data.add_note(a.clone(), "A", 4, 0x11, false);
    data.add_note(b.clone(), "B", 4, 0x22, false);
    (data, a, b)
}

fn basis(a: u64, b: u64) -> String {
    format!("{a:016x}{b:016x}")
}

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
    if let Some(key) = ty.frontmatter_key()
        && origin == Origin::Authored
    {
        e.key = Some(key.to_owned());
        // As extract writes a frontmatter mark: the link's own anchor says which note
        // holds it (an undirected edge loses the direction).
        e.evidence.push(evidence(from, "the link"));
    }
    data.add_edge(e);
    id
}

fn link(data: &mut GraphData, from: &NoteKey, to: &NoteKey) {
    add_edge(
        data,
        EdgeType::LinksTo,
        from,
        to,
        Origin::Authored,
        Status::Live,
        1.0,
    );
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

fn card_of(
    open: &NoteKey,
    other: &NoteKey,
    data: &GraphData,
    decisions: &Decisions,
) -> Option<delu_graph::Card> {
    let all = cards(open, data, decisions);
    assert!(
        all.iter().filter(|c| c.other() == other).count() <= 1,
        "one card per pair"
    );
    all.into_iter().find(|c| c.other() == other)
}

/// The effect of pressing a row the card offers.
fn effect(card: &delu_graph::Card, pick: Pick) -> PickEffect {
    let picks = card.picks();
    let chosen = picks
        .choose(pick)
        .unwrap_or_else(|| panic!("{pick:?} is not offered"));
    pick_effect(chosen)
}

// ---- one thing per pair (§5.5, §3)

#[test]
fn a_link_and_device_finds_make_one_card_that_says_linked() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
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
    let cards = cards(&a, &data, &Decisions::default());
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
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Embeds,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.sources().iter().any(
        |s| matches!(s, CardSource::Link { kind, .. } if *kind == delu_graph::LinkKind::Embed)
    ));
}

#[test]
fn the_word_is_the_same_whichever_note_is_open() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let from_a = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let from_b = card_of(&b, &a, &data, &Decisions::default()).unwrap();
    assert_eq!(from_a.word(), CardWord::Agrees);
    assert_eq!(
        from_b.word(),
        CardWord::Agrees,
        "the same word from both notes"
    );
}

#[test]
fn a_mark_takes_the_place_of_a_link() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.word(), CardWord::Disagrees);
}

#[test]
fn a_find_takes_the_place_of_a_link() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    let ev = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
    assert!(card.find().is_some());
}

#[test]
fn a_low_confidence_answer_is_never_a_relation() {
    let (data, a, b) = pair();
    let low = proposed(&a, &b, EdgeType::Supports, 0.4, &basis(0x11, 0x22), 1);
    assert!(card_of(&a, &b, &data, &Decisions::fold(&[low])).is_none());
    let medium = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[medium])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
}

#[test]
fn a_low_confidence_tension_is_not_a_relation_but_a_medium_one_is() {
    let (mut data, a, b) = pair();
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
    // The same pair, now with a medium find: still one card.
    let all = cards(&a, &data, &Decisions::default());
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].word(), CardWord::Disagrees);
}

#[test]
fn two_marks_that_differ_say_disagrees() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let from_a = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let from_b = card_of(&b, &a, &data, &Decisions::default()).unwrap();
    assert_eq!(from_a.word(), CardWord::Disagrees, "tension first");
    assert_eq!(from_b.word(), CardWord::Disagrees);
}

#[test]
fn a_mark_in_the_other_note_can_only_change_there() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let from_a = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(from_a.change(), &ChangeHere::OnlyInOtherNote(b.clone()));
    let from_b = card_of(&b, &a, &data, &Decisions::default()).unwrap();
    assert_eq!(from_b.change(), &ChangeHere::Yes);
}

#[test]
fn a_dismissed_find_leaves_but_the_link_stays() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    let ev = dismissed(&a, &b, EdgeType::Supports, &basis(0x11, 0x22), 1);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    assert_eq!(card.word(), CardWord::Linked);
    assert!(card.find().is_none());
}

#[test]
fn a_find_whose_passage_changed_is_dropped() {
    let (data, a, b) = pair();
    let old = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0xAA, 0xBB), 1);
    assert!(card_of(&a, &b, &data, &Decisions::fold(&[old])).is_none());
}

#[test]
fn the_delu_question_stays_only_while_its_relation_stands() {
    let (mut data, a, b) = pair();
    let ev = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    assert!(card.question().is_some());
    // The person picks the same relation: the question stays.
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    assert!(
        card_of(&a, &b, &data, &decisions)
            .unwrap()
            .question()
            .is_some()
    );
    // The person picks the other one: the question goes.
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    assert!(
        card_of(&a, &b, &data, &decisions)
            .unwrap()
            .question()
            .is_none()
    );
}

#[test]
fn a_device_same_question_alone_is_a_similar_topic() {
    let (mut data, a, b) = pair();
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

#[test]
fn picking_agrees_writes_supports_in_this_note() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note(change) = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(change.ops().len(), 1);
    assert!(matches!(
        change.ops()[0],
        NoteOp::Add { key: RelationKey::Supports, ref target } if target == &b
    ));
}

#[test]
fn picking_the_other_one_moves_the_key_in_one_change() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note(change) = effect(&card, Pick::Agrees) else {
        panic!("a pick that marks writes");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(
        change.ops(),
        &[
            NoteOp::Remove {
                key: RelationKey::PullsAgainst,
                target: b.clone()
            },
            NoteOp::Add {
                key: RelationKey::Supports,
                target: b.clone()
            },
        ]
    );
    let undo = change.undo();
    assert_eq!(undo.note(), &a);
    assert_eq!(
        undo.ops(),
        &[
            NoteOp::Remove {
                key: RelationKey::Supports,
                target: b.clone()
            },
            NoteOp::Add {
                key: RelationKey::PullsAgainst,
                target: b.clone()
            },
        ]
    );
}

#[test]
fn just_a_similar_topic_takes_the_mark_back_and_says_what_it_was() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note(change) = effect(&card, Pick::JustSimilarTopic) else {
        panic!("taking a mark back writes");
    };
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: RelationKey::Supports,
            target: b.clone()
        }]
    );
    assert!(matches!(
        effect(&card, Pick::JustSimilarTopic).undo(),
        Some(delu_graph::Undo::Note(_))
    ));
}

#[test]
fn a_pick_that_is_not_offered_has_no_row() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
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
fn a_mark_in_the_other_note_refuses_every_relation_pick() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let picks = card.picks();
    assert!(picks.open_other(), "the menu offers Open that note");
    for pick in [
        Pick::Agrees,
        Pick::Disagrees,
        Pick::JustSimilarTopic,
        Pick::JustLinked,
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
            .any(|r| r.pick() == Pick::JustSimilarTopic),
        "the neutral row is there, disabled"
    );
}

#[test]
fn picking_the_found_agreement_writes_its_key_in_this_note() {
    let (data, a, b) = pair();
    // Delu found that b supports a.
    let ev = proposed(&b, &a, EdgeType::Supports, 0.6, &basis(0x22, 0x11), 1);
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    let PickEffect::Note(change) = effect(&card, Pick::Agrees) else {
        panic!("keeping a find writes the person's key");
    };
    assert_eq!(change.note(), &a, "always the open note");
    assert!(matches!(
        change.ops(),
        [NoteOp::Add { key: RelationKey::Supports, target }] if target == &b
    ));
}

#[test]
fn not_related_writes_no_note_and_can_be_undone() {
    let (data, a, b) = pair();
    let ev = proposed(&a, &b, EdgeType::PullsAgainst, 0.6, &basis(0x11, 0x22), 1);
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    let chosen = effect(&card, Pick::NotRelated);
    assert!(matches!(
        chosen,
        PickEffect::Log(delu_graph::LogPick::NotRelated)
    ));
    assert_eq!(chosen.undo(), Some(delu_graph::Undo::RestoreRelation));
}

#[test]
fn picking_what_is_already_there_says_already_marked() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(
        effect(&card, Pick::Agrees),
        PickEffect::Nothing(delu_graph::NothingWhy::AlreadyMarked(RelationKey::Supports))
    );
}

// ---- candidates (§3, §4.2, §5.1)

#[test]
fn a_marked_pair_is_never_a_candidate() {
    let (mut data, a, b) = pair();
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
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    assert!(check_candidates(&data, &Decisions::default(), &[]).is_empty());
}

#[test]
fn a_marked_pair_is_never_a_candidate_from_either_note() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::SameQuestion,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.8,
    );
    add_edge(
        &mut data,
        EdgeType::ExpandsOn,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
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
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let current = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    assert!(check_candidates(&data, &Decisions::fold(&[current]), &[]).is_empty());
    let changed = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0xAA, 0xBB), 2);
    assert_eq!(
        check_candidates(&data, &Decisions::fold(&[changed]), &[]).len(),
        1
    );
}

#[test]
fn a_dismissed_pair_does_not_come_back_until_a_passage_changes() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::SimilarTo,
        &a,
        &b,
        Origin::Computed,
        Status::Live,
        0.7,
    );
    let same = dismissed(&a, &b, EdgeType::SimilarTo, &basis(0x11, 0x22), 1);
    assert!(check_candidates(&data, &Decisions::fold(&[same]), &[]).is_empty());
    let changed = dismissed(&a, &b, EdgeType::SimilarTo, &basis(0xAA, 0xBB), 2);
    assert_eq!(
        check_candidates(&data, &Decisions::fold(&[changed]), &[]).len(),
        1
    );
}

#[test]
fn similar_and_same_question_pairs_are_candidates_best_first() {
    let (mut data, a, b) = pair();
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
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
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
fn a_pair_with_no_line_cannot_be_dismissed() {
    assert_eq!(LinePair::new(AiFact::On, SimilarFact::On), None);
    assert_eq!(
        LinePair::new(AiFact::Off, SimilarFact::Off),
        Some(LinePair::new(AiFact::Off, SimilarFact::Off).unwrap())
    );
}

// ---- old saved proposals and answers (§7, slice 4)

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

#[test]
fn an_old_proposal_reads_as_an_open_find() {
    let (a, b) = (k("a.md"), k("b.md"));
    let ev = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let saved = saved_finds(&Decisions::fold(&[ev]));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].answer(), FindAnswer::Open);
    assert_eq!(saved[0].find().relation(), EdgeType::Supports);
    assert_eq!(saved[0].find().confidence(), FindConfidence::Medium);
    assert_eq!(saved[0].find().passages().len(), 2);
}

#[test]
fn an_answered_proposal_keeps_its_find() {
    let (a, b) = (k("a.md"), k("b.md"));
    let p = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let c = confirmed(&a, &b, EdgeType::Supports, "supports", 2);
    let saved = saved_finds(&Decisions::fold(&[p, c]));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].answer(), FindAnswer::Kept);
    assert_eq!(saved[0].find().relation(), EdgeType::Supports);
}

#[test]
fn a_dismissed_proposal_stays_not_related_and_a_low_one_is_not_lost() {
    let (a, b) = (k("a.md"), k("b.md"));
    let p = proposed(&a, &b, EdgeType::Supports, 0.4, &basis(0x11, 0x22), 1);
    let d = dismissed(&a, &b, EdgeType::Supports, &basis(0x11, 0x22), 2);
    let saved = saved_finds(&Decisions::fold(&[p, d]));
    assert_eq!(saved.len(), 1, "an answer never drops its find");
    assert_eq!(saved[0].answer(), FindAnswer::NotRelated);
    assert_eq!(saved[0].find().confidence(), FindConfidence::Low);
}

// ---- more edge cases

#[test]
fn a_low_find_is_no_source_of_a_card_a_link_makes() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    let low = proposed(&a, &b, EdgeType::Supports, 0.4, &basis(0x11, 0x22), 1);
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
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let ev = proposed(&a, &b, EdgeType::PullsAgainst, 0.9, &basis(0x11, 0x22), 1);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees, "the person's word stands");
    assert!(card.question().is_none());
}

#[test]
fn two_finds_of_different_words_put_the_tension_first() {
    let (data, a, b) = pair();
    let agree = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let disagree = proposed(&a, &b, EdgeType::PullsAgainst, 0.6, &basis(0x11, 0x22), 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[agree, disagree])).unwrap();
    assert_eq!(card.word(), CardWord::Disagrees);
    assert!(
        card.find().is_some(),
        "the ticked relation is the shown one"
    );
}

#[test]
fn a_link_from_the_other_note_is_one_card_that_names_where_it_is() {
    let (mut data, a, b) = pair();
    link(&mut data, &b, &a);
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
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    link(&mut data, &b, &a);
    let all = cards(&a, &data, &Decisions::default());
    assert_eq!(all.len(), 1);
    let links = all[0]
        .sources()
        .iter()
        .filter(|s| matches!(s, CardSource::Link { .. }))
        .count();
    assert_eq!(links, 2);
}

#[test]
fn marks_in_both_notes_leave_the_menu_here() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert_eq!(card.change(), &ChangeHere::Yes);
    assert_eq!(card.marks_here(), vec![RelationKey::Supports]);
    assert_eq!(card.marks_there(), vec![RelationKey::PullsAgainst]);
    assert_eq!(card.word(), CardWord::Disagrees, "tension first");
}

#[test]
fn taking_a_mark_back_changes_only_this_note() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &b,
        &a,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    let PickEffect::Note(change) = effect(&card, Pick::JustSimilarTopic) else {
        panic!("this note's mark can be taken back");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(
        change.ops(),
        &[NoteOp::Remove {
            key: RelationKey::Supports,
            target: b.clone()
        }]
    );
}

#[test]
fn not_related_on_a_mark_only_card_does_nothing() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let card = card_of(&a, &b, &data, &Decisions::default()).unwrap();
    assert!(
        card.picks().choose(Pick::NotRelated).is_none(),
        "a card with a mark is not a find"
    );
}

#[test]
fn a_dismissed_reader_edge_is_not_a_find() {
    let (mut data, a, b) = pair();
    link(&mut data, &a, &b);
    add_edge(
        &mut data,
        EdgeType::PullsAgainst,
        &a,
        &b,
        Origin::Reader,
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
    let (mut data, a, b) = pair();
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

#[test]
fn a_confirmed_decision_is_a_mark_card() {
    let (data, a, b) = pair();
    let p = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
    let c = confirmed(&a, &b, EdgeType::Supports, "supports", 2);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[p, c])).unwrap();
    assert_eq!(card.word(), CardWord::Agrees);
    assert_eq!(card.marks_here(), vec![RelationKey::Supports]);
    assert_eq!(card.change(), &ChangeHere::Yes);
}

#[test]
fn a_taken_back_answer_reads_as_taken_back() {
    let (a, b) = (k("a.md"), k("b.md"));
    let p = proposed(&a, &b, EdgeType::Supports, 0.6, &basis(0x11, 0x22), 1);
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
    let saved = saved_finds(&Decisions::fold(&[p, c, r]));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].answer(), FindAnswer::TakenBack);
}

#[test]
fn taking_a_mark_back_settles_the_find_too() {
    let (mut data, a, b) = pair();
    add_edge(
        &mut data,
        EdgeType::Supports,
        &a,
        &b,
        Origin::Authored,
        Status::Live,
        1.0,
    );
    let ev = proposed(&a, &b, EdgeType::PullsAgainst, 0.6, &basis(0x11, 0x22), 1);
    let decisions = Decisions::fold(&[ev]);
    let card = card_of(&a, &b, &data, &decisions).unwrap();
    let PickEffect::NoteAndSettle { change, log } = effect(&card, Pick::JustSimilarTopic) else {
        panic!("a mark with a find under it settles it");
    };
    assert_eq!(change.note(), &a);
    assert_eq!(log, delu_graph::LogPick::JustSimilarTopic);
    assert!(matches!(
        effect(&card, Pick::JustSimilarTopic).undo(),
        Some(delu_graph::Undo::NoteAndRestore(_))
    ));
}

#[test]
fn a_find_of_another_kind_gets_its_own_ticked_row() {
    let (data, a, b) = pair();
    let ev = proposed(&a, &b, EdgeType::ExpandsOn, 0.6, &basis(0x11, 0x22), 1);
    let card = card_of(&a, &b, &data, &Decisions::fold(&[ev])).unwrap();
    let picks = card.picks();
    assert!(
        picks
            .rows()
            .iter()
            .any(|r| r.pick() == Pick::KeepFind && r.is_ticked()),
        "Expands on is its own row, ticked, at the top"
    );
    assert_eq!(picks.rows()[0].pick(), Pick::KeepFind);
    let PickEffect::Note(change) = effect(&card, Pick::KeepFind) else {
        panic!("keeping the find writes its key");
    };
    assert_eq!(change.note(), &a);
    assert!(matches!(
        change.ops(),
        [NoteOp::Add { key: RelationKey::ExpandsOn, target }] if target == &b
    ));
}
