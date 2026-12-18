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

use super::*;
use crate::build_compat::{BUILDS, FIXTURE_KEY, Keychain, migrating};
use crate::delu_settings::{Provider, ReaderUi, key_hint_for, shown_key_text};
use delu_native::{AI_KEYS_LEGACY_SERVICE, AI_KEYS_SERVICE};

#[gpui::test]
fn an_update_over_each_build_reads_no_key_until_a_request(cx: &mut TestAppContext) {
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
            w.gs_open_at(0, true, cx);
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
