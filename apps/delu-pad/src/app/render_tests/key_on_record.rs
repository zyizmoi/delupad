//! "Is AI set up for this person?" has one answer: a key (or sign-in) on record and the consent
//! (`key_state.rs`, `delu_settings::provider_ready`). It never waits for the secret to have been
//! read, because the key store is opened only when a key is about to be used (Zed's
//! `ApiKeyState`, `crates/language_model/src/api_key.rs`: a per-provider status that is told by
//! every read and write and never asks the credentials provider by itself).
//!
//! The 0.2.0-beta.3+20261218T1625Z upgrade check (an older build saved a key for OpenAI, the
//! new build was installed over it) showed Settings › Delu AI saying "No AI set up yet"
//! over an OpenAI row that said "Connected" and offered "Try again", and Check me refusing with
//! "Set up an AI in Settings › Delu AI". A saved key had come into use only after its check was
//! answered (a read of the secret and a round trip), so a check that never finished left it
//! saved and never in use. These tests run the new build over such a record, with a fake
//! keychain that holds, lacks or refuses the key and counts every read.
//!
//! `cargo test -p delu-pad --bin delu-pad render_tests::key_on_record`

use super::ai::pump_clock;
use super::*;
use crate::delu_reader::provider::KeySource;
use crate::delu_settings::{Provider, ReaderUi, Secrets, in_use_provider, key_hint_for};
use crate::key_state::test_support::Flaky;
use delu_ports::{SecretStore, SecretValue};
use std::sync::Arc;

const KEY: &str = "sk-test-000000000000";
pub(super) const NOT_CONNECTED: &str = "No AI set up yet";

/// What the fake keychain holds for the saved key.
#[derive(Clone, Copy, PartialEq)]
enum Keychain {
    Holds,
    Lacks,
    Refuses,
}

/// A client that does what the real one does when a request goes out: it reads its key from
/// the app's store, then (the transport is a mock) answers nothing.
pub(super) struct ReadsItsKey {
    pub(super) source: KeySource,
    pub(super) mock: Arc<delu_ai::MockLlm>,
}

impl delu_ai::LlmClient for ReadsItsKey {
    fn complete(
        &self,
        req: delu_ai::CompletionRequest,
    ) -> delu_ai::LlmFuture<'_, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        Box::pin(async move {
            match self.source.key().await {
                Ok(Some(_)) => self.mock.complete(req).await,
                Ok(None) => Err(delu_ai::LlmError::Unsupported("no key".into())),
                Err(e) => Err(delu_ai::LlmError::Unsupported(e.to_string())),
            }
        })
    }
}

/// A window over the preferences an update finds: OpenAI's key on record (the hint) and the
/// consent given; `in_use` says whether the saved provider is OpenAI (a build that kept the
/// choice) or nothing (a build whose check never finished, so the key was saved and never used).
fn open_over_record(
    cx: &mut TestAppContext,
    keychain: Keychain,
    in_use: bool,
) -> (Entity<Workspace>, &mut VisualTestContext, Arc<Flaky>) {
    open_over(cx, keychain, in_use, false)
}

/// [`open_over_record`], with a second saved key (Anthropic's) on record when `second_key`.
fn open_over(
    cx: &mut TestAppContext,
    keychain: Keychain,
    in_use: bool,
    second_key: bool,
) -> (Entity<Workspace>, &mut VisualTestContext, Arc<Flaky>) {
    let flaky = Arc::new(Flaky::default());
    let files = [(
        "Parking".to_owned(),
        "# Parking\n\nCities copy a quota.\n".to_owned(),
    )];
    let store = flaky.clone();
    let (ws, cx) = open_files_prepared(cx, &files, true, |app| {
        let mut prefs = crate::settings::prefs();
        if in_use {
            prefs.reader.pick_provider(Provider::OpenAi);
        }
        prefs
            .reader
            .set_key_hint(Provider::OpenAi, Some(key_hint_for(KEY)));
        if second_key {
            prefs.reader.set_key_hint(
                Provider::Anthropic,
                Some(key_hint_for("sk-ant-000000000000")),
            );
        }
        prefs.reader.confirm();
        // only a press reads: an automatic read would take the key before the press does
        prefs.reader.cadence = crate::delu_settings::Cadence::OnAsk;
        std::fs::write(
            crate::store::Store::settings_dir().join("preferences.json"),
            serde_json::to_string(&prefs).expect("the preferences serialize"),
        )
        .expect("the preferences file is written");
        if keychain != Keychain::Lacks {
            futures::executor::block_on(
                store.set(Provider::OpenAi.secret_key(), SecretValue::new(KEY)),
            )
            .expect("the fake keychain takes the key");
        }
        store.deny(keychain == Keychain::Refuses);
        crate::delu_settings::use_secrets_for_test(app, Secrets::over(store.clone()));
    });
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1280., 900.));
    (ws, cx, flaky)
}

/// Settings › Delu AI, drawn: what its heading and OpenAI row say.
pub(super) struct Page {
    /// The heading says nothing is connected.
    pub(super) heading_not_connected: bool,
    /// The OpenAI row says In use.
    pub(super) row_in_use: bool,
    /// The OpenAI row offers a button (Use, Try again, Replace key; Add key on a closed row).
    pub(super) row_button: bool,
}

pub(super) fn settings_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Page {
    settings_page_of(ws, cx, Provider::OpenAi)
}

/// [`settings_page`] for the row of `p`.
pub(super) fn settings_page_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p: Provider,
) -> Page {
    let (in_use_id, button_id) = match p {
        Provider::OpenAi => ("reader-in-use-OpenAi", "reader-right-OpenAi"),
        Provider::Anthropic => ("reader-in-use-Anthropic", "reader-right-Anthropic"),
        other => panic!("no row ids for {other:?} in this test"),
    };
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, ws, (1280., 1200.));
    assert!(
        cx.update(|_, app| app.has_global::<ReaderUi>()),
        "the page drew"
    );
    Page {
        heading_not_connected: cx.debug_bounds(NOT_CONNECTED).is_some(),
        row_in_use: cx.debug_bounds(in_use_id).is_some(),
        row_button: cx.debug_bounds(button_id).is_some(),
    }
}

/// Back to the note, with the client the way the window builds it for the saved choice, then
/// the real client swapped for one that reads its key and answers through a mock.
fn back_to_the_note(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Option<String>, Arc<delu_ai::MockLlm>) {
    ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
    draw(cx, ws, (1280., 900.));
    let refusal = ws.update(cx, |w, cx| {
        w.reader.choice = None;
        w.reader_sync_client(cx);
        w.reader.refusal.clone()
    });
    let (secrets, choice) = cx.update(|_, app| {
        (
            crate::delu_settings::secrets(app),
            crate::delu_settings::reader_choice(app),
        )
    });
    let mock = Arc::new(delu_ai::MockLlm::new());
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(ReadsItsKey {
        source: KeySource::for_choice(&secrets, &choice),
        mock: mock.clone(),
    });
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let built = crate::delu_egress::Built {
        hold: client.test_hold(),
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::OpenAi,
            model: choice.model.clone(),
        },
        test_double: false,
        refusal: refusal.clone(),
    };
    ws.update(cx, |w, cx| {
        if let Some(bridge) = w.reader.bridge.as_mut() {
            bridge.set_client(&built);
        }
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(built.hold.clone());
        w.reader.consent_held = false;
    });
    (refusal, mock)
}

/// Types a sentence into the open note (the reader is on Only when I ask: it reads on a press).
pub(super) fn type_a_sentence(cx: &mut VisualTestContext) {
    cx.simulate_input(" Nobody ever disagrees, so the quota is right for every street in town.");
    pump_clock(cx, 30);
}

pub(super) fn toasts(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| crate::design::toast::titles(cx))
}

/// The update over a record whose provider is in use: the heading and the row agree, nothing
/// reads the key at the start or in Settings, and Check me reads it once and sends.
#[gpui::test]
fn a_saved_key_in_use_reads_nothing_until_check_me_and_then_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-000000000000", "sk-test-000000000000"]);
    let (ws, cx, kc) = open_over_record(cx, Keychain::Holds, true);
    let page = settings_page(&ws, cx);
    assert!(!page.heading_not_connected, "the heading says connected");
    assert!(page.row_in_use, "and so does the row");
    assert_eq!(kc.reads(), 0, "the start and Settings read no key");
    let (refusal, mock) = back_to_the_note(&ws, cx);
    assert_eq!(refusal, None, "the client builds from the record");
    assert_eq!(kc.reads(), 0, "building it reads no key");
    type_a_sentence(cx);
    assert_eq!(
        (kc.reads(), mock.calls()),
        (0, 0),
        "typing alone sends and reads nothing"
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert_eq!(kc.reads(), 1, "the press reads the key once");
    assert!(mock.calls() > 0, "and the request goes out");
    assert!(
        !toasts(cx).iter().any(|t| t.contains("Set up an AI")),
        "no set-up line: {:?}",
        toasts(cx)
    );
}

/// The state the VM check found, with two keys on record (so Delu picks neither itself): no
/// provider was ever chosen. The rows are Connected and offer Use (never Try again, which is a
/// check that ran and could not finish); Use puts one in use on the record alone, then the
/// heading, the row and Check me agree, and the first read of the key is the press's.
#[gpui::test]
fn a_saved_key_not_yet_in_use_is_ready_to_use_and_one_press_reads_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-000000000000", "sk-test-000000000000"]);
    let (ws, cx, kc) = open_over(cx, Keychain::Holds, false, true);
    let page = settings_page(&ws, cx);
    assert!(page.heading_not_connected, "nothing is in use yet");
    assert!(!page.row_in_use);
    assert!(page.row_button, "the row offers Use");
    assert_eq!(kc.reads(), 0, "Settings reads no key");
    ws.update(cx, |w, cx| w.reader_activate(Provider::OpenAi, cx));
    draw(cx, &ws, (1280., 1200.));
    assert_eq!(
        in_use_provider(&crate::settings::prefs().reader),
        Some(Provider::OpenAi)
    );
    assert!(
        cx.debug_bounds(NOT_CONNECTED).is_none(),
        "the heading follows"
    );
    assert!(
        cx.debug_bounds("reader-in-use-OpenAi").is_some(),
        "and the row"
    );
    assert_eq!(kc.reads(), 0, "using it reads no key");
    let (refusal, mock) = back_to_the_note(&ws, cx);
    assert_eq!(refusal, None);
    type_a_sentence(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert_eq!(kc.reads(), 1, "the press reads the key once");
    assert!(mock.calls() > 0, "and the request goes out");
    assert!(!toasts(cx).iter().any(|t| t.contains("Set up an AI")));
}

/// AI is on once a provider is set up: a record from an older build with exactly one saved key
/// and nothing in use has that provider in use at start, with no read and no tap. Heading and
/// row agree, and Check me reads the key once.
#[gpui::test]
fn one_saved_key_and_nothing_in_use_is_in_use_at_start(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-000000000000", "sk-test-000000000000"]);
    let (ws, cx, kc) = open_over_record(cx, Keychain::Holds, false);
    assert_eq!(
        in_use_provider(&crate::settings::prefs().reader),
        Some(Provider::OpenAi)
    );
    let page = settings_page(&ws, cx);
    assert!(!page.heading_not_connected, "the heading says connected");
    assert!(page.row_in_use, "and so does the row");
    assert_eq!(kc.reads(), 0, "adopting it read no key");
    let (refusal, mock) = back_to_the_note(&ws, cx);
    assert_eq!(refusal, None);
    type_a_sentence(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert_eq!(kc.reads(), 1, "the press reads the key once");
    assert!(mock.calls() > 0, "and the request goes out");
    assert!(!toasts(cx).iter().any(|t| t.contains("Set up an AI")));
}

/// A key saved now comes into use at once, whatever its check says: the check here cannot
/// reach a provider (no network under test), which used to leave the key saved and never in use.
#[gpui::test]
fn a_key_saved_now_is_in_use_before_and_whatever_its_check_says(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let flaky = Arc::new(Flaky::default());
    let store = flaky.clone();
    let (ws, cx) = open_files_prepared(
        cx,
        &[(
            "Parking".to_owned(),
            "# Parking\n\nCities copy a quota.\n".to_owned(),
        )],
        true,
        |app| {
            let mut prefs = crate::settings::prefs();
            prefs.reader.confirm();
            crate::settings::set_prefs_for_test(prefs);
            crate::delu_settings::use_secrets_for_test(app, Secrets::over(store));
        },
    );
    let page = settings_page(&ws, cx);
    assert!(page.heading_not_connected, "nothing is connected at first");
    ws.update(cx, |w, cx| w.reader_save_key(Provider::OpenAi, KEY, cx));
    pump_clock(cx, 10);
    draw(cx, &ws, (1280., 1200.));
    assert_eq!(
        in_use_provider(&crate::settings::prefs().reader),
        Some(Provider::OpenAi)
    );
    assert!(
        cx.debug_bounds(NOT_CONNECTED).is_none(),
        "the heading says connected"
    );
    assert!(
        cx.debug_bounds("reader-in-use-OpenAi").is_some(),
        "and the row says In use"
    );
    assert_eq!(
        flaky.reads(),
        0,
        "the key was typed here: nothing reads the store"
    );
}

/// The keychain turns out to lack the key (deleted in Keychain Access): the press shows it,
/// the record heals, and the heading and the row both say there is nothing to use.
#[gpui::test]
fn a_press_that_finds_the_key_gone_makes_heading_and_row_say_add_key(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-000000000000", "sk-test-000000000000"]);
    let (ws, cx, kc) = open_over_record(cx, Keychain::Lacks, true);
    let (refusal, mock) = back_to_the_note(&ws, cx);
    assert_eq!(refusal, None, "the record says a key is saved");
    type_a_sentence(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert_eq!(kc.reads(), 1, "the press asked the keychain once");
    assert_eq!(mock.calls(), 0, "nothing was sent without a key");
    ws.update(cx, |w, cx| w.reader_sync_client(cx));
    let prefs = crate::settings::prefs().reader;
    assert!(
        !prefs.key_saved(Provider::OpenAi),
        "the record dropped the key"
    );
    assert_eq!(in_use_provider(&prefs), None);
    let page = settings_page(&ws, cx);
    assert!(page.heading_not_connected, "the heading says not connected");
    assert!(!page.row_in_use, "and the row is not in use");
}

/// The prompt was refused: the press shows the hold, and nothing asks the keychain again by
/// itself (a person's own press is how it is asked again).
#[gpui::test]
fn a_refused_read_holds_and_nothing_asks_again(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-000000000000", "sk-test-000000000000"]);
    let (ws, cx, kc) = open_over_record(cx, Keychain::Refuses, true);
    let (refusal, mock) = back_to_the_note(&ws, cx);
    assert_eq!(refusal, None);
    type_a_sentence(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert_eq!(kc.reads(), 1, "the press asked once and was refused");
    assert_eq!(mock.calls(), 0);
    let keys = cx.update(|_, app| crate::delu_settings::secrets(app).keys().clone());
    let now = crate::delu_reader::clock::now_ms();
    assert!(
        keys.held_since(Provider::OpenAi.secret_key(), now)
            .is_some(),
        "the refusal is held"
    );
    // ten simulated minutes of automatic evaluation: nobody asks again
    for _ in 0..20 {
        ws.update(cx, |w, cx| w.reader_evaluate(cx));
        pump_clock(cx, 20);
    }
    assert_eq!(kc.reads(), 1, "no second ask");
    assert!(
        crate::settings::prefs().reader.key_saved(Provider::OpenAi),
        "a refusal does not forget the key"
    );
}
