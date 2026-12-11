//! The joyride tour (docs/plans/joyride.md): card bounds at desktop widths,
//! anchor clearance, deck walking, and the borrowed selection.

use super::{draw, open_library};
use crate::joyride::Stop;
use gpui::px;
use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext};

/// The shared one-note window with the tour started explicitly:
/// auto-start never fires under `cfg(test)` (joyride.rs), so other tests
/// never see the card.
fn open_with_note(
    cx: &mut TestAppContext,
) -> (gpui::Entity<crate::app::Workspace>, &mut VisualTestContext) {
    let (ws, cx) = super::open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.joyride_seen = false, cx);
        w.joyride_start(cx);
    });
    (ws, cx)
}
fn hits(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && a.origin.x + a.size.width > b.origin.x
        && a.origin.y < b.origin.y + b.size.height
        && a.origin.y + a.size.height > b.origin.y
}

fn card(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("joyride-card")
        .expect("the tour card is drawn")
}

fn advance(cx: &mut VisualTestContext, ws: &gpui::Entity<crate::app::Workspace>, n: usize) {
    ws.update(cx, |w, cx| {
        for _ in 0..n {
            w.joyride_next(cx);
        }
    });
}

fn current(cx: &mut VisualTestContext, ws: &gpui::Entity<crate::app::Workspace>) -> Option<Stop> {
    ws.read_with(cx, |w, _| w.joyride.current())
}

#[gpui::test]
fn joyride_card_stays_inside_the_pane_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::First));
    let card = card(cx);
    let page = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        card.origin.x >= px0() && card.origin.y >= px(44.),
        "clear of the window edge and the top bar: {card:?}"
    );
    assert!(
        card.origin.x + card.size.width <= px(1440.)
            && card.origin.y + card.size.height <= px(900.),
        "the card ends inside the window: {card:?}"
    );
    let centre = card.origin.x + card.size.width / 2.;
    assert!(
        centre > page.origin.x,
        "centred in the editor pane, right of the text column's start: {card:?} vs {page:?}"
    );
    assert!(
        cx.debug_bounds("joyride-back").is_none(),
        "no Back on the first card"
    );
    assert!(cx.debug_bounds("joyride-next").is_some());
}

fn px0() -> Pixels {
    gpui::px(0.)
}

#[gpui::test]
fn joyride_card_never_covers_its_anchor(cx: &mut TestAppContext) {
    // 1920 wide: at 1440 the top bar plan drops Links whole, so this walk
    // needs the wide bar to have a Links button to clear.
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1920., 1080.));
    // First -> Editor -> Check me.
    advance(cx, &ws, 2);
    draw(cx, &ws, (1920., 1080.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    let check = cx.debug_bounds("reader-check").expect("Check me");
    assert!(!hits(card(cx), check), "the card must not cover Check me");
    // -> Selection -> Links.
    advance(cx, &ws, 2);
    draw(cx, &ws, (1920., 1080.));
    assert_eq!(current(cx, &ws), Some(Stop::Links));
    let links = cx.debug_bounds("tb-conn").expect("Links");
    assert!(!hits(card(cx), links), "the card must not cover Links");
    // -> Search.
    advance(cx, &ws, 1);
    draw(cx, &ws, (1920., 1080.));
    assert_eq!(current(cx, &ws), Some(Stop::Search));
    let search = cx
        .debug_bounds("dl-search")
        .expect("the sidebar search field");
    assert!(
        !hits(card(cx), search),
        "the card must not cover the search field"
    );
}

#[gpui::test]
fn joyride_card_never_covers_check_me_at_1024(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1024., 768.));
    advance(cx, &ws, 2);
    draw(cx, &ws, (1024., 768.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    let card = card(cx);
    assert!(
        card.origin.x >= px0() && card.origin.x + card.size.width <= px(1024.),
        "inside the pane at 1024: {card:?}"
    );
    let check = cx.debug_bounds("reader-check").expect("Check me");
    assert!(
        !hits(card, check),
        "the card must not cover Check me at 1024"
    );
}

#[gpui::test]
fn back_and_forward_walk_the_deck_snapshot(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // One note: no Graph stop, so the snapshot is 7 cards: first, editor,
    // Check me, selection, links, search, last.
    advance(cx, &ws, 1);
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    ws.update(cx, |w, cx| w.joyride_back(cx));
    assert_eq!(current(cx, &ws), Some(Stop::First));
    let (ix, len) = ws.read_with(cx, |w, _| w.joyride.step().expect("step"));
    assert_eq!((ix, len), (1, 7));
    advance(cx, &ws, 6);
    assert_eq!(current(cx, &ws), Some(Stop::Last));
    let (ix, len) = ws.read_with(cx, |w, _| w.joyride.step().expect("step"));
    assert_eq!((ix, len), (7, 7));
}

#[gpui::test]
fn skip_and_done_write_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.joyride_end(cx));
    assert!(crate::settings::prefs().joyride_seen, "Skip writes seen");
    assert_eq!(current(cx, &ws), None);

    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    advance(cx, &ws, 6);
    assert_eq!(current(cx, &ws), Some(Stop::Last));
    ws.update(cx, |w, cx| w.joyride_next(cx));
    assert!(crate::settings::prefs().joyride_seen, "Done writes seen");
    assert_eq!(current(cx, &ws), None);
}

#[gpui::test]
fn tour_restores_the_caret_it_borrowed(cx: &mut TestAppContext) {
    use delu_doc::editor::core::Pos;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    // Park the caret inside the first text block (the paragraph, not the
    // heading): the block stop 3 borrows.
    let (block, at) = ed.read_with(cx, |e, _| {
        let units = e.core.units();
        let u = units
            .iter()
            .skip(1)
            .find(|u| e.core.text_of(u.id).is_some_and(|t| t.text.contains('.')))
            .or_else(|| units.get(1))
            .expect("a text block");
        let len = e.core.text_of(u.id).map_or(0, |t| t.text.len());
        (u.id, len.min(3))
    });
    ed.update(cx, |e, cx| {
        e.core.sel = delu_doc::editor::core::Selection::caret(Pos::new(block, at));
        cx.notify();
    });
    // First -> Editor -> Check me -> Selection: the tour borrows the caret.
    advance(cx, &ws, 3);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Selection));
    let borrowed = ed.read_with(cx, |e, _| e.core.sel);
    assert_ne!(
        borrowed.head.offset, at,
        "stop 3 selected the first sentence over the parked caret"
    );
    assert_eq!(
        borrowed.anchor.block, block,
        "the borrowed selection is on the first text block"
    );
    let block_bounds = ed
        .read_with(cx, |e, _| e.painted_block_bounds(block))
        .expect("the block is painted");
    assert!(
        !hits(card(cx), block_bounds),
        "the card sits clear of its block: {block_bounds:?}"
    );
    ws.update(cx, |w, cx| w.joyride_end(cx));
    let restored = ed.read_with(cx, |e, _| e.core.sel);
    assert_eq!(restored.anchor, Pos::new(block, at), "the caret comes back");
    assert_eq!(restored.head, Pos::new(block, at));
}

#[gpui::test]
fn joyride_card_stays_inside_the_pane_at_390(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    assert_eq!(current(cx, &ws), Some(Stop::First));
    let card = card(cx);
    assert!(
        card.origin.x >= px0()
            && card.origin.x + card.size.width <= px(390.)
            && card.origin.y + card.size.height <= px(844.),
        "inside the phone window: {card:?}"
    );
    let next = cx.debug_bounds("joyride-next").expect("the Next control");
    assert!(
        next.size.height >= px(48.),
        "phone controls are 48 px targets: {next:?}"
    );
    if let Some(check) = cx.debug_bounds("bb-check") {
        assert!(!hits(card, check), "the centred card clears the dock");
    }
}

#[gpui::test]
fn joyride_flips_below_a_first_line_anchor_at_390(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    advance(cx, &ws, 1);
    draw(cx, &ws, (390., 844.));
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    let page = cx.debug_bounds("page-text").expect("the text column");
    let card = card(cx);
    assert!(
        card.origin.y >= page.origin.y + px(40.),
        "flipped below the first block instead of over the phone top bar: {card:?} vs {page:?}"
    );
    assert!(card.origin.x + card.size.width <= px(390.));
}

#[gpui::test]
fn joyride_card_stays_above_the_phone_keyboard(cx: &mut TestAppContext) {
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let before = card(cx);
    assert!(
        before.origin.y + before.size.height <= px(844. - 320. + 8.),
        "the centred card stays above the keyboard: {before:?}"
    );
    // Whatever stop is showing, its card stays above the keyboard. (In this
    // harness the dock itself sits above the inset, so the dock stop may
    // show; on a device the IME covers it and the stop skips instead.)
    advance(cx, &ws, 2);
    draw(cx, &ws, (390., 844.));
    let card2 = card(cx);
    assert!(
        card2.origin.y + card2.size.height <= px(844. - 320. + 8.),
        "the card stays above the keyboard: {card2:?}"
    );
    if let Some(check) = cx.debug_bounds("bb-check") {
        assert!(
            !hits(card2, check),
            "the card must not cover the dock Check me"
        );
    }
    crate::delu_mobile::set_keyboard(0.);
}

#[gpui::test]
fn a_missing_anchor_skips_its_stop_silently_on_a_phone(cx: &mut TestAppContext) {
    // Walk the whole deck: Graph never appears on a phone, Search always
    // does (the dock button is always there), and the tour ends cleanly.
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let mut seen = Vec::new();
    for _ in 0..10 {
        advance(cx, &ws, 1);
        draw(cx, &ws, (390., 844.));
        match current(cx, &ws) {
            Some(stop) => {
                if stop == Stop::Search {
                    let search = cx
                        .debug_bounds("bb-search")
                        .expect("the dock search button");
                    assert!(
                        !hits(card(cx), search),
                        "the card must not cover the dock search button"
                    );
                }
                seen.push(stop);
            }
            None => break,
        }
    }
    assert!(
        !seen.contains(&Stop::Graph),
        "no Graph stop on a phone: {seen:?}"
    );
    assert!(
        seen.contains(&Stop::Search),
        "the dock search stop shows: {seen:?}"
    );
    assert_eq!(seen.first(), Some(&Stop::Editor));
    assert_eq!(seen.last(), Some(&Stop::Last));
}

#[gpui::test]
fn consent_hides_the_tour_and_it_resumes_after(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.set_pref(|p| p.motion = "off".into(), cx));
    draw(cx, &ws, (1440., 900.));
    advance(cx, &ws, 1);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    super::ready_remote(&ws, cx);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("consent-sheet").is_some(),
        "Check me opened the consent sheet"
    );
    assert!(
        cx.debug_bounds("joyride-card").is_none(),
        "the tour hides under consent"
    );
    assert!(
        !crate::settings::prefs().joyride_seen,
        "an interruption writes no seen flag"
    );
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        current(cx, &ws),
        Some(Stop::Editor),
        "the tour resumes on the same stop"
    );
    assert!(cx.debug_bounds("joyride-card").is_some());
}

#[gpui::test]
fn esc_closes_the_tour_and_writes_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(crate::settings::prefs().joyride_seen, "Esc writes seen");
    assert_eq!(current(cx, &ws), None);
}

#[gpui::test]
fn keyboard_only_completion(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("joyride-card").is_some());
    // Focus lands on Next: Enter advances. Arrows walk too.
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    cx.simulate_keystrokes("right");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    cx.simulate_keystrokes("left");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::Editor));
    // Escape ends the tour from anywhere in the card.
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), None, "Escape reached the end");
    assert!(crate::settings::prefs().joyride_seen);
}

#[gpui::test]
fn replay_clears_seen_and_restarts_at_card_zero(cx: &mut TestAppContext) {
    assert!(
        crate::delu_palette::COMMANDS
            .iter()
            .any(|c| c.title == "Take the tour" && c.act == crate::delu_palette::Act::Tour),
        "the palette carries Take the tour"
    );
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.set_pref(|p| p.motion = "off".into(), cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.joyride_end(cx));
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("joyride-card").is_none());
    assert!(crate::settings::prefs().joyride_seen);
    ws.update_in(cx, |w, window, cx| w.joyride_replay(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(!crate::settings::prefs().joyride_seen, "replay clears seen");
    assert_eq!(current(cx, &ws), Some(Stop::First));
    assert!(cx.debug_bounds("joyride-card").is_some());
}

#[gpui::test]
fn reduced_motion_draws_the_card_without_travel(cx: &mut TestAppContext) {
    crate::design::motion::set_os_reduced(true);
    let (_ws, cx) = open_with_note(cx);
    super::plain_frame(cx);
    let card = cx
        .debug_bounds("joyride-card")
        .expect("the card draws at rest on the first frame");
    assert!(card.size.width > px(200.), "a real card: {card:?}");
    crate::design::motion::set_os_reduced(false);
}

#[gpui::test]
fn tour_makes_no_ai_call(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // Walk to the Check me stop and sit there: pointing is all the tour does.
    advance(cx, &ws, 2);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    assert!(
        cx.debug_bounds("consent-sheet").is_none(),
        "no consent prompt: nothing was sent"
    );
    let wid = ws.entity_id();
    let consent = ws.read_with(cx, |_, cx| crate::delu_consent::is_open(cx, wid));
    assert!(!consent);
    advance(cx, &ws, 10);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), None, "the walk ended the tour");
    assert!(crate::settings::prefs().joyride_seen);
}

#[gpui::test]
fn joyride_dock_stops_show_on_a_phone(cx: &mut TestAppContext) {
    // The dock sits below the editor viewport by design: its stops must
    // show (keyboard down), clamped above the dock and clear of it.
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    advance(cx, &ws, 2);
    draw(cx, &ws, (390., 844.));
    assert_eq!(current(cx, &ws), Some(Stop::CheckMe));
    let check = cx.debug_bounds("bb-check").expect("the dock Check me");
    assert!(
        !hits(card(cx), check),
        "the card must not cover the dock Check me"
    );
    // Selection, then Links if the chip has content, then Search.
    let mut found_search = false;
    for _ in 0..3 {
        advance(cx, &ws, 1);
        draw(cx, &ws, (390., 844.));
        if current(cx, &ws) == Some(Stop::Search) {
            found_search = true;
            break;
        }
    }
    assert!(found_search, "the dock search stop shows");
    let search = cx
        .debug_bounds("bb-search")
        .expect("the dock search button");
    assert!(
        !hits(card(cx), search),
        "the card must not cover the dock search button"
    );
}

#[gpui::test]
fn tour_keys_never_reach_the_editor(cx: &mut TestAppContext) {
    // Pixel QA found a stray typed letter in a note while the tour owns the
    // screen. Even with focus raced into the editor, plain keys must be
    // swallowed by the tour, never typed into the note.
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let text_of = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            e.core
                .units()
                .iter()
                .filter_map(|u| e.core.text_of(u.id))
                .map(|t| t.text.clone())
                .collect::<Vec<_>>()
                .join("\n")
        })
    };
    let before = text_of(cx);
    ws.update_in(cx, |_, window, cx| {
        let ed = ed.read(cx);
        window.focus(&ed.focus.clone(), cx);
    });
    for key in ["h", "x", "z", "1", " "] {
        cx.simulate_keystrokes(key);
        draw(cx, &ws, (1440., 900.));
    }
    assert_eq!(text_of(cx), before, "no keystroke reached the note");
    assert!(
        current(cx, &ws).is_some(),
        "the tour is still up after plain keys"
    );
}

#[gpui::test]
fn joyride_graph_card_sits_beside_the_graph_row(cx: &mut TestAppContext) {
    // At 12+ notes the Graph stop joins the deck, anchored to the sidebar
    // Graph row: its card sits beside the row, not across the editor.
    let owned: Vec<String> = (0..13).map(|i| format!("Note {i}")).collect();
    let names: Vec<&str> = owned.iter().map(String::as_str).collect();
    let (ws, cx) = open_library(cx, &names);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.joyride_seen = false, cx);
        w.joyride_start(cx);
    });
    draw(cx, &ws, (1920., 1080.));
    let mut found = false;
    for _ in 0..7 {
        advance(cx, &ws, 1);
        draw(cx, &ws, (1920., 1080.));
        if current(cx, &ws) == Some(Stop::Graph) {
            found = true;
            break;
        }
    }
    assert!(found, "the Graph stop joined the deck at 13 notes");
    let row = cx.debug_bounds("dl-graph-row").expect("the Graph row");
    let page = cx.debug_bounds("page-text").expect("the text column");
    let card = card(cx);
    assert!(
        card.origin.x < page.origin.x,
        "the card sits beside the sidebar row, left of the text column: {card:?} vs {page:?}"
    );
    assert!(!hits(card, row), "the card must not cover the Graph row");
}

/// The tour is one layer in the shared Back/Esc ladder: with the shortcuts
/// drawer open over the same note, Esc closes the drawer first and the tour
/// second, one layer per press.
#[gpui::test]
fn esc_closes_the_shortcuts_drawer_before_the_tour(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(current(cx, &ws), Some(Stop::First), "the tour is up");
    ws.update(cx, |w, cx| {
        w.shortcuts = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(!w.shortcuts, "the first Esc closes the shortcuts drawer");
        assert!(w.joyride.open, "the tour survives the first Esc");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.joyride.open),
        "the second Esc closes the tour"
    );
}
