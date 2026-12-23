//! An update over each shipped build, with its key in the keychain: a start, the Getting started tour and
//! Settings › Delu AI read no key (test audit, 18 Dec 2026, proposal 7; the fix is "Delupad opens the keychain
//! only when it needs a key", `key_state.rs`). The store is the fake keychain of `build_compat.rs`, loaded from
//! the build's `keychain.json`, behind the same migrating store the app opens and the app's own session cache; it
//! counts every read that reaches it. The preferences are the build's own file, read by the window's start.
//!
//! The one test of this rule that sits on a made-up memory store is
//! `getting_started::start_tour_and_settings_read_no_key_and_a_request_reads_it_once`; this one is the
//! same rule on what each build really left (the legacy service for beta 1 and 2, the current one after).
//!
//! `cargo test -p delu-pad --bin delu-pad render_tests::build_keychains`

use super::ai::pump_clock;
use super::key_on_record::{NOT_CONNECTED, ReadsItsKey, settings_page_of, toasts, type_a_sentence};
use super::*;
use crate::build_compat::{BUILDS, Build, FIXTURE_KEY, Keychain, migrating};
use crate::delu_reader::provider::KeySource;
use crate::delu_settings::{Provider, ReaderUi, in_use_provider, key_hint_for, shown_key_text};
use delu_native::{AI_KEYS_LEGACY_SERVICE, AI_KEYS_SERVICE};

#[gpui::test]
fn an_update_over_each_build_reads_no_key_until_a_request(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "fake-fixture-example-access",
        "sk-ant-fake-fixture-example-0000",
        "sk-fake-fixture-example-0000",
        "sk-fake-fixture-left-behind-by-beta-2-0000",
    ]);
    for build in &BUILDS {
        let kc = Keychain::of(build);
        let on_disk = build.preferences;
        let files = [(
            "Parking".to_owned(),
            "# Parking\n\nCities copy a quota.\n".to_owned(),
        )];
        // the build's preferences file and keychain are in place when the new build starts
        let (ws, cx) = open_files_prepared(cx, &files, true, |app| {
            std::fs::write(
                crate::store::Store::settings_dir().join("preferences.json"),
                on_disk,
            )
            .expect("the preferences file is written");
            crate::delu_settings::use_secret_store_for_test(
                app,
                std::sync::Arc::new(migrating(&kc)),
            );
            // the first load of a launch, as `main` runs it; the window loads again after
            crate::settings::launch_for_test();
        });
        draw(cx, &ws, (1360., 900.));
        // what the record says after the start: the provider, and a key's hint when the build saved one
        let reader = crate::settings::prefs().reader;
        let why = |what: &str| format!("{}: {what}", build.name);
        assert_eq!(
            reader.provider,
            Provider::Anthropic,
            "{}",
            why("the provider")
        );
        let hinted = build.name != "beta-1";
        assert_eq!(
            reader.key_saved(Provider::Anthropic),
            hinted,
            "{}",
            why("the record of the saved key (beta 1 kept none)")
        );
        if hinted {
            assert_eq!(
                shown_key_text(true, reader.key_hint(Provider::Anthropic)),
                Some(key_hint_for(FIXTURE_KEY)),
                "{}",
                why("the hint is shown from the record")
            );
        }
        // the whole Getting started tour, then Settings › Delu AI with its rows
        ws.update(cx, |w, cx| {
            w.set_pref(|p| p.getting_started_seen = false, cx);
            w.gs_open_at(1, true, cx);
        });
        draw(cx, &ws, (1360., 900.));
        for _ in 0..4 {
            ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
            draw(cx, &ws, (1360., 900.));
        }
        ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
        draw(cx, &ws, (1360., 900.));
        ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
        draw(cx, &ws, (1280., 1200.));
        assert!(
            cx.update(|_, app| app.has_global::<ReaderUi>()),
            "{}",
            why("the Delu AI page was drawn")
        );
        assert_eq!(
            kc.reads(),
            0,
            "{}",
            why("start, the tour and Settings read the keychain")
        );
        // the first request reads the key once: the legacy service is asked only when the current one lacks it
        if !hinted {
            continue;
        }
        let (secrets, choice) = cx.update(|_, app| {
            (
                crate::delu_settings::secrets(app),
                crate::delu_settings::reader_choice(app),
            )
        });
        assert!(choice.keyed, "{}", why("the choice is keyed"));
        let source = crate::delu_reader::provider::KeySource::for_choice(&secrets, &choice);
        for _ in 0..3 {
            let got = futures::executor::block_on(source.key()).expect("the store answers");
            assert_eq!(
                got.map(|k| k.expose().to_owned()).as_deref(),
                Some(FIXTURE_KEY),
                "{}",
                why("the saved key is read")
            );
        }
        let legacy = usize::from(build.name != "beta-3" && build.name != "beta-4");
        assert_eq!(
            kc.reads_of(AI_KEYS_SERVICE),
            if legacy == 1 { 3 } else { 1 },
            "{}",
            why(
                "the current service: the read; for a key it lacked also the re-check under the move lock and the read-back"
            )
        );
        assert_eq!(
            kc.reads_of(AI_KEYS_LEGACY_SERVICE),
            legacy,
            "{}",
            why("the legacy service is asked only for a key it still holds")
        );
        assert!(
            kc.item(AI_KEYS_SERVICE, "reader.anthropic").is_some(),
            "{}",
            why("the key is under the current service afterwards")
        );
    }
}

/// What the test Mac had on 18 Dec 2026 (`tests/fixtures/updates/beta-3-key-never-used`): the file
/// `0.2.0-beta.3+20261218T0218Z` left after an OpenAI key was saved and its check never finished. The
/// reader record has provider `not_connected`, a hint for `reader.openai`, and no consent answer.
const KEY_NEVER_USED: Build = Build {
    name: "beta-3, a key saved and never in use",
    version: "0.2.0-beta.3",
    preferences: include_str!(
        "../../../tests/fixtures/updates/beta-3-key-never-used/preferences.json"
    ),
    keychain: include_str!("../../../tests/fixtures/updates/beta-3-key-never-used/keychain.json"),
};

/// The app started over `build`'s files the way a real start does, then Settings › Delu AI and Check
/// me, whatever the file says: the provider in use is the one the record sets up, the heading and the row
/// agree, the start, the tour and Settings read no key, and a press shows the consent step when no one
/// consented yet (never the set-up line), then reads the key once and sends.
///
/// `expected` is the provider the record leaves in use (a file whose build kept no record of its key has
/// none: only a read of the keychain could say, and a start reads none).
fn start_over_and_check_me(
    cx: &mut TestAppContext,
    build: &Build,
    expected: Option<Provider>,
    consent_given: bool,
) {
    let kc = Keychain::of(build);
    let why = |what: &str| format!("{}: {what}", build.name);
    let on_disk = build.preferences;
    let files = [(
        "Parking".to_owned(),
        "# Parking\n\nCities copy a quota.\n".to_owned(),
    )];
    let after_main_load = std::cell::Cell::new(None);
    let (ws, cx) = open_files_prepared(cx, &files, true, |app| {
        std::fs::write(
            crate::store::Store::settings_dir().join("preferences.json"),
            on_disk,
        )
        .expect("the preferences file is written");
        crate::delu_settings::use_secret_store_for_test(app, std::sync::Arc::new(migrating(&kc)));
        // the first load of a launch, as `main` runs it; the window loads again after
        crate::settings::launch_for_test();
        after_main_load.set(Some(in_use_provider(&crate::settings::prefs().reader)));
    });
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1280., 900.));
    assert_eq!(
        after_main_load.get(),
        Some(expected),
        "{}",
        why("in use after the first load of the launch")
    );
    let reader = crate::settings::prefs().reader;
    assert_eq!(
        in_use_provider(&reader),
        expected,
        "{}",
        why("in use once the window has loaded the preferences again")
    );
    // Settings › Delu AI: the heading and the row of the provider in use say the same
    let shown = expected.unwrap_or(reader.provider);
    let page = settings_page_of(&ws, cx, shown);
    assert_eq!(
        page.heading_not_connected,
        expected.is_none(),
        "{}",
        why("the heading")
    );
    assert_eq!(page.row_in_use, expected.is_some(), "{}", why("the row"));
    assert_eq!(kc.reads(), 0, "{}", why("start and Settings read no key"));
    let Some(provider) = expected else { return };
    assert!(
        cx.debug_bounds(NOT_CONNECTED).is_none(),
        "{}",
        why("no heading that says nothing is connected")
    );
    // back to the note: the window's own client for the record, over a fake that reads the key
    ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
    draw(cx, &ws, (1280., 900.));
    let (refusal, held) = ws.update(cx, |w, cx| {
        w.reader.choice = None;
        w.reader_sync_client(cx);
        (w.reader.refusal.clone(), w.reader.consent_held)
    });
    assert_eq!(
        refusal,
        None,
        "{}",
        why("the client builds from the record")
    );
    assert_eq!(held, !consent_given, "{}", why("the hold is the consent's"));
    let (secrets, choice) = cx.update(|_, app| {
        (
            crate::delu_settings::secrets(app),
            crate::delu_settings::reader_choice(app),
        )
    });
    let mock = std::sync::Arc::new(delu_ai::MockLlm::new());
    let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> =
        std::sync::Arc::new(ReadsItsKey {
            source: KeySource::for_choice(&secrets, &choice),
            mock: mock.clone(),
        });
    let client =
        crate::delu_egress::Egress::with_fake_llm_http(shared, delu_ports::ReplayHttp::new(), held);
    let built = crate::delu_egress::Built {
        hold: client.test_hold(),
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: provider.kind().expect("a remote provider has a kind"),
            model: choice.model.clone(),
        },
        test_double: false,
        refusal: None,
    };
    ws.update(cx, |w, cx| {
        if let Some(bridge) = w.reader.bridge.as_mut() {
            bridge.set_client(&built);
        }
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(built.hold.clone());
    });
    // only a press reads
    ws.update(cx, |_, cx| {
        crate::settings::set_prefs_for_test({
            let mut p = crate::settings::prefs();
            p.reader.cadence = crate::delu_settings::Cadence::OnAsk;
            p
        });
        cx.notify();
    });
    type_a_sentence(cx);
    assert_eq!(kc.reads(), 0, "{}", why("typing reads no key"));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert!(
        !toasts(cx).iter().any(|t| t.contains("Set up an AI")),
        "{}",
        why(&format!("a press says to set up an AI: {:?}", toasts(cx)))
    );
    if consent_given {
        // AI is on: the press reads the key and sends
    } else {
        assert!(
            consent_open(&ws, cx),
            "{}",
            why("the press shows the consent step")
        );
        assert_eq!(
            mock.calls(),
            0,
            "{}",
            why("nothing is sent before the answer")
        );
        assert_eq!(
            kc.reads(),
            0,
            "{}",
            why("nothing is read before the answer")
        );
        ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
        pump_clock(cx, 30);
    }
    let legacy = kc.reads_of(AI_KEYS_LEGACY_SERVICE) > 0;
    assert_eq!(
        kc.reads_of(AI_KEYS_SERVICE),
        if legacy { 3 } else { 1 },
        "{}",
        why(
            "the press reads the key once (a key moved off the legacy service is read again under the lock and after)"
        )
    );
    assert!(mock.calls() > 0, "{}", why("and the request goes out"));
}

/// The 18 Dec miss, from the real file: the old beta saved a key and never put it in use, and the
/// update must still have it in use at once, with the heading and the row agreeing and no read until
/// a press; the press shows Turn on Delu (nothing was ever consented to), never the set-up line.
#[gpui::test]
fn an_update_over_a_key_saved_and_never_used_puts_it_in_use(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "fake-fixture-example-access",
        "sk-ant-fake-fixture-example-0000",
        "sk-fake-fixture-example-0000",
        "sk-fake-fixture-left-behind-by-beta-2-0000",
    ]);
    start_over_and_check_me(cx, &KEY_NEVER_USED, Some(Provider::OpenAi), false);
}

/// The same rules over what each earlier build left: where its file says a provider is chosen and
/// its key is on record, that provider is in use and a press works; a build that kept no record of
/// its key (beta 1) has none in use, since only a read could say.
#[gpui::test]
fn every_builds_update_has_its_provider_in_use_and_check_me_works(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "fake-fixture-example-access",
        "sk-ant-fake-fixture-example-0000",
        "sk-fake-fixture-example-0000",
        "sk-fake-fixture-left-behind-by-beta-2-0000",
    ]);
    for build in &BUILDS {
        let hinted = build.name != "beta-1";
        let record: serde_json::Value =
            serde_json::from_str(build.preferences).expect("the preferences are JSON");
        let given = record["reader"]["consent_once"].as_bool().unwrap_or(false);
        start_over_and_check_me(cx, build, hinted.then_some(Provider::Anthropic), given);
    }
}
