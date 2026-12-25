//! What Delu finds counts at once, and the card's menu changes it (ai-connections §5.1, §5.5).
//! Library data is temporary; no model is connected.

use super::{draw, open_files};
use crate::app::{View, Workspace};
use delu_graph::{CardWord, EdgeType};
use gpui::{Entity, TestAppContext, VisualTestContext};

const DESKTOP: (f32, f32) = (1440., 900.);
pub(super) const HERE: &str = "---\ndelu-id: 01CARDSELF\n---\n# Dull tools\n\nPick the dull tool and keep it for ten years.\n";
pub(super) const THERE: &str =
    "---\ndelu-id: 01CARDSRC\n---\n# New tools\n\nI replace every tool after six weeks.\n";
const OTHER: &str = "New tools.md";

/// The log as an older build left it: an answer waiting for a yes or a no.
pub(super) fn unanswered(relation: &str, ty: EdgeType) -> (String, String) {
    let quote = |note: &str, text: &str, exact: &str| {
        let start = text.find(exact).expect("the quote stands in its note");
        serde_json::json!({
            "note": note, "block": 1,
            "anchor": {"exact": exact, "prefix": "", "suffix": "", "start": start, "end": start + exact.len()},
            "cut": false,
        })
    };
    let (mine, theirs) = (
        "Pick the dull tool and keep it for ten years.",
        "I replace every tool after six weeks.",
    );
    let line = serde_json::json!({
        "ev": "proposed", "eid": "ev-card-1",
        "edge": delu_graph::EdgeId::derive(ty, "Dull tools.md", OTHER, "").as_str(),
        "type": relation, "a": "Dull tools.md", "b": OTHER,
        "evidence": [quote("Dull tools.md", HERE, mine), quote(OTHER, THERE, theirs)],
        "by": "ai", "model": "mock", "reason": "Can a tool kept ten years be replaced in six weeks?",
        "confidence": 8000,
        "basis": crate::delu_graph::build::passage_basis(
            delu_graph::content_hash(mine), delu_graph::content_hash(theirs)),
        "at": 2,
    });
    (
        ".delu/graph/relations.jsonl".to_owned(),
        format!("{line}\n"),
    )
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    here: &str,
    there: &str,
    log: Option<(String, String)>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let mut files = vec![
        ("Dull tools".to_owned(), here.to_owned()),
        ("New tools".to_owned(), there.to_owned()),
    ];
    files.extend(log);
    open_beside(cx, &files)
}

/// "Dull tools" open, with its connections beside it.
fn open_beside<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open_files(cx, files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Dull tools")
            .map(|e| e.id.clone())
            .expect("the open note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, DESKTOP);
    (ws, cx)
}

fn found(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open(
        cx,
        HERE,
        THERE,
        Some(unanswered("pulls_against", EdgeType::PullsAgainst)),
    )
}

fn bytes(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) -> String {
    let path = ws.read_with(cx, |w, _| {
        let id = &w
            .entries
            .iter()
            .find(|e| e.title == title)
            .expect("the note")
            .id;
        w.store.file_path(&w.store.key(id)).expect("a file")
    });
    std::fs::read_to_string(path).expect("the note's text")
}

fn click(ws: &Entity<Workspace>, cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    cx.simulate_click(at.center(), gpui::Modifiers::none());
    draw(cx, ws, DESKTOP);
}

/// The open note's card for the other one: its word, and whether Delu's question stands.
fn card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<(CardWord, bool)> {
    ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_card_with(&me, OTHER, cx)
            .map(|c| (c.word(), c.question().is_some()))
    })
}

fn message(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, _| w.gx.toast.as_ref().map(|t| t.text.clone()))
}

const LINE: &str = "gx-card-line-New tools.md";

/// An unanswered suggestion from an older build is simply there: listed, counted, with its
/// line, and nothing is asked of the writer, written into a note, or left to confirm.
#[gpui::test]
fn an_old_unanswered_find_shows_at_once_and_writes_nothing(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    assert_eq!(card(&ws, cx), Some((CardWord::Disagrees, true)));
    assert!(cx.debug_bounds("gx-group-tensions").is_some());
    assert!(cx.debug_bounds(LINE).is_some(), "the card's line");
    let counts = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let c = w.gx_panel_counts(&me, cx);
        (c.all, c.tensions, w.gx_counts(cx))
    });
    assert_eq!(
        counts,
        (1, 1, 1),
        "in the list, under the filter and on the chip"
    );
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
    assert_eq!(bytes(&ws, cx, "New tools"), THERE);
    for gone in [
        "gx-proposed",
        "gx-confirm",
        "gx-proposal-card",
        "gx-compare-keep",
    ] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
}

/// Picking writes one header line in the open note only; one Undo brings back the file,
/// the word and Delu's question.
#[gpui::test]
fn picking_agrees_writes_one_line_and_undo_brings_everything_back(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    click(&ws, cx, LINE);
    assert!(
        cx.debug_bounds("gx-card-foot").is_some(),
        "whose word it is"
    );
    click(&ws, cx, "gx-pick-0");
    assert_eq!(message(&ws, cx).as_deref(), Some("Marked as agreeing"));
    assert_eq!(card(&ws, cx).map(|c| c.0), Some(CardWord::Agrees));
    let written = bytes(&ws, cx, "Dull tools");
    assert!(
        written.contains("supports:") && written.contains("[[New tools]]"),
        "{written}"
    );
    assert_eq!(
        bytes(&ws, cx, "New tools"),
        THERE,
        "the other note is not touched"
    );
    assert!(cx.debug_bounds("gx-pick-0").is_none(), "the menu closed");

    click(&ws, cx, "gx-undo");
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
    assert_eq!(card(&ws, cx), Some((CardWord::Disagrees, true)));
}

/// On a phone the message's Undo is a touch target, and a tap on the message stays on it.
#[gpui::test]
fn the_phone_message_has_a_touch_sized_undo(cx: &mut TestAppContext) {
    const PHONE: (f32, f32) = (390., 844.);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = found(cx);
    let before = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_card_with(&me, OTHER, cx).expect("the card")
    });
    ws.update_in(cx, |w, window, cx| {
        w.gx_pick(&before, delu_graph::Pick::Agrees, window, cx);
    });
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    let message = cx.debug_bounds("gx-toast").expect("the message");
    let undo = cx.debug_bounds("gx-undo").expect("its Undo");
    assert!(
        f32::from(undo.size.height) >= 48.
            && undo.top() >= message.top()
            && undo.bottom() <= message.bottom()
            && message.left() >= gpui::px(0.)
            && message.right() <= gpui::px(PHONE.0),
        "{message:?} {undo:?}"
    );
    cx.simulate_click(undo.center(), gpui::Modifiers::none());
    draw(cx, &ws, PHONE);
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A picked card stays where the pointer is while the message is up, and takes its new group
/// when the message goes, so headings and counts agree. The pick is the writer's own relation,
/// so the new group is Links (DESIGN.md §7, one home per connection).
#[gpui::test]
fn a_picked_card_moves_when_the_message_goes(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    let before = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_card_with(&me, OTHER, cx).expect("the card")
    });
    assert!(cx.debug_bounds("gx-group-tensions").is_some());
    ws.update_in(cx, |w, window, cx| {
        w.gx_pick(&before, delu_graph::Pick::Agrees, window, cx);
    });
    draw(cx, &ws, DESKTOP);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(7));
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-toast").is_some());
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some()
            && cx.debug_bounds("gx-group-links").is_none(),
        "not under the pointer"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-toast").is_none());
    assert!(
        cx.debug_bounds("gx-group-tensions").is_none()
            && cx.debug_bounds("gx-group-links").is_some()
            && cx.debug_bounds("gx-group-similar").is_none(),
        "in its new group"
    );
}

/// The Tensions view on a phone: the view's name is whole, the sign between the stacked quotes
/// is whole, and the question has the card's width.
#[gpui::test]
fn the_phone_tensions_view_cuts_nothing(cx: &mut TestAppContext) {
    const PHONE: (f32, f32) = (390., 844.);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = found(cx);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Tensions, cx)
    });
    for _ in 0..3 {
        draw(cx, &ws, PHONE);
        cx.run_until_parked();
    }
    let title = cx.debug_bounds("gx-crumb-view").expect("the view's name");
    let natural = cx.update(|window, _| {
        crate::delu_shell::bar_text_w(window, "Tensions", 14.5, gpui::FontWeight(600.))
    });
    assert!(
        f32::from(title.size.width) >= natural - 0.5,
        "{title:?} {natural}"
    );
    let sign = cx.debug_bounds("gx-tension-sign-0").expect("the sign");
    assert!(f32::from(sign.size.height) >= 28., "{sign:?}");
    let card = cx.debug_bounds("gx-tension-card-0").expect("the card");
    let why = cx.debug_bounds("gx-tension-why-0").expect("the question");
    assert!(
        f32::from(card.right() - why.right()) <= 16.,
        "the question runs to the card's edge: {why:?} in {card:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The top bar of a wide screen already says how many tensions there are, so the page says it
/// again only on a phone, which has no such count.
#[gpui::test]
fn the_tensions_count_is_not_said_twice(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Tensions, cx)
    });
    for (size, said) in [((1440., 900.), false), ((390., 844.), true)] {
        for _ in 0..3 {
            draw(cx, &ws, size);
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("gx-tension-card-0").is_some(), "{size:?}");
        assert_eq!(
            cx.debug_bounds("gx-tension-count").is_some(),
            said,
            "{size:?}"
        );
    }
}

/// Not related writes nothing into either note; the card leaves and Undo brings it back.
#[gpui::test]
fn not_related_writes_no_note_and_undo_brings_the_card_back(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    let before = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_card_with(&me, OTHER, cx).expect("the card")
    });
    ws.update_in(cx, |w, window, cx| {
        w.gx_pick(&before, delu_graph::Pick::NotRelated, window, cx);
    });
    draw(cx, &ws, DESKTOP);
    assert_eq!(message(&ws, cx).as_deref(), Some("Marked as not related"));
    assert_eq!(card(&ws, cx), None);
    assert!(cx.debug_bounds(LINE).is_none());
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
    assert_eq!(bytes(&ws, cx, "New tools"), THERE);

    click(&ws, cx, "gx-undo");
    assert_eq!(card(&ws, cx), Some((CardWord::Disagrees, true)));
    assert!(cx.debug_bounds(LINE).is_some());
}

/// A mark written in the other note shows the same word here, cannot be changed from here
/// and opens that note.
#[gpui::test]
fn a_mark_in_the_other_note_is_changed_only_there(cx: &mut TestAppContext) {
    let there = "---\ndelu-id: 01CARDSRC\nsupports: \"[[Dull tools]]\"\n---\n# New tools\n\nI replace every tool after six weeks.\n";
    let (ws, cx) = open(cx, HERE, there, None);
    assert_eq!(card(&ws, cx).map(|c| c.0), Some(CardWord::Agrees));
    click(&ws, cx, LINE);
    for row in ["gx-pick-0", "gx-pick-1", "gx-pick-2"] {
        assert!(cx.debug_bounds(row).is_some(), "{row} is shown");
    }
    assert!(cx.debug_bounds("gx-card-foot").is_some());
    let name = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let card = w.gx_card_with(&me, OTHER, cx).expect("the card");
        let foot = w.gx_card_foot(&card, cx);
        (
            crate::delu_graph::ui::note_cards::said(&card, "Dull tools", "New tools"),
            foot.into_iter().map(|l| l.words).collect::<Vec<_>>(),
        )
    });
    assert!(
        name.0.starts_with("Agrees") && name.0.contains("marked in New tools"),
        "{}",
        name.0
    );
    assert_eq!(
        name.1,
        ["Marked in New tools. You can only change it in that note."]
    );
    click(&ws, cx, "gx-pick-1");
    assert_eq!(
        bytes(&ws, cx, "Dull tools"),
        HERE,
        "a disabled choice writes nothing"
    );
    assert_eq!(bytes(&ws, cx, "New tools"), there);
    assert_eq!(message(&ws, cx), None);
    if cx.debug_bounds("gx-open-that-note").is_none() {
        click(&ws, cx, LINE);
    }
    click(&ws, cx, "gx-open-that-note");
    let title = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) == w.current.as_ref())
            .map(|e| e.title.clone())
    });
    assert_eq!(title.as_deref(), Some("New tools"));
}

/// §5.1 "Marks in both notes": the same word in both headers works here for this note's
/// line; taken back, the card keeps the word as the other note's mark.
#[gpui::test]
fn the_same_mark_in_both_notes_is_taken_back_here_and_stays_there(cx: &mut TestAppContext) {
    let here = HERE.replace("SELF\n", "SELF\npulls_against: \"[[New tools]]\"\n");
    let there = THERE.replace("SRC\n", "SRC\npulls_against: \"[[Dull tools]]\"\n");
    let (ws, cx) = open(cx, &here, &there, None);
    let foot = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            let card = w.gx_card_with(&me, OTHER, cx).expect("the card");
            let words: Vec<String> = w
                .gx_card_foot(&card, cx)
                .into_iter()
                .map(|l| l.words)
                .collect();
            words
        })
    };
    assert_eq!(card(&ws, cx).map(|c| c.0), Some(CardWord::Disagrees));
    assert_eq!(foot(&ws, cx), ["Also marked in New tools."]);
    click(&ws, cx, LINE);
    // Agrees, Disagrees, Removed from this note.
    click(&ws, cx, "gx-pick-2");
    assert_eq!(message(&ws, cx).as_deref(), Some("Removed from this note"));
    assert!(!bytes(&ws, cx, "Dull tools").contains("pulls_against"));
    assert_eq!(
        bytes(&ws, cx, "New tools"),
        there,
        "the other note keeps its line"
    );
    assert_eq!(card(&ws, cx).map(|c| c.0), Some(CardWord::Disagrees));
    assert_eq!(
        foot(&ws, cx),
        ["Marked in New tools. You can only change it in that note."]
    );
}

/// A linked note's foot says whose link it is, with the whole sentence that holds it.
#[gpui::test]
fn a_links_foot_shows_the_whole_sentence(cx: &mut TestAppContext) {
    let here = "---\ndelu-id: 01CARDSELF\n---\n# Dull tools\n\nOn replacing things. Start with [[New tools]] first. Then decide.\n";
    let (ws, cx) = open(cx, here, THERE, None);
    let foot = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let card = w.gx_card_with(&me, OTHER, cx).expect("the card");
        w.gx_card_foot(&card, cx)
            .into_iter()
            .map(|l| (l.words, l.quote))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        foot,
        [(
            "Linked in this note".to_owned(),
            Some("Start with New tools first.".to_owned())
        )]
    );
}

/// The line is a button: Enter opens its menu, Esc closes it and nothing is written.
#[gpui::test]
fn the_cards_line_opens_and_closes_from_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    let at = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        crate::delu_graph::ui::note_cards::card_key(
            crate::delu_graph::ui::note_cards::Spot::List,
            &w.gx_card_with(&me, OTHER, cx).expect("the card"),
        )
    });
    ws.update_in(cx, |w, window, cx| {
        let line = w.gx.card_focus.get(&at).expect("a focus handle").clone();
        line.focus(window, cx);
    });
    draw(cx, &ws, DESKTOP);
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, DESKTOP);
    assert!(
        cx.debug_bounds("gx-pick-0").is_some(),
        "Enter opens the menu"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-pick-0").is_none(), "Esc closes it");
    assert!(cx.debug_bounds(LINE).is_some(), "and the panel stays");
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
}

/// The Graph's card for a line carries the same menu as the list.
#[gpui::test]
fn the_graphs_line_card_carries_the_same_menu(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    super::draw_graph_until_ready(cx, &ws, DESKTOP);
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Graph);
    ws.update(cx, |w, cx| {
        w.gx.peek = Some(0);
        cx.notify();
    });
    draw(cx, &ws, DESKTOP);
    click(&ws, cx, "gx-peek-line-New tools.md");
    assert!(cx.debug_bounds("gx-pick-0").is_some(), "the same choices");
    assert!(
        cx.debug_bounds("gx-card-foot").is_some(),
        "and the same foot"
    );
    // The list beside the Graph holds the same card: its menu stays shut.
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.card_menu.as_ref().map(|k| k.0)),
        Some(crate::delu_graph::ui::note_cards::Spot::Line)
    );
}

/// Every count of the pair's tensions on screen: the chip, the filter, the Graph's button,
/// its page and its table.
fn tension_counts(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> [usize; 5] {
    ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let scene = w.gx.scene.as_ref().expect("the drawn graph");
        let rows = w
            .gx_table_rows(scene, cx)
            .iter()
            .filter(|r| r.ty == EdgeType::PullsAgainst)
            .count();
        [
            w.gx_chip(cx).map_or(0, |c| c.1),
            w.gx_panel_counts(&me, cx).tensions,
            w.gx_counts(cx),
            w.gx_tensions_of(None, cx).len(),
            rows,
        ]
    })
}

fn tensions_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    super::draw_graph_until_ready(cx, ws, DESKTOP);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Tensions, cx)
    });
    draw(cx, ws, DESKTOP);
}

/// The person's own "Disagrees" has no passages: the Tensions page names the two notes and
/// opens both, with nothing quoted.
#[gpui::test]
fn the_persons_own_disagrees_is_a_tension_everywhere(cx: &mut TestAppContext) {
    let here = HERE.replace("SELF\n", "SELF\npulls_against: \"[[New tools]]\"\n");
    let (ws, cx) = open(cx, &here, THERE, None);
    tensions_page(&ws, cx);
    assert_eq!(tension_counts(&ws, cx), [1; 5]);
    assert!(cx.debug_bounds("gx-tension-card-0").is_some());
    for name in ["gx-tension-note-0a", "gx-tension-note-0b"] {
        let well = cx.debug_bounds(name).expect(name);
        // one row, the name and "open": not a box that is mostly empty
        assert!(f32::from(well.size.height) <= 48., "{name} {well:?}");
    }
    assert!(cx.debug_bounds("gx-tension-quote-0a").is_none(), "no quote");
    let both = ws.read_with(cx, |w, _| {
        w.gx.pairs.first().map(|(a, b)| {
            let side =
                |s: &crate::delu_graph::ui::compare::Side| (s.title.clone(), s.quote.clone());
            [side(a), side(b)]
        })
    });
    let mut both = both.expect("a pair to open");
    both.sort();
    assert_eq!(
        both,
        [
            ("Dull tools".to_owned(), String::new()),
            ("New tools".to_owned(), String::new())
        ]
    );
    click(&ws, cx, "tn-both-0");
    assert!(ws.read_with(cx, |w, _| w.gx.compare.is_some()), "both open");
}

/// Two notes marked differently: one line, one entry, one in every count.
#[gpui::test]
fn two_different_marks_are_one_entry_everywhere(cx: &mut TestAppContext) {
    let here = HERE.replace("SELF\n", "SELF\nsupports: \"[[New tools]]\"\n");
    let there = THERE.replace("SRC\n", "SRC\npulls_against: \"[[Dull tools]]\"\n");
    let (ws, cx) = open(cx, &here, &there, None);
    tensions_page(&ws, cx);
    assert_eq!(tension_counts(&ws, cx), [1; 5]);
    let lines: Vec<EdgeType> = ws.read_with(cx, |w, _| {
        let scene = w.gx.scene.as_ref().expect("the drawn graph");
        scene
            .edges
            .iter()
            .flat_map(|e| e.rels.iter().map(|r| r.0))
            .collect()
    });
    assert_eq!(lines, [EdgeType::PullsAgainst]);
}

/// The Graph's card for the one line, with `open` as the open note.
fn graph_line<'a>(
    cx: &'a mut TestAppContext,
    open_title: &str,
    there: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let third = (
        "Elsewhere".to_owned(),
        "---\ndelu-id: 01CARDELSE\n---\n# Elsewhere\n\nNothing to do with tools.\n".to_owned(),
    );
    let (ws, cx) = open(cx, HERE, there, Some(third));
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == open_title)
            .map(|e| e.id.clone())
            .expect("the note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, DESKTOP);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    super::draw_graph_until_ready(cx, &ws, DESKTOP);
    ws.update(cx, |w, cx| {
        w.gx.peek = Some(0);
        cx.notify();
    });
    draw(cx, &ws, DESKTOP);
    (ws, cx)
}

/// The mark "New tools" holds, met in the Graph while another note is open: it says where
/// the mark is, offers that note, and changes no file.
#[gpui::test]
fn the_graph_changes_a_mark_only_in_the_open_note_that_holds_it(cx: &mut TestAppContext) {
    let there = THERE.replace("SRC\n", "SRC\npulls_against: \"[[Dull tools]]\"\n");
    for open_title in ["Elsewhere", "Dull tools"] {
        let (ws, cx) = graph_line(cx, open_title, &there);
        let line = cx.debug_bounds("gx-peek-line-New tools.md").map_or(
            "gx-peek-line-Dull tools.md",
            |_| "gx-peek-line-New tools.md",
        );
        click(&ws, cx, line);
        assert!(cx.debug_bounds("gx-card-foot").is_some());
        let foot = ws.read_with(cx, |w, cx| {
            let card = w
                .gx_card_between("Dull tools.md", OTHER, cx)
                .expect("the line's card");
            w.gx_card_foot(&card, cx)
                .into_iter()
                .map(|l| l.words)
                .collect::<Vec<_>>()
        });
        assert_eq!(
            foot,
            ["Marked in New tools. You can only change it in that note."],
            "with {open_title} open"
        );
        click(&ws, cx, "gx-pick-0");
        assert_eq!(bytes(&ws, cx, "New tools"), there);
        assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
        assert_eq!(message(&ws, cx), None);
        if cx.debug_bounds("gx-open-that-note").is_none() {
            click(&ws, cx, line);
        }
        click(&ws, cx, "gx-open-that-note");
        let title = ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| Some(&e.id) == w.current.as_ref())
                .map(|e| e.title.clone())
        });
        assert_eq!(title.as_deref(), Some("New tools"));
    }
}

/// With the note that holds the mark open, the Graph's menu changes it there.
#[gpui::test]
fn the_graph_changes_the_open_notes_own_mark(cx: &mut TestAppContext) {
    let there = THERE.replace("SRC\n", "SRC\npulls_against: \"[[Dull tools]]\"\n");
    let (ws, cx) = graph_line(cx, "New tools", &there);
    click(&ws, cx, "gx-peek-line-Dull tools.md");
    click(&ws, cx, "gx-pick-0");
    assert!(bytes(&ws, cx, "New tools").contains("supports:"));
    assert_eq!(bytes(&ws, cx, "Dull tools"), HERE);
}

/// The top bar's count is kept: drawing it again walks and copies no card.
#[gpui::test]
fn the_top_bar_count_is_not_worked_out_again_on_each_draw(cx: &mut TestAppContext) {
    let (ws, cx) = found(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = false;
        cx.notify();
    });
    draw(cx, &ws, DESKTOP);
    let chip = ws.read_with(cx, |w, cx| w.gx_chip(cx));
    assert_eq!(chip, Some((1, 1)));
    let before = ws.read_with(cx, |w, _| w.gx.listed.get());
    for _ in 0..3 {
        ws.update(cx, |_, cx| cx.notify());
        draw(cx, &ws, DESKTOP);
        assert_eq!(ws.read_with(cx, |w, cx| w.gx_chip(cx)), chip);
    }
    assert_eq!(ws.read_with(cx, |w, _| w.gx.listed.get()), before);
}

/// Whether a note can be written is the question of the open note's cards only: a read-only
/// note that is open says nothing about two others.
#[gpui::test]
fn a_read_only_open_note_says_nothing_about_two_others(cx: &mut TestAppContext) {
    let there = THERE.replace("SRC\n", "SRC\npulls_against: \"[[Dull tools]]\"\n");
    let (ws, cx) = graph_line(cx, "Elsewhere", &there);
    ws.update(cx, |w, _| {
        w.reader.read_only = true;
        *w.gx.memo.borrow_mut() = Default::default();
    });
    let change = ws.read_with(cx, |w, cx| {
        w.gx_card_between("Dull tools.md", OTHER, cx)
            .map(|c| c.change().clone())
    });
    assert!(
        matches!(change, Some(delu_graph::ChangeHere::NotOpen(_))),
        "{change:?}"
    );
}

/// A tap opens the menu with no row looking chosen: nothing has the keys until one is used.
#[gpui::test]
fn a_tap_opens_the_menu_with_no_row_picked_out(cx: &mut TestAppContext) {
    const PHONE: (f32, f32) = (390., 844.);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = found(cx);
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    // The writer has just typed: the keys were used last.
    ws.update_in(cx, |_, window, _| crate::design::focus::show(window));
    let at = cx.debug_bounds(LINE).expect("the card's line").center();
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(1),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    assert!(cx.debug_bounds("gx-pick-0").is_some(), "the menu is open");
    // No row had the keys, so ↓ goes to the first one (from the first it would go on).
    cx.simulate_keystrokes("down");
    draw(cx, &ws, PHONE);
    super::graph::activate(cx, &ws, "enter");
    assert!(bytes(&ws, cx, "Dull tools").contains("supports:"), "Agrees");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The Graph's card for a line says which two notes it is about.
#[gpui::test]
fn the_graphs_line_card_names_its_two_notes(cx: &mut TestAppContext) {
    let there = THERE.replace("SRC\n", "SRC\nsupports: \"[[Dull tools]]\"\n");
    let (_ws, cx) = graph_line(cx, "Elsewhere", &there);
    assert!(
        cx.debug_bounds("gx-peek-names Dull tools / New tools")
            .is_some()
            || cx
                .debug_bounds("gx-peek-names New tools / Dull tools")
                .is_some()
    );
}

/// "Dull tools" beside "New tools", which Delu finds agrees with it, and two notes that can
/// come up near the paragraph.
fn agreeing(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_beside(
        cx,
        &[
            ("Dull tools".to_owned(), HERE.to_owned()),
            ("New tools".to_owned(), THERE.to_owned()),
            (
                "Old tools".to_owned(),
                "# Old tools\n\nMine is older.\n".to_owned(),
            ),
            (
                "Lent tools".to_owned(),
                "# Lent tools\n\nIt came back.\n".to_owned(),
            ),
            unanswered("supports", EdgeType::Supports),
        ],
    )
}

/// The passages near the paragraph arrive, one of each note, as the search on the device
/// answers.
fn near_arrive(ws: &Entity<Workspace>, cx: &mut VisualTestContext, notes: &[&str]) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    ws.update(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx.live_for = Some(LiveQuery {
            note_rel: me.clone(),
            block: 1,
            hash: 0,
            text: String::new(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = notes
            .iter()
            .map(|note| LiveHit {
                key: delu_graph::NoteKey::new(note).expect("a note key"),
                block: 1,
                bytes: 0..10,
                score: 0.9,
                quote: format!("Words of {note}"),
                hit_text: format!("Words of {note}"),
                query_note: delu_graph::NoteKey::new(&me).expect("a note key"),
                query_hash: 0,
                cut: false,
            })
            .collect();
        w.gx.live_queries_run += 1;
        cx.notify();
    });
    draw(cx, ws, DESKTOP);
}

/// Opens the card's menu and lets it finish opening: where its first choice then stands.
fn open_menu(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    click(ws, cx, LINE);
    crate::clock::advance(std::time::Duration::from_secs(1));
    draw(cx, ws, DESKTOP);
    cx.debug_bounds("gx-pick-0").expect("the first choice")
}

/// The passages near the paragraph can arrive while a card's menu is open. The menu stays under
/// the pointer, so the press writes the choice it was made on; they are listed once its message
/// is gone.
#[gpui::test]
fn a_choice_is_saved_when_near_passages_arrive_under_the_open_menu(cx: &mut TestAppContext) {
    let (ws, cx) = agreeing(cx);
    let choice = open_menu(&ws, cx);
    near_arrive(&ws, cx, &["Old tools.md"]);
    assert_eq!(cx.debug_bounds("gx-pick-0"), Some(choice), "it stays put");
    assert!(cx.debug_bounds("gx-group-near").is_none(), "not yet listed");
    cx.simulate_click(choice.center(), gpui::Modifiers::none());
    draw(cx, &ws, DESKTOP);
    assert_eq!(
        bytes(&ws, cx, "Dull tools"),
        HERE.replacen("\n---\n", "\nsupports:\n  - \"[[New tools]]\"\n---\n", 1)
    );
    assert!(cx.debug_bounds("gx-group-near").is_none(), "still as drawn");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(9));
    cx.run_until_parked();
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-group-near").is_some(), "listed now");
}

/// A press that is down when the list fills opens the menu it was made on.
#[gpui::test]
fn a_press_on_a_card_line_holds_while_near_passages_arrive(cx: &mut TestAppContext) {
    let (ws, cx) = agreeing(cx);
    let line = cx.debug_bounds(LINE).expect("the card's line").center();
    let none = gpui::Modifiers::none();
    cx.simulate_mouse_down(line, gpui::MouseButton::Left, none);
    near_arrive(&ws, cx, &["Old tools.md"]);
    cx.simulate_mouse_up(line, gpui::MouseButton::Left, none);
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-pick-0").is_some(), "its menu opens");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESKTOP);
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-pick-0").is_none(), "shut");
    assert!(cx.debug_bounds("gx-group-near").is_some(), "listed now");
}

/// A passage opened in the list stays open and in place when others arrive, and its Not related
/// is about that passage. Writing on lets the list follow the text again.
#[gpui::test]
fn an_open_passage_stays_when_others_arrive(cx: &mut TestAppContext) {
    let (ws, cx) = agreeing(cx);
    near_arrive(&ws, cx, &["Old tools.md"]);
    click(&ws, cx, "gx-live-hit-0");
    const NO: &str = "gx-live-no-Old tools.md-1";
    let no = cx.debug_bounds(NO).expect("its Not related");
    near_arrive(&ws, cx, &["Lent tools.md", "Old tools.md"]);
    assert_eq!(cx.debug_bounds(NO), Some(no), "open, and in place");
    assert!(cx.debug_bounds("gx-live-hit-1").is_none(), "not yet listed");

    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the open note");
        let keys = ed.read(cx).focus.clone();
        window.focus(&keys, cx);
    });
    cx.simulate_input("x");
    draw(cx, &ws, DESKTOP);
    assert!(
        cx.debug_bounds("gx-live-hit-1").is_some(),
        "writing goes on"
    );

    near_arrive(&ws, cx, &["Old tools.md"]);
    let no = cx.debug_bounds(NO).expect("still open").center();
    // The answer is in, and the press comes before it is drawn.
    ws.update(cx, |w, _| {
        let mut lent = w.gx.live_hits[0].clone();
        lent.key = delu_graph::NoteKey::new("Lent tools.md").expect("a note key");
        w.gx.live_hits.insert(0, lent);
    });
    cx.simulate_click(no, gpui::Modifiers::none());
    draw(cx, &ws, DESKTOP);
    let left = ws.read_with(cx, |w, _| {
        w.gx.live_hits
            .iter()
            .map(|h| h.key.as_str().to_owned())
            .collect::<Vec<_>>()
    });
    assert_eq!(left, ["Lent tools.md"]);
}

/// A card above the open menu can go while a person chooses, as when a check takes back what it
/// found. The menu stays where it is, and the card leaves once the menu is shut.
#[gpui::test]
fn an_open_menu_stays_when_a_card_above_it_goes(cx: &mut TestAppContext) {
    const OLD: &str = "Old tools.md";
    let edge = |other| {
        delu_graph::EdgeId::derive(EdgeType::PullsAgainst, "Dull tools.md", other, "")
            .as_str()
            .to_owned()
    };
    let (log, agrees) = unanswered("supports", EdgeType::Supports);
    let disagrees = unanswered("pulls_against", EdgeType::PullsAgainst)
        .1
        .replace(&edge(OTHER), &edge(OLD))
        .replace(OTHER, OLD)
        .replace("ev-card-1", "ev-card-2");
    let (ws, cx) = open_beside(
        cx,
        &[
            ("Dull tools".to_owned(), HERE.to_owned()),
            ("New tools".to_owned(), THERE.to_owned()),
            (
                "Old tools".to_owned(),
                THERE.replace("New", "Old").replace("CARDSRC", "CARDOLD"),
            ),
            (log, agrees + &disagrees),
        ],
    );
    let choice = open_menu(&ws, cx);
    assert!(cx.debug_bounds("gx-group-tensions").is_some(), "above it");
    ws.update_in(cx, |w, window, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let old = w.gx_card_with(&me, OLD, cx).expect("the card above");
        w.graph_pick(&old, delu_graph::Pick::NotRelated, window, cx)
            .expect("it goes");
    });
    draw(cx, &ws, DESKTOP);
    assert_eq!(cx.debug_bounds("gx-pick-0"), Some(choice), "it stays put");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESKTOP);
    draw(cx, &ws, DESKTOP);
    assert!(cx.debug_bounds("gx-group-tensions").is_none(), "gone now");
}
