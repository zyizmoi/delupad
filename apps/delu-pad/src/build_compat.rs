//! What each shipped build left on a person's computer, opened by this build (test audit, 18 Dec 2026,
//! proposal 7: "the 18 Dec miss: no test met a key saved by another build").
//!
//! `tests/fixtures/builds/<build>/` holds the saved shape of every beta build: its `preferences.json`,
//! the keychain items it wrote (service, account, the attributes Delupad sets, a made-up value, never a
//! real secret) and a small library with its sidecars. `README.md` there says where each shape came from
//! and what is still to add. The tests open each one with a fake keychain (an in-memory map of
//! (service, account) items that counts every read), as this build would on an upgrade:
//!
//! - the preferences load, keep the person's choices and are not rewritten again once current;
//! - a key saved by an earlier build is read, moved to the current service, and asked for once;
//! - (a start, the tour and Settings read no key: `render_tests/build_keychains.rs`, in a real window);
//! - every service any build wrote is one "Remove Delupad's data" clears;
//! - a bump of `PREFS_SCHEMA` or `store::FORMAT` fails here until a build fixture for the bump exists.
//!
//! The libraries are opened in `render_tests/build_libraries.rs`, through a real window.
//!
//! `cargo test -p delu-pad --bin delu-pad build_compat`

use crate::delu_settings::{Cached, Provider, key_hint_for, resolve_key, shown_key_text};
use delu_native::{AI_KEYS_LEGACY_SERVICE, AI_KEYS_SERVICE, MigratingSecretStore};
use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// A shipped build and the files it left. The version is the `seen_version` its preferences carry.
pub(crate) struct Build {
    pub(crate) name: &'static str,
    pub(crate) version: &'static str,
    pub(crate) preferences: &'static str,
    pub(crate) keychain: &'static str,
}

/// Oldest first. The next build adds its row (and its directory) here: see the README beside the fixtures.
pub(crate) const BUILDS: [Build; 4] = [
    Build {
        name: "beta-1",
        version: "0.2.0-beta.1",
        preferences: include_str!("../tests/fixtures/builds/beta-1/preferences.json"),
        keychain: include_str!("../tests/fixtures/builds/beta-1/keychain.json"),
    },
    Build {
        name: "beta-2",
        version: "0.2.0-beta.2",
        preferences: include_str!("../tests/fixtures/builds/beta-2/preferences.json"),
        keychain: include_str!("../tests/fixtures/builds/beta-2/keychain.json"),
    },
    Build {
        name: "beta-3",
        version: "0.2.0-beta.3",
        preferences: include_str!("../tests/fixtures/builds/beta-3/preferences.json"),
        keychain: include_str!("../tests/fixtures/builds/beta-3/keychain.json"),
    },
    // The first build with the record of saved keys (`key_state.rs`): its number is a guess until it ships.
    Build {
        name: "beta-4",
        version: "0.2.0-beta.4",
        preferences: include_str!("../tests/fixtures/builds/beta-4/preferences.json"),
        keychain: include_str!("../tests/fixtures/builds/beta-4/keychain.json"),
    },
];

/// The made-up key every fixture saves for Anthropic.
pub(crate) const FIXTURE_KEY: &str = "sk-ant-fake-fixture-example-0000";

/// An item of the fake keychain: the value and the attributes the store keeps with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) secret: String,
    pub(crate) attributes: BTreeMap<String, String>,
}

#[derive(Default)]
pub(crate) struct State {
    items: BTreeMap<(String, String), Item>,
    /// Every read, (service, account), in order.
    reads: Vec<(String, String)>,
}

/// An in-memory OS keychain: items by (service, account), a log of every read. Clones share it.
#[derive(Clone, Default)]
pub(crate) struct Keychain(Arc<Mutex<State>>);

/// One service of the fake keychain, as the app's store sees it.
pub(crate) struct Service {
    keychain: Keychain,
    name: String,
}

impl Keychain {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().expect("the fake keychain lock")
    }

    /// The items a build's `keychain.json` lists, with the attributes it records.
    pub(crate) fn of(build: &Build) -> Self {
        let json: serde_json::Value =
            serde_json::from_str(build.keychain).expect("the fixture is JSON");
        let kc = Self::default();
        for item in json["items"].as_array().expect("items") {
            let text = |k: &str| item[k].as_str().expect(k).to_owned();
            let attributes: BTreeMap<String, String> = item["attributes"]
                .as_object()
                .expect("attributes")
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().expect("an attribute").to_owned()))
                .collect();
            kc.state().items.insert(
                (text("service"), text("account")),
                Item {
                    secret: text("secret"),
                    attributes,
                },
            );
        }
        kc
    }

    pub(crate) fn service(&self, name: &str) -> Service {
        Service {
            keychain: self.clone(),
            name: name.to_owned(),
        }
    }

    pub(crate) fn item(&self, service: &str, account: &str) -> Option<Item> {
        self.state()
            .items
            .get(&(service.to_owned(), account.to_owned()))
            .cloned()
    }

    pub(crate) fn reads(&self) -> usize {
        self.state().reads.len()
    }

    pub(crate) fn reads_of(&self, service: &str) -> usize {
        self.state()
            .reads
            .iter()
            .filter(|(s, _)| s == service)
            .count()
    }

    fn services(&self) -> BTreeSet<String> {
        self.state().items.keys().map(|(s, _)| s.clone()).collect()
    }
}

impl SecretStore for Service {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        let mut state = self.keychain.state();
        state.reads.push((self.name.clone(), key.to_owned()));
        let found = state
            .items
            .get(&(self.name.clone(), key.to_owned()))
            .map(|i| SecretValue::new(i.secret.clone()));
        Box::pin(std::future::ready(Ok(found)))
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        // what the real store keeps: the service and the account, as the keyring crate names them
        let attributes = BTreeMap::from([
            ("service".to_owned(), self.name.clone()),
            ("username".to_owned(), key.to_owned()),
        ]);
        self.keychain.state().items.insert(
            (self.name.clone(), key.to_owned()),
            Item {
                secret: value.expose().to_owned(),
                attributes,
            },
        );
        Box::pin(std::future::ready(Ok(())))
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.keychain
            .state()
            .items
            .remove(&(self.name.clone(), key.to_owned()));
        Box::pin(std::future::ready(Ok(())))
    }
}

/// The app's keychain store as this build opens it: the current service, the legacy one migrated on first
/// read, and the per-name memory in front of both.
/// The store the app's `Secrets` sits over (it adds its own session cache): the current service and the
/// legacy one migrated on first read.
pub(crate) fn migrating(kc: &Keychain) -> MigratingSecretStore<Service, Service> {
    MigratingSecretStore::new(
        kc.service(AI_KEYS_SERVICE),
        Some(kc.service(AI_KEYS_LEGACY_SERVICE)),
    )
}

fn app_store(kc: &Keychain) -> Cached<MigratingSecretStore<Service, Service>> {
    Cached::new(MigratingSecretStore::new(
        kc.service(AI_KEYS_SERVICE),
        Some(kc.service(AI_KEYS_LEGACY_SERVICE)),
    ))
}

/// A fixture is a record of what a build wrote, never a secret: every value says so, and every item's
/// attributes name its own service and account.
#[test]
fn no_fixture_holds_a_real_secret_and_every_item_names_itself() {
    for b in &BUILDS {
        let kc = Keychain::of(b);
        let state = kc.state();
        assert!(!state.items.is_empty(), "{}: no items", b.name);
        for ((service, account), item) in &state.items {
            assert!(
                item.secret.to_lowercase().contains("fixture"),
                "{}: {service}/{account} is not marked as a fixture value",
                b.name
            );
            assert_eq!(
                item.attributes,
                BTreeMap::from([
                    ("service".to_owned(), service.clone()),
                    ("username".to_owned(), account.clone()),
                ]),
                "{}: the attributes of {service}/{account}",
                b.name
            );
        }
    }
}

/// A key saved by an earlier build, read by this one: found, moved to the current service with the
/// attributes the app sets, taken out of the legacy service, and asked for once.
#[test]
fn a_key_saved_by_an_earlier_build_is_read_moved_and_asked_for_once() {
    let _leaks = crate::leak_check::watch(&[FIXTURE_KEY]);
    for b in &BUILDS {
        let kc = Keychain::of(b);
        let had_legacy = kc
            .item(AI_KEYS_LEGACY_SERVICE, "reader.anthropic")
            .is_some();
        let store = app_store(&kc);
        let key = resolve_key(&store, Provider::Anthropic)
            .unwrap_or_else(|| panic!("{}: the saved key is not found", b.name));
        assert_eq!(key.expose(), FIXTURE_KEY, "{}", b.name);
        let moved = kc
            .item(AI_KEYS_SERVICE, "reader.anthropic")
            .unwrap_or_else(|| panic!("{}: the key is not under the current service", b.name));
        assert_eq!(moved.secret, FIXTURE_KEY, "{}", b.name);
        assert_eq!(
            moved.attributes,
            BTreeMap::from([
                ("service".to_owned(), AI_KEYS_SERVICE.to_owned()),
                ("username".to_owned(), "reader.anthropic".to_owned()),
            ]),
            "{}: the moved item's attributes",
            b.name
        );
        assert!(
            kc.item(AI_KEYS_LEGACY_SERVICE, "reader.anthropic")
                .is_none(),
            "{}: the legacy copy is left behind",
            b.name
        );
        // beta.1 and beta.2 saved under the legacy service: one ask there; beta.3's key is already home
        assert_eq!(
            kc.reads_of(AI_KEYS_LEGACY_SERVICE),
            usize::from(had_legacy),
            "{}: legacy reads",
            b.name
        );
        let reads = kc.reads();
        for _ in 0..5 {
            assert!(resolve_key(&store, Provider::Anthropic).is_some());
        }
        assert_eq!(
            kc.reads(),
            reads,
            "{}: the key is read once, then remembered",
            b.name
        );
    }
}

/// A key still under the legacy service in the newest build's keychain (left there by beta.2) migrates on
/// its first read; a name nobody saved asks the legacy service once and then not again.
#[test]
fn a_key_left_under_the_legacy_service_migrates_and_a_missing_one_is_asked_once() {
    let beta3 = &BUILDS[2];
    let kc = Keychain::of(beta3);
    assert!(kc.item(AI_KEYS_LEGACY_SERVICE, "reader.openai").is_some());
    let store = app_store(&kc);
    let key = resolve_key(&store, Provider::OpenAi).expect("the OpenAI key beta.2 left");
    assert!(key.expose().contains("fixture"));
    assert!(kc.item(AI_KEYS_LEGACY_SERVICE, "reader.openai").is_none());
    assert!(kc.item(AI_KEYS_SERVICE, "reader.openai").is_some());
    // nothing was saved for Google: one ask of each service, none after
    assert!(resolve_key(&store, Provider::Google).is_none());
    let reads = kc.reads();
    for _ in 0..3 {
        assert!(resolve_key(&store, Provider::Google).is_none());
    }
    assert_eq!(kc.reads(), reads, "a missing key is asked for once");
}

/// A key saved by another build in the other service (an upgrade, a downgrade and an upgrade again): the
/// current entry wins, and the legacy service is not asked or touched.
#[test]
fn the_key_in_the_current_service_wins_over_one_another_build_left() {
    let _leaks = crate::leak_check::watch(&[FIXTURE_KEY, "sk-ant-fake-fixture-older-build-0000"]);
    let kc = Keychain::of(&BUILDS[2]);
    kc.service(AI_KEYS_LEGACY_SERVICE)
        .set_for_test("reader.anthropic", "sk-ant-fake-fixture-older-build-0000");
    let store = app_store(&kc);
    let key = resolve_key(&store, Provider::Anthropic).expect("a key");
    assert_eq!(key.expose(), FIXTURE_KEY, "the current entry wins");
    assert_eq!(kc.reads_of(AI_KEYS_LEGACY_SERVICE), 0, "legacy not asked");
    assert_eq!(
        kc.item(AI_KEYS_LEGACY_SERVICE, "reader.anthropic")
            .map(|i| i.secret),
        Some("sk-ant-fake-fixture-older-build-0000".to_owned()),
        "and left as it was"
    );
}

impl Service {
    fn set_for_test(&self, key: &str, value: &str) {
        let _ = crate::delu_reader::bridge::drive(self.set(key, SecretValue::new(value)));
    }
}

/// "Remove Delupad's data" clears every service any shipped build wrote.
#[test]
fn remove_my_data_covers_every_service_a_build_wrote() {
    let mut written = BTreeSet::new();
    for b in &BUILDS {
        written.extend(Keychain::of(b).services());
    }
    for service in &written {
        assert!(
            crate::remove_data::CREDENTIAL_SERVICES.contains(&service.as_str()),
            "{service} holds items a shipped build wrote, and the removal does not clear it"
        );
    }
}

/// The preferences each build saved open in this one: the choices survive, a hint saved with a key
/// reads as before (a key saved before hints shows "Saved key"), and a file that is current is not
/// written again.
#[gpui::test]
fn every_builds_preferences_open_and_keep_their_choices(cx: &mut gpui::TestAppContext) {
    let current = crate::settings::Preferences::default().prefs_schema;
    for b in &BUILDS {
        crate::test_state::fresh(cx);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        std::fs::write(&file, b.preferences).expect("the preferences fixture");
        crate::settings::load();
        let p = crate::settings::prefs();
        let why = |what: &str| format!("{}: {what}", b.name);
        assert_eq!(
            p.prefs_schema,
            current,
            "{}",
            why("brought to the current schema")
        );
        assert_eq!(
            p.seen_version,
            b.version,
            "{}",
            why("the build that last opened it")
        );
        // the record of who is signed in with ChatGPT came with the first build that keeps one
        assert_eq!(
            p.reader.chatgpt_signin.as_ref().map(|s| s.account.as_str()),
            (b.name == "beta-4").then_some("fixture@example.com"),
            "{}",
            why("the ChatGPT sign-in record")
        );
        assert_eq!(p.theme, "craft", "{}", why("the theme"));
        assert_eq!(p.appearance, "dark", "{}", why("the look"));
        assert_eq!(p.motion, "low", "{}", why("the motion level"));
        assert!(
            p.paragraph_focus && p.typewriter,
            "{}",
            why("the writing options")
        );
        assert!(
            p.getting_started_seen,
            "{}",
            why("the first run is not offered again")
        );
        assert_eq!(
            p.reader.provider,
            Provider::Anthropic,
            "{}",
            why("the provider")
        );
        assert_eq!(p.reader.model, "claude-haiku-4-5", "{}", why("the model"));
        assert!(
            p.reader.consent_once,
            "{}",
            why("the answer to the consent question")
        );
        // the key's face: the hint it was saved with, or "Saved key" when the build saved none
        let hint = p.reader.key_hint(Provider::Anthropic);
        if b.name == "beta-1" {
            assert_eq!(hint, None, "{}", why("beta.1 saved no hints"));
            assert_eq!(shown_key_text(true, hint).as_deref(), Some("Saved key"));
        } else {
            assert_eq!(
                hint,
                Some(key_hint_for(FIXTURE_KEY).as_str()),
                "{}",
                why("the hint")
            );
        }
        // a second load of the migrated file leaves it as it is
        let first = std::fs::read(&file).expect("the file after the first load");
        crate::settings::load();
        assert_eq!(
            std::fs::read(&file).expect("the file after the second load"),
            first,
            "{}",
            why("a current file is not rewritten")
        );
        let saved: serde_json::Value = serde_json::from_slice(&first).expect("JSON");
        assert_eq!(
            saved["reader"]["provider"],
            "anthropic",
            "{}",
            why("saved back")
        );
        assert_eq!(saved["prefs_schema"], current, "{}", why("saved back"));
    }
}

/// A bump of the preferences schema or the library format must come with the fixture of the build that
/// writes it: until then the newest fixture is not current and this fails, naming the step to take.
#[test]
fn a_schema_or_format_bump_needs_a_new_build_fixture() {
    let newest = BUILDS.last().expect("a fixture");
    let prefs: serde_json::Value = serde_json::from_str(newest.preferences).expect("JSON");
    assert_eq!(
        prefs["prefs_schema"],
        crate::settings::Preferences::default().prefs_schema,
        "PREFS_SCHEMA moved: add tests/fixtures/builds/<next build>/ (README.md there), its row in BUILDS, \
         and the migrate_prefs step's test on the old file"
    );
    let format: serde_json::Value = serde_json::from_str(include_str!(
        "../tests/fixtures/builds/beta-4/library/.delu/library/format.json"
    ))
    .expect("JSON");
    assert_eq!(
        format["format"],
        crate::store::FORMAT,
        "store::FORMAT moved: add the next build's library fixture (README.md there) and open the older ones with it"
    );
}
