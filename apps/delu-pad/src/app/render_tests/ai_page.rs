//! Settings › Delu AI: the three rows and what hangs on them, one test per state of
//! the page. Library data is temporary; nothing is sent.

use super::{draw, open_library, open_with_note};
#[cfg(not(target_family = "wasm"))]
use super::{fake_bridge_http, open_with_text, ready_remote};
use crate::app::Workspace;
use crate::delu_ai_rows::{AgreeRow, TENSION_KIND, agree_on, agree_row};
use crate::delu_settings::Cadence;
use crate::delu_sync::capability::set_similar_files_for_test;
use crate::delu_sync::prefs::{
    Owed, set_meaning_for_test, set_owed_for_test, set_started_for_test,
};
use crate::delu_sync::{EmbedPhase, SimilarFiles};
use crate::settings::Page;
use gpui::{Entity, TestAppContext, VisualTestContext};

const WIDE: (f32, f32) = (1440., 2400.);

const ASK: &str = "Delu underlines and asks about the paragraph you just wrote. It never writes.";
const SIMILAR: &str = "Finds notes on the same subject, on this device without AI.";
const SIMILAR_NAMING_THE_OPTION: &str = "Finds notes on the same subject, on this device \
     without AI. To see whether they agree, use the option below.";
const SIMILAR_TO_FETCH: &str = "Finds notes on the same subject, on this device without AI. \
     One 30 MB download. To see whether they agree, use the option below.";
const AGREE: &str = "Delu compares similar notes and says whether they agree. Uses your AI.";
const AGREE_NO_AI: &str = "Delu compares similar notes and says whether they agree. Needs an AI.";
const FIRST: &str = "Turn on Find similar notes first.";
const READING_ONLY: &str =
    "Delu checks the paragraph you write. Comparing notes is switched off in More.";

/// A library with the folders the chips name.
const WITH_FOLDERS: [&str; 3] = ["Parking", "Journal/Monday", "Work/Plan"];

/// The saved sync choices and the files as one test sees them.
pub(super) struct Device;

impl Device {
    pub(super) fn new(wanted: bool, started: bool, files: bool) -> Self {
        set_meaning_for_test(Some(wanted));
        set_started_for_test(Some(started));
        set_similar_files_for_test(files);
        Device
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        set_meaning_for_test(None);
        set_started_for_test(None);
        set_similar_files_for_test(false);
        set_owed_for_test(Owed::No);
        crate::delu_sync::link::set_for_test(crate::delu_sync::link::Link::Open);
    }
}

/// A provider in use and the consent sheet answered yes.
pub(super) fn connect(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    use crate::delu_settings::{Provider, save_test_key};
    cx.update(|_, app| save_test_key(app, Provider::Google, "g-test-1"));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::Google;
                p.reader.consent_once = true;
                p.reader.consent_version = 1;
            },
            cx,
        );
    });
}

fn show(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    // The first frame asks about the files; the second shows the answer.
    draw(cx, ws, size);
    draw(cx, ws, size);
}

fn press(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &'static str) {
    let b = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, ws, WIDE);
}

fn has(cx: &mut VisualTestContext, what: &'static str) -> bool {
    cx.debug_bounds(what).is_some()
}

#[track_caller]
fn all(cx: &mut VisualTestContext, what: &[&'static str]) {
    for w in what {
        assert!(has(cx, w), "{w} is on the page");
    }
}

#[track_caller]
fn none(cx: &mut VisualTestContext, what: &[&'static str]) {
    for w in what {
        assert!(!has(cx, w), "{w} is not on the page");
    }
}

/// s-none: no provider. The AI rows and When say "Needs an AI." with Set up, the limit is
/// held, and similar notes run and name the option below.
#[gpui::test]
fn with_no_ai_the_ai_rows_offer_set_up(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    show(&ws, cx, WIDE);
    all(
        cx,
        &[
            "reader-ask-setup",
            "reader-agree-setup",
            "reader-similar",
            "Needs an AI.",
            AGREE_NO_AI,
            SIMILAR_NAMING_THE_OPTION,
            "Needs an AI. Find similar notes works without one.",
            "Nothing sent today \u{b7} no AI set up",
            "Folders Delu skips",
            "This device",
        ],
    );
    // no "Your AI" beside Set up: that reads as a second state
    none(
        cx,
        &["reader-ask", "reader-agree", "reader-stopped", "Your AI"],
    );
    let cap = crate::settings::prefs().reader.daily_cap_cents;
    press(&ws, cx, "reader-cap-more");
    assert_eq!(
        crate::settings::prefs().reader.daily_cap_cents,
        cap,
        "the limit is held with nothing to spend"
    );
    let cadence = crate::settings::prefs().reader.cadence;
    press(&ws, cx, "reader-cadence-ask");
    assert_eq!(
        crate::settings::prefs().reader.cadence,
        cadence,
        "When is held"
    );
}

/// Set up goes up to the providers on this page and puts the keys on the first one.
#[gpui::test]
fn set_up_moves_the_keys_to_the_first_provider(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    let short = (1100., 500.);
    show(&ws, cx, short);
    // Scroll until Set up is at the top of the window, the providers above it.
    let below = cx.debug_bounds("reader-agree-setup").expect("Set up").top();
    let scroll = crate::design::scroll::handle("reader-page");
    scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(60.) - below));
    draw(cx, &ws, short);
    let setup = cx.debug_bounds("reader-agree-setup").expect("Set up");
    cx.simulate_click(setup.center(), gpui::Modifiers::none());
    draw(cx, &ws, short);
    draw(cx, &ws, short);
    let first = crate::delu_settings::Provider::listed(false)
        .next()
        .expect("a provider")
        .name();
    let row = cx.debug_bounds(first).expect("the first provider row");
    let focused = cx.update(|window, cx| {
        window
            .focused(cx)
            .and_then(|h| crate::design::focus::bounds_of(&h))
    });
    let focused = focused.expect("the keys are somewhere");
    assert!(
        focused.contains(&row.center()),
        "the first provider has the keys: {focused:?} vs {row:?}"
    );
    assert!(
        row.top() >= gpui::px(0.) && row.bottom() <= gpui::px(short.1),
        "and is in view: {row:?}"
    );
}

/// Connected, files here: all three on, the plain sentences, nothing extra.
#[gpui::test]
fn connected_everything_is_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    all(
        cx,
        &[
            "reader-ask",
            "reader-similar",
            "reader-agree",
            ASK,
            SIMILAR,
            AGREE,
            "$0.00 of $1.00 today \u{b7} resets at midnight",
        ],
    );
    none(
        cx,
        &[
            "reader-ask-setup",
            "reader-agree-setup",
            "reader-similar-download",
            "reader-similar-bar",
            "reader-stopped",
            SIMILAR_NAMING_THE_OPTION,
        ],
    );
    assert_eq!(
        ws.read_with(cx, |w, _| (w.sync.similar_files, w.sync.embed.clone())),
        (SimilarFiles::Kept, EmbedPhase::Off),
        "files already here are neither fetched nor read for looking"
    );
    // Each switch writes its own saved choice.
    press(&ws, cx, "reader-ask");
    assert!(!crate::settings::prefs().reader.questions_enabled);
    press(&ws, cx, "reader-agree");
    assert!(!crate::settings::prefs().reader.tensions_row);
    all(cx, &[SIMILAR_NAMING_THE_OPTION]);
}

/// s-nodl: the download on its way, the agree row on and waiting.
#[gpui::test]
fn a_download_shows_its_bar_and_its_megabytes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    ws.update(cx, |w, cx| {
        w.sync.embed = EmbedPhase::Downloading;
        w.sync.embed_received = 12_400_000;
        w.sync.embed_total = Some(30_236_760);
        cx.notify();
    });
    draw(cx, &ws, WIDE);
    all(
        cx,
        &[
            "Downloading 12 of 30 MB",
            "reader-similar-bar",
            AGREE,
            "reader-agree",
        ],
    );
    let track = cx.debug_bounds("reader-similar-bar").expect("the bar");
    let filled = cx
        .debug_bounds("reader-similar-bar-fill")
        .expect("the filled part");
    let part = f32::from(filled.size.width) / f32::from(track.size.width);
    assert!((0.37..0.45).contains(&part), "{part}");
}

/// Asked for once and gone from the device: Download now, and nothing fetched until pressed.
#[gpui::test]
fn missing_files_wait_for_a_press(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    all(cx, &["reader-similar-download", "reader-similar"]);
    ws.read_with(cx, |w, _| {
        assert!(!w.sync.embed_armed);
        assert_eq!(
            w.sync.embed,
            EmbedPhase::Off,
            "nothing is fetched by itself"
        );
    });
    press(&ws, cx, "reader-similar-download");
    assert!(
        ws.read_with(cx, |w, _| w.sync.embed_armed),
        "the press asks"
    );
}

/// A save from before this page with similar notes "on" but never fetched: shown off, one
/// download named, the agree row held. The update downloads nothing.
#[gpui::test]
fn never_fetched_shows_off_and_the_agree_row_waits_for_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    all(cx, &[SIMILAR_TO_FETCH, FIRST]);
    ws.read_with(cx, |w, _| {
        assert!(!w.similar_facts().row().on());
        assert!(!w.sync.embed_armed);
        assert_eq!(w.sync.embed, EmbedPhase::Off);
    });
    let row = crate::settings::prefs().reader.tensions_row;
    press(&ws, cx, "reader-agree");
    assert_eq!(crate::settings::prefs().reader.tensions_row, row, "held");
    press(&ws, cx, "reader-similar");
    assert!(
        ws.read_with(cx, |w, _| w.sync.embed_armed),
        "the row's switch is the press that fetches"
    );
}

/// A failed download says why and offers another try.
#[gpui::test]
fn a_failed_download_offers_another_try(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    ws.update(cx, |w, cx| {
        w.sync.embed = EmbedPhase::Failed("no network".to_owned());
        cx.notify();
    });
    draw(cx, &ws, WIDE);
    all(
        cx,
        &[
            "reader-similar-retry",
            "Could not download the files for similar notes. no network",
        ],
    );
}

/// s-stopped: the notice, the full bar, When held; Raise the limit lets Delu on again.
#[gpui::test]
fn at_the_daily_limit_the_page_says_stopped(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.daily_cap_cents = 25, cx);
        let usage = delu_ai::Usage {
            input: 4_000_000,
            output: 1_000_000,
            ..delu_ai::Usage::default()
        };
        w.reader.spend.borrow_mut().record(
            crate::delu_reader::clock::now_ms(),
            "claude-haiku-5-5",
            &usage,
            false,
        );
    });
    show(&ws, cx, WIDE);
    all(
        cx,
        &[
            "reader-stopped",
            "reader-raise-limit",
            "Paused until tomorrow, or until you raise the limit.",
        ],
    );
    let track = cx.debug_bounds("reader-limit-bar").expect("the bar");
    let filled = cx.debug_bounds("reader-limit-bar-fill").expect("the fill");
    assert!(filled.size.width >= track.size.width - gpui::px(2.));
    press(&ws, cx, "reader-raise-limit");
    assert_eq!(crate::settings::prefs().reader.daily_cap_cents, 50);
}

/// Rest 6: a $0.00 limit is reached before anything is spent, and the page says so.
#[gpui::test]
fn a_zero_limit_says_why_nothing_runs(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.daily_cap_cents = 0, cx));
    show(&ws, cx, WIDE);
    all(
        cx,
        &[
            "reader-stopped",
            "reader-raise-limit",
            "Paused until you raise the limit.",
        ],
    );
    press(&ws, cx, "reader-raise-limit");
    assert_eq!(crate::settings::prefs().reader.daily_cap_cents, 25);
    none(cx, &["reader-stopped", "Paused until you raise the limit."]);
}

/// s-off: all three off. Each row says so with its switch, and When is held.
#[gpui::test]
fn all_off_keeps_the_sentences_and_holds_what_cannot_run(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(false, true, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
        w.set_pref(|p| p.reader.tensions_row = false, cx);
    });
    show(&ws, cx, WIDE);
    all(
        cx,
        &[
            ASK,
            SIMILAR_NAMING_THE_OPTION,
            FIRST,
            // PO: what makes When usable again, not one of the three rows being off.
            "Turn on either choice above to choose when.",
        ],
    );
    assert!(!ws.read_with(cx, |w, _| w.similar_facts().row().on()));
    assert_eq!(
        ws.read_with(cx, |w, _| w.sync.embed.clone()),
        EmbedPhase::Off,
        "a saved off loads nothing"
    );
}

const ONE_WHEN: &str =
    "One choice for questions and for agreeing or disagreeing notes. Check me always works.";

const ONE_WHEN_QUESTIONS_OFF: &str =
    "One choice for questions and for agreeing or disagreeing notes.";

/// When holds comparing too (§4.1), so it stays usable while either AI row is on.
#[gpui::test]
fn when_stays_usable_while_either_ai_row_is_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(false, true, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
    });
    show(&ws, cx, WIDE);
    // Check me reads nothing with questions off, so it is not promised here.
    all(cx, &[ONE_WHEN_QUESTIONS_OFF]);
    none(cx, &[ONE_WHEN]);
    press(&ws, cx, "reader-cadence-ask");
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::OnAsk);
    // Saving only brings questions.
    let on_save = crate::settings::prefs().reader.on_save_check;
    press(&ws, cx, "reader-on-save");
    assert_eq!(crate::settings::prefs().reader.on_save_check, on_save);
}

/// Check me with questions off says so, with the way to switch them on; nothing is read
/// and no sheet opens.
#[gpui::test]
fn check_me_says_questions_are_off(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(false, false, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
    });
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(has(cx, "toaster"), "the press is answered");
    assert_eq!(
        cx.update(|_, app| crate::delu_consent::pending(app, ws.entity_id())),
        None
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.active_notes()),
        0,
        "nothing is being read"
    );
}

/// With questions switched off no schedule reads the note, so the status names none.
#[gpui::test]
fn the_status_names_no_schedule_while_questions_are_off(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(false, false, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    let said = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        draw(cx, ws, WIDE);
        ws.read_with(cx, |w, cx| {
            let id = ws.entity_id();
            format!(
                "{} | {}",
                w.reader.status_text(cx, id),
                w.reader.status_popover(cx, id).0
            )
        })
    };
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx);
    });
    assert!(said(&ws, cx).contains("reads only when you ask"));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
    });
    for cadence in [Cadence::Paragraph, Cadence::FiveMinutes, Cadence::OnAsk] {
        ws.update(cx, |w, cx| w.set_pref(|p| p.reader.cadence = cadence, cx));
        let said = said(&ws, cx);
        assert!(
            !said.contains("reads only") && !said.contains("reads every"),
            "{cadence:?}: {said}"
        );
    }
}

/// The limit's notice says Delu reads again and Check me works: not with questions off.
#[gpui::test]
fn the_limit_notice_promises_no_read_while_questions_are_off(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(false, true, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.daily_cap_cents = 0, cx);
    });
    show(&ws, cx, WIDE);
    all(cx, &["reader-raise-limit"]);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
    });
    draw(cx, &ws, WIDE);
    none(cx, &["reader-raise-limit"]);
}

/// Offline and not yet allowed: the line asks for the yes, it does not say Delu will check
/// again by itself.
#[gpui::test]
fn offline_before_the_yes_asks_for_permission(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    use crate::delu_settings::{KeyCheck, Provider, seed_test_key_check};
    let _device = Device::new(false, false, false);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = false;
                p.reader.consent_version = 0;
            },
            cx,
        );
        seed_test_key_check(cx, Provider::Google, KeyCheck::NoNetwork);
    });
    show(&ws, cx, WIDE);
    all(cx, &["reader-status-review"]);
}

/// The folders: a chip each, removed by its ×, added from the field.
#[gpui::test]
fn skipped_folders_are_chips_that_can_go_and_come(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_library(cx, &WITH_FOLDERS);
    show(&ws, cx, WIDE);
    all(cx, &["reader-folder-0", "reader-folder-add"]);
    press(&ws, cx, "reader-folder-remove-0");
    assert!(crate::settings::prefs().graph.ignore_folders.is_empty());
    press(&ws, cx, "reader-folder-add");
    cx.simulate_input("Work/");
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, WIDE);
    assert_eq!(crate::settings::prefs().graph.ignore_folders, ["Work"]);
    all(cx, &["reader-folder-0", "reader-folder-add"]);
}

/// More holds the single switches; each says why when it cannot move.
#[gpui::test]
fn more_has_the_single_switches(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    show(&ws, cx, WIDE);
    none(
        cx,
        &["reader-similar-topic", "reader-compare", "reader-kind-4"],
    );
    press(&ws, cx, "reader-advanced");
    all(
        cx,
        &[
            "reader-similar-topic",
            "reader-same-question",
            "reader-compare",
            "reader-kind-4",
            "reader-battery",
            "reader-less",
            "privacy-guide",
        ],
    );
    none(cx, &["search-meaning", FIRST]);
    press(&ws, cx, "reader-compare");
    assert!(!crate::settings::prefs().graph.ai_relations_on());
    press(&ws, cx, "reader-similar-topic");
    assert!(!crate::settings::prefs().graph.similar);
    // With the agree row off, the two switches under it are held and keep their value.
    press(&ws, cx, "reader-agree");
    all(cx, &["Turn on Spot where notes agree or disagree first."]);
    let kind = crate::settings::prefs().reader.kinds[4];
    press(&ws, cx, "reader-kind-4");
    assert_eq!(crate::settings::prefs().reader.kinds[4], kind);
}

/// H4: comparing off under More leaves the row on, and it says what still happens. Off and on
/// again by the person turns both on.
#[gpui::test]
fn comparing_switched_off_says_the_paragraph_is_still_checked(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    const READING: &str =
        "Delu checks the paragraph you write. Comparing notes is switched off in More.";
    let _device = Device::new(true, true, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.set_ai_relations(false), cx)
    });
    show(&ws, cx, WIDE);
    all(cx, &["reader-agree", READING]);
    none(cx, &[AGREE]);
    press(&ws, cx, "reader-agree");
    press(&ws, cx, "reader-agree");
    all(cx, &[AGREE]);
    none(cx, &[READING]);
    let p = crate::settings::prefs();
    assert!(p.graph.ai_relations_on() && p.reader.kinds[4]);
}

/// Every state fits a phone: nothing sideways, the picture on top and the sentence across.
#[gpui::test]
fn the_rows_fit_a_phone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    for width in [390., 320.] {
        let size = (width, 2600.);
        show(&ws, cx, size);
        for id in [
            "reader-row-ask",
            "reader-row-similar",
            "reader-row-agree",
            "reader-pic-ask",
            "reader-pic-similar",
            "reader-pic-agree",
            "reader-ask",
            "reader-similar",
            "reader-agree",
            "reader-limit-bar",
            "reader-cap-more",
            ASK,
            SIMILAR,
            AGREE,
        ] {
            let b = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} at {width}"));
            assert!(
                b.left() >= gpui::px(0.) && b.right() <= gpui::px(width),
                "{id} fits across {width}: {b:?}"
            );
        }
        let pic = cx.debug_bounds("reader-pic-ask").expect("the picture");
        let row = cx.debug_bounds("reader-row-ask").expect("the row");
        let words = cx.debug_bounds(ASK).expect("the sentence");
        assert!(
            pic.size.width >= row.size.width - gpui::px(1.),
            "full width"
        );
        assert!(words.top() > pic.bottom(), "under the picture");
        assert!(
            words.size.width >= row.size.width - gpui::px(1.),
            "full width"
        );
    }
}

/// PO: the similar-notes picture is two note titles joined by the dotted line, inside its
/// tile, at both widths.
#[gpui::test]
fn the_similar_picture_is_two_joined_titles(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    connect(&ws, cx);
    for width in [1440., 390., 320.] {
        show(&ws, cx, (width, 2600.));
        let mut bounds = |id: &'static str| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} at {width}"))
        };
        let tile = bounds("reader-pic-similar");
        let (a, b) = (bounds("reader-pic-note-a"), bounds("reader-pic-note-b"));
        assert_eq!(a.left(), b.left(), "one under the other at {width}");
        assert!(
            a.bottom() < b.top(),
            "the line between at {width}: {a:?} {b:?}"
        );
        assert!(
            a.left() >= tile.left() && a.right().max(b.right()) <= tile.right(),
            "inside the tile at {width}: {a:?} {b:?} {tile:?}"
        );
    }
}

/// A build with no files of its own to fetch: the row is there and pressing it writes nothing.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_desktop_only_build_holds_the_similar_row(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};

    set_for_test(Some(MeaningSearch::DesktopOnly));
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    show(&ws, cx, WIDE);
    press(&ws, cx, "reader-similar");
    assert!(
        crate::delu_sync::prefs::get().meaning_search,
        "the saved choice stays"
    );
    ws.read_with(cx, |w, _| assert!(!w.sync.embed_armed, "nothing starts"));
    set_for_test(None);
}

/// The old page's look switches are in the Graph's menu, on a wide window and a phone alike.
#[gpui::test]
fn the_graph_menu_holds_the_look_switches(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::Mode;

    for size in [(1440., 900.), (390., 844.)] {
        let (ws, cx) = open_with_note(cx);
        draw(cx, &ws, size);
        ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
        draw(cx, &ws, size);
        let before = crate::settings::prefs().graph;
        press_at(&ws, cx, "gx-more", size);
        all(
            cx,
            &[
                "gx-more-count",
                "gx-more-excerpts",
                "gx-more-ideas",
                "gx-more-battery",
            ],
        );
        press_at(&ws, cx, "gx-more-excerpts", size);
        press_at(&ws, cx, "gx-more-battery", size);
        let after = crate::settings::prefs().graph;
        assert_eq!(after.excerpts, !before.excerpts, "at {size:?}");
        assert_eq!(after.layout_on_battery, !before.layout_on_battery);
        all(cx, &["gx-more-count"]);
        press_at(&ws, cx, "gx-more", size);
        draw(cx, &ws, size);
        ws.read_with(cx, |w, _| {
            assert!(!w.gx.more.open, "a second press closes it")
        });
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.graph.excerpts = before.excerpts;
                    p.graph.layout_on_battery = before.layout_on_battery;
                },
                cx,
            );
        });
    }
}

fn press_at(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: &'static str,
    size: (f32, f32),
) {
    let b = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} at {size:?}"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, ws, size);
    draw(cx, ws, size);
}

/// "Check the whole library" sits with the Tensions count while Delu compares, and not
/// otherwise.
#[gpui::test]
fn the_library_check_is_beside_the_tensions(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    use crate::delu_graph::ui::Mode;

    let (ws, cx) = open_with_note(cx);
    let size = (1440., 900.);
    draw(cx, &ws, size);
    ws.update(cx, |w, cx| w.gx_open(Mode::Tensions, cx));
    draw(cx, &ws, size);
    none(cx, &["gx-pass"]);
    connect(&ws, cx);
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    // one note: there, and off
    all(cx, &["gx-pass-off"]);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.tensions_row = false, cx);
    });
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    none(cx, &["gx-pass", "gx-pass-off"]);
}

/// Rebuild the graph moved to General.
#[gpui::test]
fn general_has_the_rebuild(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, WIDE);
    draw(cx, &ws, WIDE);
    all(cx, &["graph-rebuild"]);
    press(&ws, cx, "graph-rebuild");
}

/// On a phone the daily line wraps beside its stepper, never under it, and a skipped
/// folder's remove is a full touch target.
#[gpui::test]
fn the_daily_line_keeps_clear_of_the_stepper_on_a_phone(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_library(cx, &WITH_FOLDERS);
    for width in [390., 320.] {
        show(&ws, cx, (width, 2600.));
        let words = cx
            .debug_bounds("Nothing sent today \u{b7} no AI set up")
            .expect("the daily line");
        let less = cx.debug_bounds("reader-cap-less").expect("the stepper");
        assert!(
            words.right() <= less.left(),
            "at {width}: {words:?} {less:?}"
        );
        let remove = cx
            .debug_bounds("reader-folder-remove-0")
            .expect("the folder chip");
        assert!(
            remove.size.width >= gpui::px(44.) && remove.size.height >= gpui::px(44.),
            "{remove:?}"
        );
    }
}

/// Whether the keyboard's ring is round `id`.
fn ringed(cx: &mut VisualTestContext, id: &'static str) -> bool {
    let control = cx.debug_bounds(id).map(|b| b.center());
    control.is_some() && cx.debug_bounds("focus-ring").map(|r| r.center()) == control
}

/// Focus goes to Add folder after the last folder is removed, after Add, and after Esc.
#[gpui::test]
fn the_folder_keys_go_back_to_add_folder(cx: &mut TestAppContext) {
    use super::graph::{activate, tab_to};
    const AT: (f32, f32) = (1440., 900.);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_library(cx, &WITH_FOLDERS);
    show(&ws, cx, AT);
    tab_to(cx, &ws, "reader-folder-remove-0");
    activate(cx, &ws, "enter");
    assert!(crate::settings::prefs().graph.ignore_folders.is_empty());
    assert!(ringed(cx, "reader-folder-add"), "after the last one went");
    activate(cx, &ws, "enter");
    assert!(
        cx.debug_bounds("reader-folder-confirm").is_some(),
        "the field"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, AT);
    draw(cx, &ws, AT);
    assert!(ringed(cx, "reader-folder-add"), "after Esc");
    activate(cx, &ws, "enter");
    cx.simulate_input("Work");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, AT);
    draw(cx, &ws, AT);
    assert_eq!(crate::settings::prefs().graph.ignore_folders, ["Work"]);
    assert!(ringed(cx, "reader-folder-add"), "after Add");
}

/// Section 5: a screen reader hears what minus and plus do, not the signs.
#[gpui::test]
fn the_steppers_have_names(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_library(cx, &WITH_FOLDERS);
    show(&ws, cx, WIDE);
    let more = cx.debug_bounds("reader-advanced").expect("the More row");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    draw(cx, &ws, WIDE);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("the accessibility tree");
    for name in [
        "Lower the daily limit",
        "Raise the daily limit",
        "Fewer comments per check",
        "More comments per check",
        "Remove ",
    ] {
        assert!(tree.contains(name), "{name}");
    }
}

/// PO: one button style on the page, the one "Add key" wears.
#[gpui::test]
fn every_button_on_the_page_is_the_add_key_button(cx: &mut TestAppContext) {
    let _device = Device::new(false, true, true);
    let (ws, cx) = open_with_note(cx);
    show(&ws, cx, WIDE);
    let height = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id}"))
            .size
            .height
    };
    let add_key = height(cx, "reader-right-OpenAi");
    for id in [
        "reader-ask-setup",
        "reader-agree-setup",
        "reader-folder-add",
    ] {
        assert_eq!(height(cx, id), add_key, "{id}");
    }
}

/// H5: the agree row over every position of Ask questions, its own switch, Compare similar
/// notes and the Tension kind. It never shows on with nothing running, and says which half.
#[gpui::test]
fn the_agree_row_says_only_what_runs(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let (ws, cx) = super::open_with_note(cx);
    connect(&ws, cx);
    for n in 0..16u32 {
        let [ask, agree, compare, kind] = [0, 1, 2, 3].map(|i| n & (1 << i) != 0);
        let case = format!("ask {ask}, row {agree}, compare {compare}, kind {kind}");
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.reader.questions_enabled = ask;
                    p.reader.tensions_row = agree;
                    p.reader.kinds[TENSION_KIND] = kind;
                    p.graph.set_ai_relations(compare);
                },
                cx,
            );
        });
        show(&ws, cx, WIDE);
        let p = crate::settings::prefs();
        let (reads, compares) = (ask && agree && kind, agree && compare);
        assert_eq!(agree_on(&p), reads || compares, "the switch: {case}");
        let row = ws.read_with(cx, |w, _| agree_row(true, w.similar_facts().row(), &p));
        assert_eq!(
            row,
            AgreeRow::Set {
                on: reads || compares
            },
            "{case}"
        );
        let says = if reads && !compare {
            READING_ONLY
        } else {
            AGREE
        };
        assert!(has(cx, says), "says {says:?}: {case}");
    }
}

/// H5 on the wire: with comparing off, the row says the paragraph is checked only when a
/// saved paragraph really is read.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_paragraph_is_read_when_the_row_says_so(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use delu_doc::editor::core::{Pos, Selection};
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    for (ask, said) in [(false, false), (true, true)] {
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.reader.consent_once = true;
                    p.reader.on_save_check = true;
                    p.reader.questions_enabled = ask;
                    p.graph.set_ai_relations(false);
                },
                cx,
            );
            w.reader.window_active = true;
        });
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("editor");
            ed.update(cx, |e, _| {
                let mut last = None;
                e.core.doc.for_each_block(|b| {
                    if b.kind.has_text() {
                        last = Some((b.id, b.text.len()));
                    }
                });
                let (id, n) = last.expect("a paragraph");
                e.core.sel = Selection::caret(Pos::new(id, n));
                e.core.insert_text(" Every city, always.");
            });
            window.focus(&ed.read(cx).focus.clone(), cx);
            cx.notify();
            w.schedule_save(window, cx);
        });
        let from = mock.calls();
        cx.simulate_keystrokes("cmd-s");
        for _ in 0..20 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
        }
        assert_eq!(mock.calls() > from, said, "ask {ask}: read");
        assert_eq!(
            agree_on(&crate::settings::prefs()),
            said,
            "ask {ask}: switch"
        );
    }
    crate::delu_reader::env::set_power_for_test(None);
}

/// The line under the folders says all that skipping now stops, in the design's two lengths.
#[gpui::test]
fn the_skipped_folders_say_delu_never_reads_them_by_itself(cx: &mut TestAppContext) {
    const FULL: &str = "Delu never reads a note in these folders by itself: no questions while \
        you write, no similar notes, no quotes from them in a check of another note. Pressing \
        Check me inside one still works for that note.";
    const SHORT: &str = "Delu never reads a note in these folders by itself. Pressing Check me \
        inside one still works for that note.";
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    show(&ws, cx, WIDE);
    all(cx, &["Folders Delu skips", FULL]);
    none(cx, &[SHORT]);
    draw(cx, &ws, (390., 1600.));
    all(cx, &[SHORT]);
    none(cx, &[FULL]);
}

/// Scrolls OpenCode Go's Add key to `at` points down the screen and presses it.
pub(super) fn press_add_key(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    at: f32,
) {
    // its terms box stands before the field until accepted
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.opencode_terms = true, cx)
    });
    draw(cx, ws, size);
    let button = "reader-right-OpenCodeGo";
    let scroll = crate::design::scroll::handle("reader-page");
    let now = cx.debug_bounds(button).expect("Add key").center().y;
    scroll.set_offset(gpui::point(
        gpui::px(0.),
        scroll.offset().y + gpui::px(at) - now,
    ));
    draw(cx, ws, size);
    let b = cx.debug_bounds(button).expect("Add key");
    assert!(b.bottom() < gpui::px(size.1), "on screen: {b:?}");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, ws, size);
    draw(cx, ws, size);
}

/// Add key on the last provider of a phone's page: the field comes up above the on-screen
/// keyboard, so the key being typed is in view; scrolling by hand afterwards is left alone.
#[gpui::test]
fn the_key_field_scrolls_above_the_keyboard(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    let (size, keyboard) = ((390., 844.), 320.);
    show(&ws, cx, size);
    let scroll = crate::design::scroll::handle("reader-page");
    press_add_key(&ws, cx, size, 640.);
    assert!(
        cx.update(|window, cx| window
            .focused(cx)
            .is_some_and(|h| { crate::design::focus::field_bounds_of(&h).is_some() })),
        "Add key puts the keys in its field"
    );
    crate::delu_mobile::set_keyboard(keyboard);
    for _ in 0..4 {
        draw(cx, &ws, size);
    }
    let field = cx.update(|window, cx| {
        window
            .focused(cx)
            .and_then(|h| crate::design::focus::field_bounds_of(&h))
    });
    let moved = scroll.offset();
    scroll.set_offset(gpui::point(gpui::px(0.), moved.y + gpui::px(60.)));
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    let by_hand = scroll.offset().y;
    crate::delu_mobile::set_keyboard(0.);
    let field = field.expect("the key field has the keys");
    assert!(
        field.bottom() <= gpui::px(size.1 - keyboard),
        "above the keyboard: {field:?}"
    );
    assert_eq!(by_hand, moved.y + gpui::px(60.), "no snapping back");
}

/// Enter in the key field of the first provider set up on a phone connects it. The consent sheet
/// alone says what changed: no toast rides over its title, and the key field is let go.
#[gpui::test]
fn enter_in_the_key_field_connects_and_only_the_sheet_speaks(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-0000000000001234"]);
    use crate::delu_settings::Provider;
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    let size = (390., 844.);
    show(&ws, cx, size);
    press_add_key(&ws, cx, size, 400.);
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    cx.simulate_input("sk-test-0000000000001234");
    cx.simulate_keystrokes("enter");
    for _ in 0..4 {
        draw(cx, &ws, size);
    }
    let id = ws.entity_id();
    let open = cx.update(|_, app| crate::delu_consent::is_open(app, id));
    let provider = crate::settings::prefs().reader.provider;
    let toasts = cx.update(|_, app| crate::design::toast::titles(app));
    let typing = cx.update(|window, cx| {
        window
            .focused(cx)
            .and_then(|h| crate::design::focus::field_bounds_of(&h))
    });
    crate::delu_mobile::set_keyboard(0.);
    assert_eq!(
        provider,
        Provider::OpenCodeGo,
        "Enter saved the key and connected"
    );
    assert!(open, "the sheet asks");
    assert_eq!(
        toasts,
        Vec::<String>::new(),
        "nothing over the sheet's title"
    );
    assert_eq!(typing, None, "the key field is let go");
}
