//! The last line of the Connections list: one test for each case of it,
//! §5.3 and the mobile-data line of §6.1. AI is only ever MockLlm, and no file is read.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use delu_ai::{CompletionRequest, CompletionResponse, LlmError, LlmFuture, Usage};
use delu_graph::CardWord;
use futures::channel::oneshot;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::ai_page::{Device, connect};
use super::similar_load::Model;
use super::{consent_pending, draw, draw_graph_until_ready, open_files};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::delu_graph::ui::last_line::EndLine;
use crate::delu_settings::Cadence;
use crate::delu_sync::capability::{MeaningSearch, set_for_test};
use crate::delu_sync::link::{self, Link};
use crate::delu_sync::prefs::{self, Owed};
use crate::settings::Page;

const WIDE: (f32, f32) = (1440., 900.);
const PHONE: (f32, f32) = (390., 844.);

const LINES: [&str; 5] = [
    "cx-line-similar",
    "cx-line-set-up",
    "cx-line-both",
    "cx-line-agree",
    "cx-line-download",
];

/// This device for one test: similar notes saved on or off, and their files there or not. The
/// saved value is used, so a press can change it.
pub(super) fn device(similar_on: bool, files: bool) -> Device {
    let device = Device::new(similar_on, similar_on, files);
    prefs::set_meaning_for_test(None);
    prefs::set_started_for_test(None);
    prefs::update(|p| {
        p.meaning_search = similar_on;
        p.similar_started = similar_on;
        p.similar_owed = Owed::No;
    })
    .expect("saved");
    set_for_test(Some(MeaningSearch::NeedsDownload));
    device
}

/// Two notes, the open one linking the other (`cards`), or one note alone.
fn library(cx: &mut TestAppContext, cards: bool) -> (Entity<Workspace>, &mut VisualTestContext) {
    let note = |name: &str, body: &str| (name.to_owned(), format!("# {name}\n\n{body}\n"));
    let parking = if cards {
        "Cities copy the same parking quota. See [[Newsletter]]."
    } else {
        "Cities copy the same parking quota."
    };
    let mut files = vec![note("Parking", parking)];
    if cards {
        files.push(note("Newsletter", "Short bus rides."));
    }
    let (ws, cx) = open_files(cx, &files);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    (ws, cx)
}

fn settle(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    for _ in 0..4 {
        cx.run_until_parked();
        draw(cx, ws, size);
    }
}

/// The lines on screen: there is never more than one.
fn shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let shown: Vec<_> = LINES
        .into_iter()
        .filter(|l| cx.debug_bounds(l).is_some())
        .collect();
    assert!(shown.len() <= 1, "two lines: {shown:?}");
    shown
}

#[track_caller]
fn click(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: &'static str) {
    let b = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    settle(cx, ws, WIDE);
}

/// The files are on their way, and the list says so.
#[track_caller]
fn assert_fetching(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let (phase, words) = ws.read_with(cx, |w, _| {
        let words = w.download_line().map(|(words, _)| words);
        (w.sync.embed.clone(), words.unwrap_or_default())
    });
    assert_eq!(phase, crate::delu_sync::EmbedPhase::Downloading);
    assert!(words.starts_with("Downloading "), "{words:?}");
}

fn end_line(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Option<EndLine> {
    ws.update(cx, |w, _| w.gx_end_line())
}

/// The ways an AI that is connected comes to be switched off.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Off {
    AgreeRow,
    /// Also an old file with `ai_relations` false and the yes given.
    CompareSwitch,
    NotNow,
}

fn switch_off(cx: &mut VisualTestContext, ws: &Entity<Workspace>, way: Off) {
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| match way {
                Off::AgreeRow => p.reader.tensions_row = false,
                Off::CompareSwitch => p.graph.set_ai_relations(false),
                Off::NotNow => {
                    p.reader.consent_once = false;
                    p.reader.consent_version = 0;
                    p.reader.decline();
                }
            },
            cx,
        );
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ai {
    None,
    On,
    Off(Off),
}

/// §5.2's table, on a wide screen and a phone, with cards and with an empty list, and the
/// same after the app's preferences are read again.
fn case(cx: &mut TestAppContext, ai: Ai, similar_on: bool, want: &[&str]) {
    for cards in [true, false] {
        for size in [WIDE, PHONE] {
            let _device = device(similar_on, similar_on);
            let (ws, cx) = library(cx, cards);
            match ai {
                Ai::None => {}
                Ai::On => connect(&ws, cx),
                Ai::Off(way) => {
                    connect(&ws, cx);
                    switch_off(cx, &ws, way);
                }
            }
            settle(cx, &ws, size);
            assert_eq!(
                shown(cx),
                want,
                "{ai:?} {similar_on} cards={cards} {size:?}"
            );
            let empty = cx.debug_bounds("gx-panel-empty").is_some();
            assert_eq!(empty, !cards, "the list itself");
            // read again, as after a restart
            ws.update(cx, |w, cx| {
                w.gx.line = Default::default();
                cx.notify();
            });
            settle(cx, &ws, size);
            assert_eq!(shown(cx), want, "after a restart: {ai:?} {similar_on}");
        }
    }
}

/// The empty Tensions page says when Delu looks only where it will: an AI, the yes given,
/// comparing on. The first-open card asks the same question before it says Delu finds them.
#[gpui::test]
fn the_empty_tensions_page_promises_only_what_delu_will_do(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    const WRITING: &str = "Delu looks for them while you write.";
    let _device = device(true, true);
    let (ws, cx) = library(cx, false);
    let says = |cx: &mut VisualTestContext| {
        settle(cx, &ws, WIDE);
        ws.update(cx, |w, _| (w.gx_tensions_promise(), w.gx_delu_compares()))
    };
    assert_eq!(says(cx), ("", false), "no AI");
    connect(&ws, cx);
    assert_eq!(says(cx), (WRITING, true), "allowed and on");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    assert_eq!(
        says(cx),
        ("Delu looks for them when you ask.", true),
        "only when asked"
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::Paragraph, cx);
    });
    for way in [Off::CompareSwitch, Off::AgreeRow, Off::NotNow] {
        switch_off(cx, &ws, way);
        assert_eq!(says(cx), ("", false), "{way:?}");
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.reader.tensions_row = true;
                    p.graph.set_ai_relations(true);
                },
                cx,
            );
        });
        connect(&ws, cx);
    }
    // set up, and the sheet neither answered nor declined
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = false;
                p.reader.consent_version = 0;
                p.reader.consent_declined = false;
            },
            cx,
        );
    });
    assert_eq!(says(cx), ("", false), "no yes yet");
    assert!(ws.read_with(cx, |w, _| w.reader.consent_held));
}

#[gpui::test]
fn no_ai_and_no_similar_notes_offers_similar_notes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    case(cx, Ai::None, false, &["cx-line-similar"]);
}

#[gpui::test]
fn no_ai_with_similar_notes_on_offers_set_up(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    case(cx, Ai::None, true, &["cx-line-set-up"]);
}

#[gpui::test]
fn ai_on_with_similar_notes_on_has_no_line(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    case(cx, Ai::On, true, &[]);
}

#[gpui::test]
fn ai_on_with_similar_notes_off_offers_both(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    case(cx, Ai::On, false, &["cx-line-both"]);
}

#[gpui::test]
fn ai_off_with_similar_notes_on_offers_turn_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    for way in [Off::AgreeRow, Off::CompareSwitch, Off::NotNow] {
        case(cx, Ai::Off(way), true, &["cx-line-agree"]);
    }
}

#[gpui::test]
fn ai_off_with_similar_notes_off_offers_both(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    case(cx, Ai::Off(Off::CompareSwitch), false, &["cx-line-both"]);
}

/// "One 30 MB download." stands only while the files are not on the device, and with no AI a
/// switched-off row and missing files are one offer.
#[gpui::test]
fn the_size_is_named_only_while_the_files_are_missing(cx: &mut TestAppContext) {
    for (wanted, files, size) in [
        (false, false, true),
        (false, true, false),
        (true, false, true),
    ] {
        let _device = device(wanted, files);
        prefs::update(|p| p.similar_started = false).expect("saved");
        let (ws, cx) = library(cx, true);
        settle(cx, &ws, WIDE);
        let line = end_line(cx, &ws).expect("a line");
        assert_eq!(line.name(), "similar", "{wanted} {files}");
        assert_eq!(
            line.words().contains("30\u{a0}MB"),
            size,
            "{wanted} {files}"
        );
    }
}

/// Files that went, with nothing fetching them, count as off: a press is offered, with the
/// size, and nothing reads as indexing.
#[gpui::test]
fn files_that_went_are_offered_again(cx: &mut TestAppContext) {
    let _device = device(true, false);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    let line = end_line(cx, &ws).expect("a line");
    assert_eq!(
        (line.name(), line.words().contains("30\u{a0}MB")),
        ("similar", true)
    );
    assert!(
        !ws.read_with(cx, |w, _| w.sync.embed_armed),
        "nothing fetches by itself"
    );
}

/// Turn on with no AI: no sheet, no provider call, the files are fetched at once also on
/// mobile data, the AI stays unconnected, and the line and its space are gone.
#[gpui::test]
fn turn_on_with_no_ai_fetches_at_once_and_asks_nothing(cx: &mut TestAppContext) {
    let _device = device(false, false);
    link::set_for_test(Link::Metered);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    click(cx, &ws, "cx-line-go");
    assert!(consent_pending(&ws, cx).is_none(), "no sheet");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.sync.hold, None, "a press never waits for Wi-Fi");
    });
    assert_fetching(cx, &ws);
    assert!(cx.debug_bounds("consent-title").is_none(), "no sheet");
    assert_eq!(shown(cx), [""; 0], "nothing to press while it comes");
    let p = crate::settings::prefs();
    assert_eq!(
        p.reader.provider,
        crate::delu_settings::Provider::NotConnected
    );
    assert!(prefs::get().meaning_search);
}

/// Set up does not follow in the same sitting. It comes when a note is opened after a list was
/// shown with the files there, also the same note again, also with nothing similar in it.
#[gpui::test]
fn set_up_waits_for_the_next_opening(cx: &mut TestAppContext) {
    let _device = device(false, true);
    let (ws, cx) = library(cx, false);
    settle(cx, &ws, WIDE);
    click(cx, &ws, "cx-line-go");
    assert_eq!(shown(cx), [""; 0], "not in the same sitting");
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("open"));
    ws.update_in(cx, |w, window, cx| w.open(&note, window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), ["cx-line-set-up"]);
}

/// Turn on with an AI and no yes yet: the sheet comes first. Not now changes nothing.
#[gpui::test]
fn turn_on_shows_the_sheet_first_and_not_now_leaves_both_off(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(false, false);
    let (ws, cx) = library(cx, true);
    connect(&ws, cx);
    switch_off(cx, &ws, Off::NotNow);
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), ["cx-line-both"]);
    click(cx, &ws, "cx-line-go");
    assert!(
        cx.debug_bounds("consent-title").is_some(),
        "the sheet first"
    );
    click(cx, &ws, "consent-not-now");
    let p = crate::settings::prefs();
    assert!(!prefs::get().meaning_search, "similar notes");
    assert!(p.reader.consent_declined, "still not agreed to");
    assert_eq!(shown(cx), ["cx-line-both"]);
}

/// Turn on with both off switches both on, and a Tension kind switched off in More stays off.
#[gpui::test]
fn turn_on_with_both_off_switches_both_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(false, true);
    let (ws, cx) = library(cx, true);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.tensions_row = false;
                p.reader.kinds[crate::delu_ai_rows::TENSION_KIND] = false;
            },
            cx,
        );
    });
    settle(cx, &ws, WIDE);
    click(cx, &ws, "cx-line-go");
    let p = crate::settings::prefs();
    assert!(prefs::get().meaning_search);
    assert!(crate::delu_ai_rows::comparing_on(&p));
    assert!(!p.reader.kinds[crate::delu_ai_rows::TENSION_KIND]);
    assert_eq!(shown(cx), [""; 0]);
}

/// × hides the line for this pair of facts, also after a restart, and no other line takes its
/// place; a change in either fact brings the line that fits.
#[gpui::test]
fn the_cross_hides_the_line_until_a_fact_changes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), ["cx-line-set-up"]);
    click(cx, &ws, "cx-line-hide");
    assert_eq!(shown(cx), [""; 0], "hidden, and nothing steps forward");
    let kept = crate::settings::prefs().agree_hint.expect("stored");
    let saved = serde_json::to_string(&crate::settings::prefs()).expect("prefs");
    let read: crate::settings::Preferences = serde_json::from_str(&saved).expect("read");
    assert_eq!(read.agree_hint, Some(kept), "a restart keeps it");
    ws.update(cx, |w, cx| {
        w.gx.line = Default::default();
        cx.notify();
    });
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), [""; 0]);
    // the AI fact changes, then changes back: what × hid is over
    connect(&ws, cx);
    switch_off(cx, &ws, Off::AgreeRow);
    settle(cx, &ws, WIDE);
    assert_eq!(crate::settings::prefs().agree_hint, None);
    assert_eq!(shown(cx), ["cx-line-agree"]);
}

/// Switching one fact in Settings never changes the other, and nothing is switched on by the
/// line itself.
#[gpui::test]
fn one_fact_never_changes_the_other(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let (ws, cx) = library(cx, true);
    connect(&ws, cx);
    settle(cx, &ws, WIDE);
    ws.update(cx, |w, cx| w.set_similar_row(false, cx));
    settle(cx, &ws, WIDE);
    assert!(crate::delu_ai_rows::comparing_on(&crate::settings::prefs()));
    assert_eq!(shown(cx), ["cx-line-both"]);
    assert!(
        !prefs::get().meaning_search,
        "the line switches nothing on by itself"
    );
}

/// A download that waits for Wi-Fi by itself has its own line, without ×; Download now
/// fetches at once.
#[gpui::test]
fn mobile_data_has_a_line_with_download_now(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, false);
    link::set_for_test(Link::Metered);
    let (ws, cx) = library(cx, true);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        prefs::set_owed_for_test(Owed::ByYes);
        w.similar_drive(true, cx);
    });
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), ["cx-line-download"]);
    assert!(cx.debug_bounds("cx-line-hide").is_none(), "no ×");
    click(cx, &ws, "cx-line-go");
    ws.read_with(cx, |w, _| assert_eq!(w.sync.hold, None));
    assert_fetching(cx, &ws);
    assert_eq!(shown(cx), [""; 0]);
    let (at, last) = focused_card(cx, &ws).expect("a card has the keys");
    assert_eq!(at, last);
}

/// On a phone the line's button and its × are a finger's size, as Undo is.
#[gpui::test]
fn the_line_is_a_fingers_size_on_a_phone(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let _device = device(true, true);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, PHONE);
    for name in ["cx-line-go", "cx-line-hide"] {
        let b = cx.debug_bounds(name).expect(name);
        assert!(f32::from(b.size.height) >= 44., "{name} {b:?}");
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Set up opens Settings, Delu AI, at the providers; Back to note returns to the same note,
/// and with nothing connected the line still says Set up.
#[gpui::test]
fn set_up_opens_the_providers_and_back_returns_to_the_note(cx: &mut TestAppContext) {
    for size in [WIDE, PHONE] {
        let _device = device(true, true);
        let (ws, cx) = library(cx, true);
        settle(cx, &ws, size);
        let note = ws.read_with(cx, |w, _| w.reader.path.clone());
        let b = cx.debug_bounds("cx-line-go").expect("Set up");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        settle(cx, &ws, size);
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Settings);
            assert_eq!(w.settings_page, Page::Reader);
        });
        let stops = cx.update(|window, _| crate::design::focus::stops(None, window));
        assert!(
            cx.update(|window, cx| window.focused(cx).is_some_and(|f| stops.contains(&f))),
            "a control has the keys"
        );
        assert!(cx.debug_bounds("settings-close").is_some(), "Back to note");
        click(cx, &ws, "settings-close");
        settle(cx, &ws, size);
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Doc);
            assert_eq!(w.reader.path, note);
        });
        ws.update(cx, |w, cx| {
            w.gx.note_connections = true;
            cx.notify();
        });
        settle(cx, &ws, size);
        assert_eq!(shown(cx), ["cx-line-set-up"], "{size:?}");
    }
}

/// The words never call the download a model, and no surface offers two things.
#[gpui::test]
fn a_build_that_cannot_find_similar_notes_offers_nothing(cx: &mut TestAppContext) {
    let _device = device(false, false);
    set_for_test(Some(MeaningSearch::DesktopOnly));
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), [""; 0]);
    set_for_test(None);
}

/// The welcome card stands under the strip, however many lines its words take, and inside a
/// narrow phone.
#[gpui::test]
fn the_graphs_welcome_card_stands_under_its_strip(cx: &mut TestAppContext) {
    let _device = device(false, false);
    let files: Vec<_> = (0..12)
        .map(|i| {
            let next = (i + 1) % 12;
            (
                format!("Note {i}"),
                format!("# Note {i}\n\nSee [[Note {next}]].\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.onboarded = false, cx);
        w.gx_open(Mode::Graph, cx);
    });
    for scale in [1.0, 1.3] {
        crate::themes::set_system_text_scale(scale);
        draw_graph_until_ready(cx, &ws, (320., 640.));
        let strip = cx.debug_bounds("gx-notice").expect("the strip");
        let card = cx.debug_bounds("gx-onboarding").expect("the card");
        assert!(card.top() >= strip.bottom(), "{scale}: {card:?} {strip:?}");
        assert!(card.right() <= gpui::px(320.), "{scale}: {card:?}");
    }
    crate::themes::set_system_text_scale(1.0);
}

/// The Graph's filter sheet stays under the top bar at a large system text size on a short
/// phone, and scrolls: its title and Reset are never off the top.
#[gpui::test]
fn the_graph_filter_sheet_stays_in_a_short_window(cx: &mut TestAppContext) {
    let _device = device(false, false);
    let files: Vec<_> = (0..12)
        .map(|i| {
            let next = (i + 1) % 12;
            (
                format!("Note {i}"),
                format!("# Note {i}\n\nSee [[Note {next}]].\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::themes::set_system_text_scale(1.3);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (320., 480.));
    ws.update(cx, |w, cx| {
        w.gx.filters = true;
        cx.notify();
    });
    draw_graph_until_ready(cx, &ws, (320., 480.));
    let sheet = cx.debug_bounds("gx-filters-sheet").expect("the sheet");
    assert!(
        sheet.top() >= gpui::px(40.) && sheet.bottom() <= gpui::px(480.),
        "{sheet:?}"
    );
    crate::themes::set_system_text_scale(1.0);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The Graph's strip says the list's words, keeps the same × state and switches on where it
/// stands.
#[gpui::test]
fn the_graph_strip_says_the_same_and_shares_the_cross(cx: &mut TestAppContext) {
    let _device = device(false, false);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    let in_list = end_line(cx, &ws);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    settle(cx, &ws, WIDE);
    assert!(cx.debug_bounds("gx-notice").is_some(), "the strip");
    assert_eq!(end_line(cx, &ws), in_list, "one line for both");
    click(cx, &ws, "gx-notice-x");
    assert!(cx.debug_bounds("gx-notice").is_none());
    assert!(crate::settings::prefs().agree_hint.is_some());
    ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    settle(cx, &ws, WIDE);
    assert_eq!(shown(cx), [""; 0], "hidden in the list too");
}

/// Turn on in the Graph's strip does it there, with no trip to Settings.
#[gpui::test]
fn the_graph_strip_turns_similar_notes_on_where_it_stands(cx: &mut TestAppContext) {
    let _device = device(false, false);
    let (ws, cx) = library(cx, true);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    settle(cx, &ws, WIDE);
    click(cx, &ws, "gx-notice-btn");
    assert!(prefs::get().meaning_search);
    ws.read_with(cx, |w, _| assert_eq!(w.view, View::Graph));
    assert!(cx.debug_bounds("gx-notice").is_none());
}

/// Answers each pair check that the first pair disagrees, and keeps how many pairs each call
/// carried.
#[derive(Default)]
struct Answers {
    asked: Mutex<Vec<usize>>,
    /// The answer waits for this.
    gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The key is refused.
    refused: AtomicBool,
}

const SHARED: &str = "Cities copy the same parking quota";

impl delu_ai::LlmClient for Answers {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let tail = req
            .messages
            .last()
            .and_then(|m| m.content.last())
            .map(|p| p.text.as_str())
            .unwrap_or_default();
        let pairs = tail.matches("<passage note=").count() / 2;
        self.asked.lock().expect("calls").push(pairs);
        let gate = self.gate.lock().expect("gate").take();
        let refused = self.refused.load(Ordering::Relaxed);
        let text = serde_json::json!({ "pairs": [{
            "pair": 1, "relation": "pulls_against", "from": "a",
            "quote_a": SHARED, "quote_b": SHARED,
            "reason": "These two pull apart. Which one do you hold?", "confidence": "high"
        }] })
        .to_string();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            if refused {
                return Err(LlmError::Auth);
            }
            Ok(CompletionResponse {
                text,
                usage: Usage::default(),
                model: req.model.model.clone(),
            })
        })
    }
}

impl Answers {
    fn calls(&self) -> Vec<usize> {
        self.asked.lock().expect("calls").clone()
    }

    /// Stands where the provider would, held until the yes.
    fn push(cx: &mut VisualTestContext, ws: &Entity<Workspace>, held: bool) -> Arc<Self> {
        let answers = Arc::new(Self::default());
        let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = answers.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        ws.update(cx, |w, cx| {
            w.graph_push_llm(
                crate::delu_graph::LlmHandle {
                    key_hold: crate::key_state::KeyHold::default(),
                    client: delu_reader::SharedLlm::new(client),
                    model: delu_ai::ModelRef {
                        provider: delu_ai::ProviderKind::Google,
                        model: "mock".into(),
                    },
                    test_double: true,
                    refusal: None,
                    disclosure_held: held,
                },
                cx,
            );
        });
        answers
    }
}

/// Eight notes that open with the same sentence, the first of them open with its list.
fn alike(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let ends = [
        "downtown",
        "near schools",
        "by stations",
        "on arterials",
        "beside markets",
        "around clinics",
        "along canals",
        "behind offices",
    ];
    let files: Vec<(String, String)> = ends
        .iter()
        .enumerate()
        .map(|(i, end)| {
            (
                format!("Parking {i}"),
                format!(
                    "# Parking {i}\n\n{SHARED} from each other, and nobody checks whether the \
                     quota fits the street {end}.\n"
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    let first = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking 0")
            .map(|e| e.id.clone())
            .expect("the first")
    });
    ws.update_in(cx, |w, window, cx| w.open(&first, window, cx));
    ws.update(cx, |w, cx| {
        // nothing is sent for a window nobody looks at
        w.reader.window_active = true;
        w.graph_push_env(cx);
        w.gx.note_connections = true;
        cx.notify();
    });
    (ws, cx)
}

/// Lets builds, debounces and the fold run out.
fn wait(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(200));
        settle(cx, ws, WIDE);
    }
    crate::clock::advance(Duration::from_millis(200));
    settle(cx, ws, WIDE);
}

/// The list's card with the keys, by the other note's path.
fn focused_card(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Option<(String, String)> {
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            let me = w.reader.path.clone()?;
            let last = w.gx_visible_order(&me, cx).pop()?;
            let at =
                w.gx.card_focus
                    .iter()
                    .find(|(_, handle)| handle.is_focused(window))
                    .map(|(at, _)| at.2.as_str().to_owned())?;
            Some((at, last.as_str().to_owned()))
        })
    })
}

/// Turn on with an AI and no yes: nothing is sent. After the yes: one call of at most 5 pairs,
/// also at Only when I ask; no line and no space is left; the focus is on the last card; the
/// find changes its card where it stands and the list does not scroll.
#[gpui::test]
fn turn_on_sends_nothing_before_the_yes_then_one_look(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let _model = Model::hand_in();
    let (ws, cx) = alike(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    connect(&ws, cx);
    switch_off(cx, &ws, Off::NotNow);
    let answers = Answers::push(cx, &ws, true);
    wait(cx, &ws);
    assert_eq!(shown(cx), ["cx-line-agree"]);
    click(cx, &ws, "cx-line-go");
    assert!(
        cx.debug_bounds("consent-title").is_some(),
        "the sheet first"
    );
    wait(cx, &ws);
    assert_eq!(answers.calls(), [0; 0], "nothing before the yes");
    let scrolled = ws.read_with(cx, |w, _| w.gx.scroll.offset());
    for _ in 0..2 {
        ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    }
    wait(cx, &ws);
    let calls = answers.calls();
    assert_eq!(calls.len(), 1, "one call: {calls:?}");
    assert!((1..=5).contains(&calls[0]), "at most 5 pairs: {calls:?}");
    assert_eq!(shown(cx), [""; 0]);
    assert!(
        cx.debug_bounds("cx-line-leaving").is_none(),
        "no space left"
    );
    let (at, last) = focused_card(cx, &ws).expect("a card has the keys");
    assert_eq!(at, last, "the last card");
    let me = ws.read_with(cx, |w, _| w.reader.path.clone().expect("open"));
    let words: Vec<_> = ws.read_with(cx, |w, cx| {
        w.gx_cards(&me, cx).iter().map(|c| c.word()).collect()
    });
    assert_eq!(
        words.iter().filter(|w| **w == CardWord::Disagrees).count(),
        1,
        "{words:?}"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.gx.scroll.offset()), scrolled);
}

/// A look lights the cards it found something for, in the list, and the light goes.
#[gpui::test]
fn a_find_is_lit_where_it_stands(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let _model = Model::hand_in();
    let (ws, cx) = alike(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    connect(&ws, cx);
    switch_off(cx, &ws, Off::AgreeRow);
    let answers = Answers::push(cx, &ws, false);
    wait(cx, &ws);
    let b = cx.debug_bounds("cx-line-go").expect("Turn on");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    // the light is timed: look as soon as the answer is in
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        draw(cx, &ws, WIDE);
        if !answers.calls().is_empty() {
            break;
        }
    }
    cx.run_until_parked();
    draw(cx, &ws, WIDE);
    assert_eq!(answers.calls().len(), 1, "the press is the ask");
    assert!(cx.debug_bounds("gx-card-lit").is_some(), "lit");
    crate::clock::advance(Duration::from_millis(1600));
    ws.update(cx, |_, cx| cx.notify());
    draw(cx, &ws, WIDE);
    assert!(cx.debug_bounds("gx-card-lit").is_none(), "the light goes");
}

fn words(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Vec<CardWord> {
    ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("open");
        w.gx_cards(&me, cx).iter().map(|c| c.word()).collect()
    })
}

/// Lets the graph build and send what it sends, without waiting out the light.
fn step(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        draw(cx, ws, WIDE);
    }
}

/// The agree row switched off while the answer is on its way: nothing of it is shown.
#[gpui::test]
fn a_late_answer_after_switching_off_shows_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let _model = Model::hand_in();
    let (ws, cx) = alike(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    connect(&ws, cx);
    switch_off(cx, &ws, Off::AgreeRow);
    let answers = Answers::push(cx, &ws, false);
    let (open, gate) = oneshot::channel();
    *answers.gate.lock().expect("gate") = Some(gate);
    wait(cx, &ws);
    click(cx, &ws, "cx-line-go");
    step(cx, &ws);
    assert_eq!(answers.calls().len(), 1, "on its way");
    switch_off(cx, &ws, Off::AgreeRow);
    open.send(()).expect("waited for");
    step(cx, &ws);
    let words = words(cx, &ws);
    assert!(
        !words.contains(&CardWord::Disagrees),
        "switched off: {words:?}"
    );
    assert!(cx.debug_bounds("gx-card-lit").is_none());
    assert_eq!(shown(cx), ["cx-line-agree"], "the line that fits");
}

/// A call that fails is said at the foot, with its button, never in the line.
#[gpui::test]
fn a_failed_look_shows_only_at_the_foot(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let _model = Model::hand_in();
    let (ws, cx) = alike(cx);
    connect(&ws, cx);
    switch_off(cx, &ws, Off::AgreeRow);
    let answers = Answers::push(cx, &ws, false);
    answers.refused.store(true, Ordering::Relaxed);
    wait(cx, &ws);
    click(cx, &ws, "cx-line-go");
    step(cx, &ws);
    assert!(!answers.calls().is_empty(), "asked");
    assert_eq!(shown(cx), [""; 0], "nothing in the line");
    // A refused sign-in is mended in Settings, not by asking again.
    assert!(
        cx.debug_bounds("gx-foot-change-model").is_some(),
        "the foot offers Change model"
    );
    assert!(cx.debug_bounds("gx-foot-retry").is_none(), "and only that");
}

/// After Set up: nothing is sent while still in Settings, and one look at the note on the way
/// back.
#[gpui::test]
fn set_up_looks_at_the_note_once_on_the_way_back(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = device(true, true);
    let _model = Model::hand_in();
    let (ws, cx) = alike(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    wait(cx, &ws);
    assert_eq!(shown(cx), ["cx-line-set-up"]);
    click(cx, &ws, "cx-line-go");
    connect(&ws, cx);
    let answers = Answers::push(cx, &ws, false);
    step(cx, &ws);
    ws.read_with(cx, |w, _| assert_eq!(w.view, View::Settings, "no jump"));
    assert_eq!(answers.calls(), [0; 0], "not before");
    click(cx, &ws, "settings-close");
    step(cx, &ws);
    assert_eq!(answers.calls().len(), 1, "one look");
    ws.read_with(cx, |w, _| assert_eq!(w.view, View::Doc));
}

/// Never two lines, also while the download runs, waits or has failed.
#[gpui::test]
fn never_two_lines_in_any_state_of_the_download(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    use crate::delu_sync::EmbedPhase;
    use crate::delu_sync::link::Wait;
    let _device = device(true, false);
    let (ws, cx) = library(cx, true);
    let states = [
        (EmbedPhase::Downloading, None),
        (EmbedPhase::Failed("broke".into()), None),
        (EmbedPhase::Off, Some(Wait::Wifi)),
        (EmbedPhase::Off, Some(Wait::Connection)),
    ];
    for ai in [false, true] {
        if ai {
            connect(&ws, cx);
        }
        for (phase, hold) in &states {
            ws.update(cx, |w, cx| {
                w.sync.embed = phase.clone();
                w.sync.hold = *hold;
                cx.notify();
            });
            settle(cx, &ws, WIDE);
            // `shown` fails on two; with both on, only the wait for Wi-Fi has a line
            let lines = shown(cx);
            if ai {
                let wifi = *hold == Some(Wait::Wifi);
                assert_eq!(lines.contains(&"cx-line-download"), wifi, "{phase:?}");
            } else {
                assert_eq!(lines, [""; 0], "{phase:?} {hold:?}");
            }
        }
    }
}

/// A key down (held: a repeat) or up, as the system sends it.
fn key(cx: &mut VisualTestContext, name: &'static str, down: bool, is_held: bool) {
    let keystroke = gpui::Keystroke::parse(name).expect("a key");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        let event = if down {
            gpui::KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }
            .to_platform_input()
        } else {
            gpui::KeyUpEvent { keystroke }.to_platform_input()
        };
        window.dispatch_event(event, cx);
    });
    cx.run_until_parked();
}

/// The button that was pressed is gone: the last card has the keys, on its relation line. A
/// held Enter presses once and never the control that gets the keys next.
#[gpui::test]
fn after_a_press_the_last_card_has_the_keys_and_a_held_enter_presses_once(cx: &mut TestAppContext) {
    let _device = device(false, true);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    // the keys on the line's button, the ring shown
    cx.update(|window, _| crate::design::focus::show(window));
    ws.update(cx, |w, cx| {
        w.gx.line.focus_line();
        cx.notify();
    });
    settle(cx, &ws, WIDE);
    key(cx, "enter", true, false);
    for _ in 0..5 {
        key(cx, "enter", true, true);
        settle(cx, &ws, WIDE);
    }
    key(cx, "enter", false, false);
    settle(cx, &ws, WIDE);
    assert!(prefs::get().meaning_search, "pressed");
    assert!(cx.debug_bounds("consent-title").is_none());
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "the card was not pressed")
    });
    let (at, last) = focused_card(cx, &ws).expect("a card has the keys");
    assert_eq!(at, last);
}

/// The same after ×.
#[gpui::test]
fn after_the_cross_the_last_card_has_the_keys(cx: &mut TestAppContext) {
    let _device = device(true, true);
    let (ws, cx) = library(cx, true);
    settle(cx, &ws, WIDE);
    click(cx, &ws, "cx-line-hide");
    let (at, last) = focused_card(cx, &ws).expect("a card has the keys");
    assert_eq!(at, last);
}

/// In an empty list there is no card to take the keys: the chosen chip has them.
#[gpui::test]
fn in_an_empty_list_the_chosen_chip_has_the_keys(cx: &mut TestAppContext) {
    let _device = device(true, true);
    let (ws, cx) = library(cx, false);
    settle(cx, &ws, WIDE);
    click(cx, &ws, "cx-line-hide");
    // the chip after the chosen one, All, is Tensions
    cx.simulate_keystrokes("tab");
    settle(cx, &ws, WIDE);
    key(cx, "enter", true, false);
    key(cx, "enter", false, false);
    settle(cx, &ws, WIDE);
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.mask,
            crate::delu_graph::ui::PanelFilter::Tensions.mask()
        );
    });
}

/// Reached through Set up, the page stays after the yes or Not now, and Back to note has the
/// keys: one Enter returns to the note.
#[gpui::test]
fn after_the_yes_or_not_now_back_to_note_has_the_keys(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    use crate::delu_consent::{Action, Row};
    use crate::delu_settings::{Provider, save_test_key};
    for yes in [true, false] {
        let _device = device(true, true);
        let (ws, cx) = library(cx, true);
        settle(cx, &ws, WIDE);
        click(cx, &ws, "cx-line-go");
        cx.update(|_, app| save_test_key(app, Provider::Google, "g-test-1"));
        ws.update(cx, |w, cx| {
            w.set_pref(|p| p.reader.provider = Provider::Google, cx);
            crate::delu_consent::request(Action::TurnOn(Row::Agree), cx);
        });
        settle(cx, &ws, WIDE);
        assert!(cx.debug_bounds("consent-title").is_some(), "the one yes");
        if yes {
            ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
            settle(cx, &ws, WIDE);
        } else {
            super::read_the_sheet();
            click(cx, &ws, "consent-not-now");
        }
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Settings, "the page stays")
        });
        key(cx, "enter", true, false);
        key(cx, "enter", false, false);
        settle(cx, &ws, WIDE);
        ws.read_with(cx, |w, _| assert_eq!(w.view, View::Doc, "yes={yes}"));
    }
}
