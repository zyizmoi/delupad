//! One owner of what the app knows about its saved keys.
//!
//! Two things used to answer "is a key saved?": the non-secret record in the settings
//! ([`ReaderPrefs::key_hints`], [`ReaderPrefs::chatgpt_signin`]), which Settings, the tour
//! and the status line read without ever opening the key store, and the key store itself.
//! Nothing owned the link between them, and every path that changed the store without a click
//! (a session-only store, a ChatGPT refresh that deletes the tokens, an item deleted in
//! Keychain Access, a denied prompt) left the record telling the person something the store
//! no longer said.
//!
//! [`KeyState`] is that owner, in Zed's shape (`ApiKeyState` in
//! `crates/language_model/src/api_key.rs`: a per-provider load status kept in memory, told
//! by every read and write). It sits inside [`crate::delu_settings::Secrets`], so every
//! `get`, `set` and `delete` that reaches the store, from a click, a request, the decision
//! gate or the ChatGPT bearer, tells it what happened. Per secret name it holds a [`Slot`]:
//! not loaded, present (with its hint), missing, or unreachable (the store did not answer).
//! A read can arrive on any thread, so the state only queues the changes the record needs;
//! the UI thread applies them in one place ([`RecordChange::apply`], drained by
//! `Workspace::reader_settle_keys`). This is the only code that writes the record.
//!
//! Nothing here reads the store. The record is trusted until a read says otherwise, which
//! keeps the start, the tour and Settings free of keychain prompts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use delu_ports::{PortError, SecretValue};

use crate::delu_settings::{ChatGptSignIn, Provider, ReaderPrefs, key_hint_for};

/// What the app knows about one secret in the store this session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The store has not been read or written for this name yet: only the record speaks.
    NotLoaded,
    /// The store has it. The hint is the non-secret text the record keeps (the account
    /// name for ChatGPT).
    Present(String),
    /// The store was asked and has nothing under this name.
    Missing,
    /// The store did not answer (the person refused the system prompt, or a locked
    /// keychain stayed locked). Asking again may work, but only a person asks.
    Unreachable,
}

/// A change to the record that a learned fact calls for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecordChange {
    /// `name`'s key hint: set, or (`None`) dropped because the key is gone.
    Hint { name: String, hint: Option<String> },
    /// The ChatGPT sign-in: set, or (`None`) cleared because the tokens are gone.
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "ChatGPT sign-in and the keychain are native only")
    )]
    SignIn(Option<ChatGptSignIn>),
    /// The store turned out to keep nothing across launches (no keychain service): the
    /// record of saved keys is dropped.
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "ChatGPT sign-in and the keychain are native only")
    )]
    DropAll,
}

impl RecordChange {
    /// Applies the change to the record. Returns whether the record changed.
    pub(crate) fn apply(&self, reader: &mut ReaderPrefs) -> bool {
        let before = (reader.key_hints.clone(), reader.chatgpt_signin.clone());
        match self {
            Self::Hint { name, hint } => reader.set_hint_named(name, hint.clone()),
            Self::SignIn(Some(who)) => reader.chatgpt_signin = Some(who.clone()),
            Self::SignIn(None) => {
                reader.chatgpt_signin = None;
                // Nobody signed in leaves nothing in use: Delu never keeps ChatGPT selected
                // with no account behind it (the same rule as signing out).
                if reader.provider == Provider::ChatGpt {
                    reader.pick_provider(Provider::NotConnected);
                }
            }
            Self::DropAll => {
                reader.key_hints.clear();
                reader.chatgpt_signin = None;
            }
        }
        before != (reader.key_hints.clone(), reader.chatgpt_signin.clone())
    }
}

#[derive(Default)]
struct Inner {
    slots: HashMap<String, Slot>,
    outbox: Vec<RecordChange>,
    /// A store that did not answer answered again (or took a write): the stop that held
    /// automatic reads for it no longer says anything.
    recovered: bool,
}

/// What the app knows about its saved keys. Cheap to clone: clones share one state.
#[derive(Clone, Default)]
pub(crate) struct KeyState {
    inner: Arc<Mutex<Inner>>,
}

impl KeyState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What this session knows about `name`.
    #[cfg(test)]
    pub(crate) fn slot(&self, name: &str) -> Slot {
        self.lock()
            .slots
            .get(name)
            .cloned()
            .unwrap_or(Slot::NotLoaded)
    }

    /// A read of `name` answered (or did not).
    pub(crate) fn learned_get(&self, name: &str, got: &Result<Option<SecretValue>, PortError>) {
        let (slot, change) = match got {
            Ok(Some(v)) if !v.expose().is_empty() => present(name, v),
            // An empty value is no key (see `secret_of`).
            Ok(_) => missing(name),
            Err(_) => (Slot::Unreachable, None),
        };
        self.set_slot(name, slot, change);
    }

    /// A write of `name` landed (or did not).
    pub(crate) fn learned_set(
        &self,
        name: &str,
        value: &SecretValue,
        done: &Result<(), PortError>,
    ) {
        let (slot, change) = match done {
            Ok(()) => present(name, value),
            Err(_) => (Slot::Unreachable, None),
        };
        self.set_slot(name, slot, change);
    }

    /// The person signed out of ChatGPT: the tokens are forgotten on this device at once (the
    /// store's delete follows in the background). The web cannot sign in at all.
    pub(crate) fn signed_out(&self) {
        #[cfg(not(target_family = "wasm"))]
        self.learned_delete(crate::delu_reader::chatgpt::TOKENS_KEY, &Ok(()));
    }

    /// A removal of `name` landed (or did not).
    pub(crate) fn learned_delete(&self, name: &str, done: &Result<(), PortError>) {
        let (slot, change) = match done {
            Ok(()) => missing(name),
            Err(_) => (Slot::Unreachable, None),
        };
        self.set_slot(name, slot, change);
    }

    /// The keychain turned out not to exist (no Secret Service): keys live in memory for
    /// this session and nothing the record says about saved keys is true across launches.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn learned_session_only(&self) {
        let mut inner = self.lock();
        inner.slots.clear();
        inner.outbox.push(RecordChange::DropAll);
    }

    fn set_slot(&self, name: &str, slot: Slot, change: Option<RecordChange>) {
        let mut inner = self.lock();
        let before = inner
            .slots
            .insert(name.to_owned(), slot.clone())
            .unwrap_or(Slot::NotLoaded);
        if before == Slot::Unreachable && slot != Slot::Unreachable {
            inner.recovered = true;
        }
        // Only a change of fact queues a change of record: the same answer read again (a
        // cache hit, a second request) says nothing new.
        if before != slot
            && let Some(change) = change
        {
            inner.outbox.push(change);
        }
    }

    /// The record changes learned since the last drain, oldest first.
    pub(crate) fn take_changes(&self) -> Vec<RecordChange> {
        std::mem::take(&mut self.lock().outbox)
    }

    /// Whether a store that did not answer has answered since the last call.
    pub(crate) fn take_recovered(&self) -> bool {
        std::mem::take(&mut self.lock().recovered)
    }
}

/// The slot and record change for a secret that is in the store.
fn present(name: &str, value: &SecretValue) -> (Slot, Option<RecordChange>) {
    #[cfg(not(target_family = "wasm"))]
    if name == crate::delu_reader::chatgpt::TOKENS_KEY {
        return match crate::delu_reader::chatgpt::signin_of(value) {
            Some(who) => (
                Slot::Present(who.account.clone()),
                Some(RecordChange::SignIn(Some(who))),
            ),
            // Tokens no sign-in can use (no validated account, or unreadable): as good as none.
            None => missing(name),
        };
    }
    let hint = key_hint_for(value.expose());
    (
        Slot::Present(hint.clone()),
        Some(RecordChange::Hint {
            name: name.to_owned(),
            hint: Some(hint),
        }),
    )
}

/// The slot and record change for a secret that is not in the store.
fn missing(name: &str) -> (Slot, Option<RecordChange>) {
    #[cfg(not(target_family = "wasm"))]
    if name == crate::delu_reader::chatgpt::TOKENS_KEY {
        return (Slot::Missing, Some(RecordChange::SignIn(None)));
    }
    (
        Slot::Missing,
        Some(RecordChange::Hint {
            name: name.to_owned(),
            hint: None,
        }),
    )
}

/// Whether applying `changes` would change `reader`.
pub(crate) fn would_change(changes: &[RecordChange], reader: &ReaderPrefs) -> bool {
    let mut probe = reader.clone();
    let mut changed = false;
    for c in changes {
        changed |= c.apply(&mut probe);
    }
    changed
}

/// What a person reads for an account that is signed in but whose name was never recorded
/// (a beta 2 sign-in, found again by the first request).
pub(crate) const UNVERIFIED_ACCOUNT: &str = "ChatGPT account";

/// The record as the app starts. Run once per launch, on the preferences just read.
///
/// * A store that keeps nothing across launches (the web, every debug build, a run with
///   `DELU_IN_MEMORY_SECRETS`) cannot back the record: it is dropped, so the app never
///   claims a key it no longer holds.
/// * A beta 2 file has no sign-in record. ChatGPT in use with none counts as signed in; the
///   first request reads the tokens and writes the record, or finds none and moves to the
///   signed-out state ([`RecordChange::SignIn`]). Never silently off.
pub(crate) fn at_load(reader: &mut ReaderPrefs, session_only: bool) {
    if session_only {
        reader.key_hints.clear();
        reader.chatgpt_signin = None;
    } else if reader.provider == Provider::ChatGpt && reader.chatgpt_signin.is_none() {
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: UNVERIFIED_ACCOUNT.to_owned(),
            free: false,
        });
    }
}

/// Whether the store of this run keeps nothing across launches, as known at load.
#[cfg(not(test))]
pub(crate) fn session_only_at_load() -> bool {
    #[cfg(target_family = "wasm")]
    {
        true
    }
    #[cfg(not(target_family = "wasm"))]
    {
        crate::delu_settings::session_only()
    }
}

/// Tests choose the store class the record is loaded for (default: one that keeps keys).
#[cfg(test)]
pub(crate) fn session_only_at_load() -> bool {
    LOAD_SESSION_ONLY.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    static LOAD_SESSION_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets what the calling test thread's loads treat the store as.
#[cfg(test)]
pub(crate) fn set_session_only_at_load_for_test(on: bool) {
    LOAD_SESSION_ONLY.with(|c| c.set(on));
}

/// Test stores shared by the tests of the key state.
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod test_support {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use delu_ports::{MemorySecretStore, PortError, PortFuture, SecretStore, SecretValue};

    /// A store that counts its reads and can refuse every call, as a keychain whose prompt was
    /// refused does.
    #[derive(Default)]
    pub(crate) struct Flaky {
        inner: MemorySecretStore,
        pub(crate) denied: AtomicBool,
        pub(crate) reads: AtomicUsize,
    }

    impl Flaky {
        pub(crate) fn deny(&self, on: bool) {
            self.denied.store(on, Ordering::SeqCst);
        }

        pub(crate) fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }

        fn refuses(&self) -> bool {
            self.denied.load(Ordering::SeqCst)
        }
    }

    impl SecretStore for Flaky {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.refuses() {
                return Box::pin(async { Err(PortError::Io("keychain: user refused".into())) });
            }
            self.inner.get(key)
        }
        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> PortFuture<'a, Result<(), PortError>> {
            if self.refuses() {
                return Box::pin(async { Err(PortError::Io("keychain: user refused".into())) });
            }
            self.inner.set(key, value)
        }
        fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
            if self.refuses() {
                return Box::pin(async { Err(PortError::Io("keychain: user refused".into())) });
            }
            self.inner.delete(key)
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use delu_ports::{MemorySecretStore, SecretStore, SecretValue};

    use super::test_support::Flaky;
    use super::*;
    use crate::delu_reader::bridge::drive;
    use crate::delu_settings::{OpenFailure, Secrets};

    const KEY: &str = "sk-test-000000000000";

    fn name() -> &'static str {
        Provider::OpenAi.secret_key()
    }

    fn flaky_secrets() -> (Secrets, Arc<Flaky>) {
        let flaky = Arc::new(Flaky::default());
        (Secrets::over(flaky.clone()), flaky)
    }

    /// The record as a relaunch finds it: a hint on file for OpenAI.
    fn recorded() -> ReaderPrefs {
        let mut reader = ReaderPrefs::default();
        reader.set_key_hint(Provider::OpenAi, Some(key_hint_for(KEY)));
        reader
    }

    fn settle(secrets: &Secrets, reader: &mut ReaderPrefs) -> bool {
        let changes = secrets.keys().take_changes();
        let mut changed = false;
        for c in &changes {
            changed |= c.apply(reader);
        }
        changed
    }

    #[test]
    fn a_save_puts_the_hint_in_the_record_and_a_removal_takes_it_out() {
        let secrets = Secrets::memory();
        let mut reader = ReaderPrefs::default();
        drive(secrets.set(name(), SecretValue::new(KEY)))
            .expect("the store answers")
            .expect("the save lands");
        assert!(settle(&secrets, &mut reader));
        assert_eq!(
            reader.key_hint(Provider::OpenAi),
            Some(key_hint_for(KEY).as_str())
        );
        assert_eq!(
            secrets.keys().slot(name()),
            Slot::Present(key_hint_for(KEY))
        );
        drive(secrets.delete(name()))
            .expect("the store answers")
            .expect("the removal lands");
        assert!(settle(&secrets, &mut reader));
        assert!(!reader.key_saved(Provider::OpenAi));
        assert_eq!(secrets.keys().slot(name()), Slot::Missing);
    }

    #[test]
    fn a_key_the_record_names_but_the_store_lacks_is_gone_on_the_read_that_finds_out() {
        let (secrets, flaky) = flaky_secrets();
        let mut reader = recorded();
        assert!(reader.key_saved(Provider::OpenAi));
        assert_eq!(
            secrets.keys().slot(name()),
            Slot::NotLoaded,
            "nothing read yet"
        );
        let got = drive(secrets.get(name())).expect("the store answers");
        assert!(matches!(got, Ok(None)), "the store has nothing");
        assert_eq!(flaky.reads(), 1);
        assert!(settle(&secrets, &mut reader));
        assert!(
            !reader.key_saved(Provider::OpenAi),
            "Settings now says Add key, not Saved"
        );
        assert_eq!(secrets.keys().slot(name()), Slot::Missing);
        // The same answer read again says nothing new.
        let _ = drive(secrets.get(name()));
        assert!(secrets.keys().take_changes().is_empty());
    }

    #[test]
    fn a_read_that_finds_the_key_leaves_the_record_as_it_is() {
        let (secrets, flaky) = flaky_secrets();
        drive(flaky.set(name(), SecretValue::new(KEY)))
            .expect("the store answers")
            .expect("the seed lands");
        let mut reader = recorded();
        let got = drive(secrets.get(name())).expect("the store answers");
        assert!(matches!(got, Ok(Some(_))));
        assert!(!settle(&secrets, &mut reader), "the hint already says it");
        assert!(reader.key_saved(Provider::OpenAi));
    }

    #[test]
    fn a_denial_leaves_the_record_alone_and_the_next_answer_says_it_recovered() {
        let (secrets, flaky) = flaky_secrets();
        drive(flaky.set(name(), SecretValue::new(KEY)))
            .expect("the store answers")
            .expect("the seed lands");
        flaky.deny(true);
        let mut reader = recorded();
        let got = drive(secrets.get(name())).expect("the store answers");
        assert!(got.is_err(), "the prompt was refused");
        assert_eq!(secrets.keys().slot(name()), Slot::Unreachable);
        assert!(
            !settle(&secrets, &mut reader),
            "a key we could not read is not a key that is gone"
        );
        assert!(reader.key_saved(Provider::OpenAi));
        assert!(!secrets.keys().take_recovered());
        // Asked again (a person pressed Try again), the store answers.
        flaky.deny(false);
        let got = drive(secrets.get(name())).expect("the store answers");
        assert!(
            matches!(got, Ok(Some(_))),
            "a denial is not remembered as an answer"
        );
        assert!(secrets.keys().take_recovered());
        assert!(!secrets.keys().take_recovered(), "told once");
    }

    #[test]
    fn a_removal_the_store_refuses_keeps_the_record() {
        let (secrets, flaky) = flaky_secrets();
        let mut reader = recorded();
        flaky.deny(true);
        assert!(drive(secrets.delete(name())).expect("answers").is_err());
        assert!(!settle(&secrets, &mut reader));
        assert!(reader.key_saved(Provider::OpenAi), "the key is still there");
    }

    #[test]
    fn an_open_that_fails_is_asked_again_and_not_remembered() {
        let opens = Arc::new(AtomicUsize::new(0));
        let store = Arc::new(MemorySecretStore::new());
        let secrets = {
            let (opens, store) = (opens.clone(), store.clone());
            Secrets::opening(move || {
                if opens.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err(OpenFailure::Unreachable(
                        "keychain: unlock cancelled".into(),
                    ))
                } else {
                    Ok(store.clone() as Arc<dyn SecretStore + Send + Sync>)
                }
            })
        };
        let mut reader = recorded();
        let first = drive(secrets.get(name())).expect("answers");
        assert!(
            first.is_err(),
            "the cancelled unlock is a denial, not \"no key\""
        );
        assert!(
            !secrets.is_session_only(),
            "a failed open does not move the keys to memory"
        );
        assert!(
            !settle(&secrets, &mut reader),
            "and does not touch the record"
        );
        // Try again: the keychain opens this time.
        drive(store.set(name(), SecretValue::new(KEY)))
            .expect("answers")
            .expect("the seed lands");
        let second = drive(secrets.get(name())).expect("answers");
        assert!(matches!(second, Ok(Some(_))));
        assert_eq!(opens.load(Ordering::SeqCst), 2, "opened again on the retry");
        let _ = drive(secrets.get("other"));
        assert_eq!(
            opens.load(Ordering::SeqCst),
            2,
            "an open that worked is kept"
        );
        assert!(secrets.keys().take_recovered());
    }

    #[test]
    fn no_keychain_service_keeps_keys_in_memory_and_drops_the_record() {
        let secrets = Secrets::opening(|| Err(OpenFailure::NoService));
        let mut reader = recorded();
        assert!(reader.key_saved(Provider::OpenAi));
        let got = drive(secrets.get(name())).expect("answers");
        assert!(
            matches!(got, Ok(None)),
            "memory holds nothing from an earlier launch"
        );
        assert!(secrets.is_session_only(), "and it says so once known");
        assert!(settle(&secrets, &mut reader));
        assert!(!reader.key_saved(Provider::OpenAi), "the record is dropped");
    }

    #[test]
    fn what_a_session_only_store_cannot_keep_is_not_in_the_record_at_load() {
        let mut reader = recorded();
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: "ada@example.test".into(),
            free: false,
        });
        at_load(&mut reader, true);
        assert!(reader.key_hints.is_empty());
        assert_eq!(reader.chatgpt_signin, None);
        // A store that keeps keys leaves the record as it is.
        let mut reader = recorded();
        at_load(&mut reader, false);
        assert!(reader.key_saved(Provider::OpenAi));
    }

    #[test]
    fn the_saved_file_of_a_session_only_run_drops_the_record_on_load() {
        let name = "key_state_load";
        let _root = delu_doc::app_dirs::reset_test_root(name);
        crate::settings::clear_prefs_for_test();
        let mut prefs = crate::settings::Preferences::default();
        prefs.reader = recorded();
        prefs.reader.pick_provider(Provider::OpenAi);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        let write = |p: &crate::settings::Preferences| {
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
            std::fs::write(&file, serde_json::to_string(p).expect("serializes")).expect("writes");
        };
        write(&prefs);
        set_session_only_at_load_for_test(true);
        crate::settings::load();
        set_session_only_at_load_for_test(false);
        let loaded = crate::settings::prefs().reader;
        assert_eq!(
            loaded.provider,
            Provider::OpenAi,
            "what is chosen stays chosen"
        );
        assert!(
            !loaded.key_saved(Provider::OpenAi),
            "what was saved is not claimed"
        );
        // The same file read for a store that keeps keys keeps the record.
        write(&prefs);
        crate::settings::load();
        assert!(crate::settings::prefs().reader.key_saved(Provider::OpenAi));
    }

    #[test]
    fn a_beta_2_chatgpt_user_with_no_record_counts_as_signed_in_until_a_request_says_otherwise() {
        let mut reader = ReaderPrefs::default();
        reader.pick_provider(Provider::ChatGpt);
        assert_eq!(
            reader.chatgpt_account(),
            None,
            "a beta 2 file has no record"
        );
        at_load(&mut reader, false);
        assert_eq!(reader.chatgpt_account(), Some(UNVERIFIED_ACCOUNT));
        assert!(
            crate::delu_settings::user_connected(&reader, Provider::ChatGpt),
            "the tour's AI step stays done"
        );
        assert!(crate::delu_settings::provider_ready(
            &reader,
            Provider::ChatGpt
        ));
        // The request found no tokens: the signed-out state, with Sign in, never silently off.
        assert!(RecordChange::SignIn(None).apply(&mut reader));
        assert_eq!(reader.chatgpt_account(), None);
        assert_eq!(reader.provider, Provider::NotConnected);
        // A later load of that file does not make it a beta 2 file again.
        at_load(&mut reader, false);
        assert_eq!(reader.chatgpt_account(), None);
    }

    #[test]
    fn changes_that_change_nothing_are_not_changes() {
        let reader = recorded();
        let same = [RecordChange::Hint {
            name: name().to_owned(),
            hint: Some(key_hint_for(KEY)),
        }];
        assert!(!would_change(&same, &reader));
        let gone = [RecordChange::Hint {
            name: name().to_owned(),
            hint: None,
        }];
        assert!(would_change(&gone, &reader));
        assert!(reader.key_saved(Provider::OpenAi), "asking changes nothing");
    }
}
