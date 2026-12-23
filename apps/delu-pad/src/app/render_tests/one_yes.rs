//! One yes, the 30 MB inside it and the skipped folders.
//! Nothing is sent or fetched: the download stops at its phase and the reads go to a mock.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::ai_page::Device;
use super::{draw, fake_bridge_http, open_files, open_with_note, ready_remote, select_words};
use crate::app::Workspace;
use crate::delu_consent::{Action, Row};
use crate::delu_settings::{Provider, ReaderPrefs, save_test_key};
use crate::delu_sync::link::{self, Link, Wait};
use crate::delu_sync::prefs::{Owed, set_meaning_for_test};
use crate::delu_sync::{EmbedPhase, embed::DownloadProgress};
use crate::settings::Page;

const WIDE: (f32, f32) = (1440., 2400.);

/// Kept long and plain so a finished paragraph is worth a read.
const NOTE: &str = "# Parking\n\nCities keep copying the same parking quota from each other and \
     nobody checks the numbers, so every new cafe opens with more spaces than seats and the \
     rent carries the bill for all of us.\n";

fn settle(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..3 {
        cx.run_until_parked();
        draw(cx, ws, WIDE);
    }
}

/// Opens the note whose path holds `name`: the first entry may be a folder.
fn open_note(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &str) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.meta.rel.ends_with(&format!("{name}.md")))
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, ws, (1360., 900.));
}

/// A provider with a key and no yes yet, on a device that never fetched the files.
fn with_key(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    draw(cx, ws, WIDE);
    ready_remote(ws, cx);
    settle(cx, ws);
}

fn settings(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    settle(cx, ws);
}

fn open_sheet(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    settle(cx, ws);
    assert!(sheet_up(cx, ws), "the sheet is up");
}

fn sheet_up(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> bool {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::is_open(app, id))
}

fn yes(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    settle(cx, ws);
}

fn owed() -> Owed {
    crate::delu_sync::prefs::get().similar_owed
}

/// (a download was asked for, what it waits for).
fn download(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> (bool, Option<Wait>) {
    ws.read_with(cx, |w, _| (w.sync.embed_armed, w.sync.hold))
}

fn has(cx: &mut VisualTestContext, what: &'static str) -> bool {
    cx.debug_bounds(what).is_some()
}

#[track_caller]
fn click(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: &'static str) {
    let b = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    settle(cx, ws);
}

/// The permission goes with the key in use, not with any key.
#[gpui::test]
fn removing_another_providers_key_keeps_the_permission(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["o-test-1", "sk-test-000000000000"]);
    let _device = Device::new(true, true, true);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    yes(cx, &ws);
    let in_use = crate::settings::prefs().reader.provider;
    let other = Provider::OpenAi;
    assert_ne!(in_use, other);
    cx.update(|_, app| save_test_key(app, other, "o-test-1"));
    // The key is removed from its row on the settings page.
    settings(cx, &ws);
    ws.update(cx, |w, cx| w.reader_remove_key(other, cx));
    settle(cx, &ws);
    let p = crate::settings::prefs().reader;
    assert!(p.is_confirmed(), "the yes stands");
    assert_eq!(p.provider, in_use);
    // The key in use: its permission goes with it, and nothing is in use.
    ws.update(cx, |w, cx| w.reader_remove_key(in_use, cx));
    settle(cx, &ws);
    let p = crate::settings::prefs().reader;
    assert!(!p.consent_once);
    assert_eq!(p.provider, Provider::NotConnected);
}

#[gpui::test]
fn the_sheet_names_the_download_and_only_the_yes_starts_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    // Read what the yes saves, not the device's stand-in answer.
    crate::delu_sync::prefs::set_started_for_test(None);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    settings(cx, &ws);
    ws.update(cx, |w, cx| {
        w.similar_need(true, cx);
        w.similar_drive(true, cx);
    });
    settle(cx, &ws);
    assert_eq!(
        download(cx, &ws),
        (false, None),
        "no download before the yes"
    );
    // Even a download marked as the yes's waits for a yes that is really there.
    crate::delu_sync::prefs::set_owed_for_test(Owed::ByYes);
    ws.update(cx, |w, cx| w.similar_drive(true, cx));
    settle(cx, &ws);
    assert_eq!(download(cx, &ws), (false, None));
    crate::delu_sync::prefs::set_owed_for_test(Owed::No);

    open_sheet(cx, &ws);
    for line in [
        "consent-title",
        "consent-writing",
        "consent-passages",
        "consent-limit",
        "consent-download",
        "consent-switch-off",
    ] {
        assert!(has(cx, line), "{line}");
    }
    yes(cx, &ws);
    assert!(!sheet_up(cx, &ws));
    assert_eq!(download(cx, &ws), (true, None), "the yes starts it");
    assert_eq!(owed(), Owed::ByYes);
    assert!(crate::delu_sync::prefs::get().similar_started);
    assert!(crate::settings::prefs().reader.skip_notice_seen);
    // Everything Delu does with AI is on after the one yes.
    let p = crate::settings::prefs();
    assert!(p.reader.questions_enabled && crate::delu_ai_rows::agree_on(&p));
    assert!(crate::delu_ai_rows::comparing_on(&p));
    assert!(ws.read_with(cx, |w, _| w.similar_facts().row().on()));
}

#[gpui::test]
fn files_already_here_are_not_named_or_fetched(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    assert!(has(cx, "consent-writing") && !has(cx, "consent-download"));
    yes(cx, &ws);
    assert_eq!(owed(), Owed::No);
}

#[gpui::test]
fn mobile_data_waits_for_wifi_and_download_now_does_not(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    link::set_for_test(Link::Metered);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    // The same sentence on mobile data.
    assert!(has(cx, "consent-download"));
    yes(cx, &ws);
    assert_eq!(download(cx, &ws), (false, Some(Wait::Wifi)));
    assert_eq!(owed(), Owed::ByYes);
    let line = ws.read_with(cx, |w, _| w.download_line());
    assert_eq!(line, Some(("Waiting for Wi-Fi".to_owned(), false)));
    settings(cx, &ws);
    assert!(has(cx, "Downloads 30 MB when you\u{2019}re on Wi-Fi."));
    click(cx, &ws, "reader-similar-download");
    assert_eq!(download(cx, &ws), (true, None), "a press fetches at once");
    assert_eq!(owed(), Owed::ByPress);
}

#[gpui::test]
fn a_connection_that_comes_back_starts_the_download(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    link::set_for_test(Link::Offline);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    yes(cx, &ws);
    assert_eq!(download(cx, &ws), (false, Some(Wait::Connection)));
    settings(cx, &ws);
    assert!(has(cx, "Waiting for a connection"));
    link::set_for_test(Link::Metered);
    settle(cx, &ws);
    assert_eq!(download(cx, &ws), (false, Some(Wait::Wifi)));
    link::set_for_test(Link::Open);
    settle(cx, &ws);
    assert_eq!(download(cx, &ws), (true, None));
}

#[gpui::test]
fn a_download_that_broke_off_goes_on_by_itself(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    yes(cx, &ws);
    ws.update(cx, |w, cx| {
        w.similar_broke(cx);
        // A save right after does not hammer the server.
        w.similar_drive(false, cx);
    });
    settle(cx, &ws);
    assert_eq!(download(cx, &ws), (false, Some(Wait::Connection)));
    assert_eq!(owed(), Owed::ByYes, "still owed");
    link::set_for_test(Link::Open);
    settle(cx, &ws);
    assert_eq!(download(cx, &ws), (true, None));
}

#[gpui::test]
fn switching_the_row_off_stops_the_download(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    yes(cx, &ws);
    let running = DownloadProgress::new();
    set_meaning_for_test(Some(false));
    ws.update(cx, |w, cx| {
        w.sync.download = Some(running.clone());
        w.sync.embed = EmbedPhase::Downloading;
        w.set_similar_row(false, cx);
    });
    settle(cx, &ws);
    assert!(running.cancelled());
    assert_eq!(owed(), Owed::No);
    assert_eq!(download(cx, &ws), (false, None));
    assert_eq!(
        ws.read_with(cx, |w, _| w.sync.embed.clone()),
        EmbedPhase::Off
    );
}

/// What a person switched off stays off through a new provider, a new key, Forget and a
/// second yes; with similar notes off the sheet names no download and nothing is fetched.
#[gpui::test]
fn off_stays_off(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000", "sk-test-111111111111"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    yes(cx, &ws);
    set_meaning_for_test(Some(false));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.questions_enabled = false;
                crate::delu_ai_rows::set_agree(p, false);
            },
            cx,
        );
        w.set_similar_row(false, cx);
    });
    settle(cx, &ws);
    let off = |cx: &mut VisualTestContext, ws: &Entity<Workspace>, when: &str| {
        let p = crate::settings::prefs();
        assert!(!p.reader.questions_enabled, "{when}: questions");
        assert!(!p.reader.tensions_row, "{when}: agree");
        assert!(
            !crate::delu_sync::prefs::get().meaning_search,
            "{when}: similar"
        );
        assert_eq!(owed(), Owed::No, "{when}");
        assert_eq!(download(cx, ws), (false, None), "{when}");
    };
    // A new provider and a new key.
    cx.update(|_, app| save_test_key(app, Provider::OpenAi, "sk-test-111111111111"));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::OpenAi, cx);
    });
    settle(cx, &ws);
    off(cx, &ws, "new provider");
    // Forget, then a second yes.
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.forget(), cx));
    settle(cx, &ws);
    off(cx, &ws, "forgotten");
    open_sheet(cx, &ws);
    assert!(
        !has(cx, "consent-download"),
        "switched off: no download line"
    );
    yes(cx, &ws);
    off(cx, &ws, "second yes");
}

#[gpui::test]
fn not_now_keeps_the_switches_off_and_a_switch_asks_again(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    // The files are here, so the agree row has similar notes to work with.
    let _device = Device::new(true, true, true);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    super::read_the_sheet();
    click(cx, &ws, "consent-not-now");
    assert!(!sheet_up(cx, &ws));
    assert!(crate::settings::prefs().reader.consent_declined);
    assert_eq!(download(cx, &ws), (false, None));
    assert_eq!(owed(), Owed::No);
    ws.update(cx, |w, cx| {
        assert!(!crate::delu_consent::request_auto(Action::AutoRead, cx));
        w.set_pref(|p| p.reader.questions_enabled = false, cx);
    });
    settle(cx, &ws);
    assert!(!sheet_up(cx, &ws), "it does not come back by itself");

    for (switch, row) in [("reader-ask", Row::Ask), ("reader-agree", Row::Agree)] {
        settings(cx, &ws);
        click(cx, &ws, switch);
        assert!(sheet_up(cx, &ws), "{switch} asks");
        let id = ws.entity_id();
        let pending = cx.update(|_, app| crate::delu_consent::pending(app, id));
        assert_eq!(pending, Some(Action::TurnOn(row)));
        assert!(!crate::settings::prefs().reader.is_confirmed());
        if row == Row::Ask {
            super::read_the_sheet();
            click(cx, &ws, "consent-not-now");
        }
    }
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.tensions_row = false, cx)
    });
    yes(cx, &ws);
    assert!(crate::delu_ai_rows::agree_on(&crate::settings::prefs()));
}

/// A Return pressed where the key was typed must never be the yes.
#[gpui::test]
fn return_alone_cannot_say_yes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let _device = Device::new(true, false, false);
    let (ws, cx) = open_with_note(cx);
    with_key(cx, &ws);
    open_sheet(cx, &ws);
    for _ in 0..3 {
        cx.simulate_keystrokes("enter");
        settle(cx, &ws);
        assert!(sheet_up(cx, &ws));
        assert!(!crate::settings::prefs().reader.consent_once);
    }
    // On the button, after a Tab to it, Return is the button's own, once the sheet has stood.
    super::read_the_sheet();
    cx.simulate_keystrokes("tab");
    cx.simulate_keystrokes("enter");
    // A button clicks on the key's release, which `simulate_keystrokes` does not send.
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        let keystroke = gpui::Keystroke::parse("enter").expect("a key");
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    settle(cx, &ws);
    assert!(crate::settings::prefs().reader.consent_once);
}

#[test]
fn a_yes_for_a_model_here_does_not_cover_a_provider_on_the_internet() {
    let mut p = ReaderPrefs {
        provider: Provider::OnThisComputer,
        ..ReaderPrefs::default()
    };
    p.confirm();
    assert!(p.is_confirmed());
    p.provider = Provider::OpenAi;
    assert!(!p.is_confirmed(), "the local sheet said nothing is sent");
    p.confirm();
    assert!(p.is_confirmed());
    p.provider = Provider::OnThisComputer;
    assert!(p.is_confirmed());
    p.provider = Provider::OpenAi;
    assert!(p.is_confirmed());
}

/// Types a paragraph into a note in Journal with the folder skipped or not. Returns the reads
/// made while typing, then makes one by hand when the folder is skipped.
#[cfg(not(target_family = "wasm"))]
fn typed_in_journal(cx: &mut TestAppContext, skipped: bool) -> usize {
    let (ws, cx) = open_files(cx, &[("Journal/Day".to_owned(), NOTE.to_owned())]);
    open_note(cx, &ws, "Day");
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.skip_notice_seen = true;
                p.graph.ignore_folders = vec!["Journal".to_owned()];
                if !skipped {
                    p.graph.ignore_folders.clear();
                }
            },
            cx,
        );
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    cx.simulate_keystrokes("enter");
    let pump = |cx: &mut VisualTestContext| {
        for _ in 0..20 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
        }
    };
    pump(cx);
    let typing = mock.calls();
    if skipped {
        ws.update(cx, |w, cx| w.reader_check_me(cx));
        pump(cx);
        assert!(mock.calls() > typing, "Check me reads it");
    }
    crate::delu_reader::env::set_power_for_test(None);
    typing
}

/// A note in a skipped folder is not read while it is typed in; Check me reads it by hand.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_skipped_folder_is_read_only_by_hand(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    assert_eq!(typed_in_journal(cx, true), 0);
}

/// The same typing with nothing skipped is read, so the skip is what stops it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_same_note_is_read_when_nothing_is_skipped(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    assert_eq!(typed_in_journal(cx, false), 1);
}

/// Said once, to someone who already uses Delu and has notes in a skipped folder.
#[gpui::test]
fn the_skip_is_told_once_and_kept(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    the_skip_is_told(cx, true);
}

#[gpui::test]
fn let_delu_read_takes_the_folder_off_the_list(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    the_skip_is_told(cx, false);
}

/// At 390 the line and both buttons stay on screen, the buttons big enough to tap.
#[gpui::test]
fn the_skip_line_fits_a_phone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let note = |name: &str| (name.to_owned(), NOTE.to_owned());
    let (ws, cx) = open_files(cx, &[note("Parking"), note("Journal/Day")]);
    open_note(cx, &ws, "Parking");
    ready_remote(&ws, cx);
    cx.update(|_, app| crate::delu_mobile::set_touch_for_test(app, true));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.graph.ignore_folders = vec!["Journal".to_owned()];
                p.reader.consent_once = true;
                p.reader.skip_notice_seen = false;
            },
            cx,
        );
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let strip = cx.debug_bounds("skip-notice").expect("the line");
    let ok = cx.debug_bounds("skip-notice-keep").expect("OK");
    let read = cx
        .debug_bounds("skip-notice-read")
        .expect("Let Delu read it");
    for b in [strip, ok, read] {
        assert!(
            b.left() >= gpui::px(0.) && b.right() <= gpui::px(390.),
            "{b:?}"
        );
    }
    assert!(ok.size.height >= gpui::px(32.) && read.size.height >= gpui::px(32.));
    assert_eq!(ok.top(), read.top(), "the two buttons share a row");
    assert!(ok.right() <= read.left());
    cx.update(|_, app| crate::delu_mobile::set_touch_for_test(app, false));
}

fn the_skip_is_told(cx: &mut TestAppContext, keep: bool) {
    let note = |name: &str| (name.to_owned(), NOTE.to_owned());
    {
        let (ws, cx) = open_files(cx, &[note("Parking"), note("Journal/Day")]);
        open_note(cx, &ws, "Parking");
        ready_remote(&ws, cx);
        let set = |cx: &mut VisualTestContext, f: fn(&mut crate::settings::Preferences)| {
            ws.update(cx, |w, cx| {
                w.set_pref(f, cx);
                cx.notify();
            });
            draw(cx, &ws, (1360., 900.));
            draw(cx, &ws, (1360., 900.));
        };
        set(cx, |p| {
            p.graph.ignore_folders = vec!["Journal".to_owned()];
            p.reader.skip_notice_seen = false;
        });
        assert!(!has(cx, "skip-notice"), "no yes yet: the sheet will say it");
        set(cx, |p| p.reader.consent_once = true);
        assert!(has(cx, "skip-notice"));
        set(cx, |p| p.reader.questions_enabled = false);
        assert!(!has(cx, "skip-notice"), "nothing reads anyway");
        set(cx, |p| {
            p.reader.questions_enabled = true;
            p.graph.ignore_folders = vec!["Archive".to_owned()];
        });
        assert!(!has(cx, "skip-notice"), "no note is skipped");
        set(cx, |p| p.graph.ignore_folders = vec!["Journal".to_owned()]);
        let button = if keep {
            "skip-notice-keep"
        } else {
            "skip-notice-read"
        };
        let b = cx.debug_bounds(button).expect(button);
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1360., 900.));
        draw(cx, &ws, (1360., 900.));
        let p = crate::settings::prefs();
        assert!(p.reader.skip_notice_seen);
        assert_eq!(p.graph.ignore_folders.is_empty(), !keep);
        assert!(!has(cx, "skip-notice"));
        set(cx, |p| p.graph.ignore_folders = vec!["Journal".to_owned()]);
        assert!(!has(cx, "skip-notice"), "never twice");
    }
}
