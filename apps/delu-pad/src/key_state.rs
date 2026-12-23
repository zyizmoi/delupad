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
//! # The hold
//!
//! A store that does not answer (the person refused the system prompt, a locked keychain
//! stayed locked) is one fact about one credential, and several callers reach it without a
//! person's action: the reader's runs, the decision gate, the graph's relation checks. The
//! fact is held here, per credential, for this session only (never saved). Whichever caller
//! hits the refusal raises it, because every read goes through [`crate::delu_settings::Secrets`]
//! and tells this state; every automatic caller asks [`KeyHold::held`] before it reads a key.
//! A read or write that is answered ends it (a person pressed Check me, Try again, saved a
//! new key, signed in), and so does a restart. A refused prompt is therefore never asked
//! again by itself, whichever caller asked first. A person's own action is never blocked: it
//! is how the store gets asked again.
//!
//! Nothing here reads the store. The record is trusted until a read says otherwise, which
//! keeps the start, the tour and Settings free of keychain prompts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use delu_ports::{PortError, SecretValue};

use crate::delu_reader::provider::Choice;
use crate::delu_settings::{ChatGptSignIn, Provider, ReaderPrefs, Secrets, key_hint_for};

/// The longest a refusal holds automatic calls when nobody acts: a day. Nothing asks the
/// store again by itself meanwhile, so a denied prompt never comes back on its own.
pub(crate) const HOLD_MS: u64 = 86_400_000;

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
    /// record of saved keys is dropped, and what is recorded from here goes at the next launch.
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "ChatGPT sign-in and the keychain are native only")
    )]
    DropAll,
    /// A keychain answered after all, with nothing held in memory: the record is for keeps
    /// again.
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "ChatGPT sign-in and the keychain are native only")
    )]
    KeychainFound,
}

impl RecordChange {
    /// Applies the change to the record. Returns whether the record changed.
    pub(crate) fn apply(&self, reader: &mut ReaderPrefs) -> bool {
        let record = |r: &ReaderPrefs| {
            (
                r.key_hints.clone(),
                r.chatgpt_signin.clone(),
                r.keys_until_quit,
            )
        };
        let before = record(reader);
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
                reader.keys_until_quit = true;
            }
            Self::KeychainFound => reader.keys_until_quit = false,
        }
        before != record(reader)
    }
}

#[derive(Default)]
struct Inner {
    slots: HashMap<String, Slot>,
    outbox: Vec<RecordChange>,
    /// The credentials whose store did not answer, and since when (app clock, ms): the hold on
    /// automatic calls. Raised by any read or write that fails, ended by any that is answered.
    held: HashMap<String, u64>,
    /// A hold rose or ended since the last [`KeyState::take_hold_changed`]: what shows it
    /// (the bar, the graph's footer) catches up.
    hold_changed: bool,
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

    /// A keychain answered after the fall back to memory, before any key was held there.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn learned_keychain(&self) {
        let mut inner = self.lock();
        inner.slots.clear();
        inner.outbox.push(RecordChange::KeychainFound);
    }

    fn set_slot(&self, name: &str, slot: Slot, change: Option<RecordChange>) {
        let mut inner = self.lock();
        let before = inner
            .slots
            .insert(name.to_owned(), slot.clone())
            .unwrap_or(Slot::NotLoaded);
        // The hold follows the answer, whoever asked: a refusal raises it (once; asking again
        // during a hold keeps its first moment), an answer ends it.
        if slot == Slot::Unreachable {
            if !inner.held.contains_key(name) {
                inner
                    .held
                    .insert(name.to_owned(), crate::delu_reader::clock::now_ms());
                inner.hold_changed = true;
            }
        } else if inner.held.remove(name).is_some() {
            inner.hold_changed = true;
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

    /// Whether a hold rose or ended since the last call.
    pub(crate) fn take_hold_changed(&self) -> bool {
        std::mem::take(&mut self.lock().hold_changed)
    }

    /// When the hold on `name` rose, if one stands at `now`. A hold lapses a day after it
    /// rose, so nothing stays held for good.
    pub(crate) fn held_since(&self, name: &str, now: u64) -> Option<u64> {
        self.lock()
            .held
            .get(name)
            .copied()
            .filter(|since| since.saturating_add(HOLD_MS) > now)
    }
}

/// The hold on the credential one choice reads, as every automatic caller sees it: a handle
/// on the one [`KeyState`] and the name of the secret. Cheap to clone; reads nothing.
#[derive(Clone, Default)]
pub(crate) struct KeyHold {
    keys: KeyState,
    name: Option<&'static str>,
}

impl KeyHold {
    /// The hold on what `c` reads when a request goes out: its saved key, or its ChatGPT
    /// sign-in. A choice that reads no stored credential (a key the build provides, a server
    /// on this computer without a key) is never held.
    pub(crate) fn for_choice(secrets: &Secrets, c: &Choice) -> Self {
        Self {
            keys: secrets.keys().clone(),
            name: c.credential(),
        }
    }

    /// Whether an automatic call must wait: the store did not answer for this credential and
    /// no one has acted since. Asks nothing of the store. Check before reading the key.
    pub(crate) fn held(&self, now: u64) -> bool {
        self.since(now).is_some()
    }

    /// When the hold rose, if one stands.
    pub(crate) fn since(&self, now: u64) -> Option<u64> {
        self.name.and_then(|n| self.keys.held_since(n, now))
    }

    /// The hold on one named secret, for the tests that have no choice.
    #[cfg(test)]
    pub(crate) fn named(keys: &KeyState, name: &'static str) -> Self {
        Self {
            keys: keys.clone(),
            name: Some(name),
        }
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

/// What the last launch left in the record, as the app starts: run on the first load of a launch
/// only (a later load, for another window or top-level folder, must not drop what this session
/// saved).
///
/// A store that keeps nothing across launches (the web, every debug build, a run with
/// `DELU_IN_MEMORY_SECRETS`) cannot back the record: it is dropped, so the app never claims a key
/// it no longer holds. So is a record the last launch made with no keychain
/// ([`ReaderPrefs::keys_until_quit`]). Returns whether the file must be written to say so: each
/// later load of the launch reads it again and would bring the record back.
pub(crate) fn at_launch(reader: &mut ReaderPrefs, session_only: bool) -> bool {
    let left_behind = std::mem::take(&mut reader.keys_until_quit);
    let mut dropped = false;
    if session_only || left_behind {
        dropped = !reader.key_hints.is_empty() || reader.chatgpt_signin.is_some();
        reader.key_hints.clear();
        reader.chatgpt_signin = None;
    }
    left_behind || (dropped && record_file_is_own())
}

/// The record as the file has it, on **every** load of the preferences. Each load reads the file
/// again (one per window, one per top-level folder in front), and these steps only change the
/// record in memory, so a step that ran on the first load alone was undone by the next one: the
/// provider the first load put in use was the file's again once the window loaded it (the
/// 18 Dec 2026 update from a build that saved a key and never used it). They are functions of the
/// record alone, so running them on each load is harmless and nothing reads the key store.
///
/// * A beta 2 file has no sign-in record. ChatGPT in use with none counts as signed in; the
///   first request reads the tokens and writes the record, or finds none and moves to the
///   signed-out state ([`RecordChange::SignIn`]). Never silently off.
/// * AI is on once a provider is set up (owner rule): a record with exactly one provider set
///   up (a saved key or a sign-in) and nothing in use puts that provider in use. A file from
///   an older build can hold that when the check that used to come first never finished. With
///   two or more set up Delu never picks between them: the rows offer Use.
pub(crate) fn at_load(reader: &mut ReaderPrefs) {
    // a store that keeps nothing has no tokens for a beta 2 sign-in to stand for
    if reader.provider == Provider::ChatGpt
        && reader.chatgpt_signin.is_none()
        && !session_only_at_load()
        && !reader.keys_until_quit
    {
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: UNVERIFIED_ACCOUNT.to_owned(),
            free: false,
        });
    }
    if crate::delu_settings::in_use_provider(reader).is_none()
        && let Some(only) = lone_provider_set_up(reader)
    {
        reader.pick_provider(only);
    }
}

/// The one remote provider the record says is set up (a saved key of the person's own, or a
/// ChatGPT sign-in), when there is exactly one.
fn lone_provider_set_up(reader: &ReaderPrefs) -> Option<Provider> {
    let mut set_up = Provider::ALL.into_iter().filter(|p| {
        p.is_remote()
            && !p.is_dev_proxy()
            && p.available()
            && crate::delu_settings::user_connected(reader, *p)
    });
    let only = set_up.next()?;
    set_up.next().is_none().then_some(only)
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

/// Whether no other build reads this run's preferences file: the web's, which the browser keeps.
/// A debug run shares its file with a release build, whose keychain still holds the keys.
#[cfg(not(test))]
fn record_file_is_own() -> bool {
    cfg!(target_family = "wasm")
}

#[cfg(test)]
fn record_file_is_own() -> bool {
    RECORD_FILE_OWN.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    static RECORD_FILE_OWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn set_record_file_is_own_for_test(on: bool) {
    RECORD_FILE_OWN.with(|c| c.set(on));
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
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use delu_ports::{MemorySecretStore, SecretStore, SecretValue};

    use super::test_support::Flaky;
    use super::*;
    use crate::delu_reader::bridge::drive;
    use crate::delu_settings::{KeptIn, OpenFailure, Secrets};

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
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        assert!(
            secrets.keys().take_hold_changed(),
            "the refusal raised the hold"
        );
        // Asked again (a person pressed Try again), the store answers.
        flaky.deny(false);
        let got = drive(secrets.get(name())).expect("the store answers");
        assert!(
            matches!(got, Ok(Some(_))),
            "a denial is not remembered as an answer"
        );
        assert!(secrets.keys().take_hold_changed(), "the answer ended it");
        assert!(!secrets.keys().take_hold_changed(), "told once");
    }

    #[test]
    fn a_removal_the_store_refuses_keeps_the_record() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let (secrets, flaky) = flaky_secrets();
        let mut reader = recorded();
        flaky.deny(true);
        assert!(drive(secrets.delete(name())).expect("answers").is_err());
        assert!(!settle(&secrets, &mut reader));
        assert!(reader.key_saved(Provider::OpenAi), "the key is still there");
    }

    #[test]
    fn an_open_that_fails_is_asked_again_and_not_remembered() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        assert_eq!(
            secrets
                .keys()
                .held_since(name(), crate::delu_reader::clock::now_ms()),
            None,
            "the retry was answered"
        );
    }

    #[test]
    fn no_keychain_service_keeps_keys_in_memory_and_drops_the_record() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

    /// A key held only in memory (no keyring) is never a saved one: the next launch asks for
    /// it again, whether or not a keyring is running by then.
    #[test]
    fn a_key_held_until_quit_is_not_saved_across_a_launch() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let secrets = Secrets::opening(|| Err(OpenFailure::NoService));
        let mut reader = ReaderPrefs::default();
        drive(secrets.set(name(), SecretValue::new(KEY)))
            .expect("answers")
            .expect("memory takes it");
        assert!(settle(&secrets, &mut reader));
        assert!(reader.key_saved(Provider::OpenAi), "saved for this run");
        // the next launch reads the record back from the file
        let text = serde_json::to_string(&reader).expect("serializes");
        let mut reader: ReaderPrefs = serde_json::from_str(&text).expect("parses");
        at_launch(&mut reader, false);
        assert!(!reader.key_saved(Provider::OpenAi), "{text}");
    }

    /// A store that has no Secret Service until `up` says one started, and then keeps in `ring`.
    fn late_keyring() -> (Secrets, Arc<MemorySecretStore>, Arc<AtomicBool>) {
        let ring = Arc::new(MemorySecretStore::new());
        let up = Arc::new(AtomicBool::new(false));
        let (kept, started) = (ring.clone(), up.clone());
        let secrets = Secrets::opening(move || {
            if started.load(Ordering::SeqCst) {
                Ok(kept.clone())
            } else {
                Err(OpenFailure::NoService)
            }
        });
        (secrets, ring, up)
    }

    fn held(store: &impl SecretStore) -> Option<String> {
        drive(store.get(name()))
            .expect("answers")
            .expect("reads")
            .map(|v| v.expose().to_owned())
    }

    #[test]
    fn a_keyring_that_starts_later_takes_the_next_key_and_it_stays_saved() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let (secrets, ring, up) = late_keyring();
        assert_eq!(held(&secrets), None);
        assert_eq!(secrets.kept_in(), KeptIn::Session);
        up.store(true, Ordering::SeqCst);
        drive(secrets.set(name(), SecretValue::new(KEY)))
            .expect("answers")
            .expect("the keyring takes it");
        assert_eq!(secrets.kept_in(), KeptIn::Keychain);
        assert_eq!(held(&*ring).as_deref(), Some(KEY));
        let mut reader = ReaderPrefs::default();
        assert!(settle(&secrets, &mut reader));
        at_launch(&mut reader, false);
        assert!(reader.key_saved(Provider::OpenAi), "a saved key");
    }

    /// Switching stores with a key in memory would lose it, so it stays there until quit.
    #[test]
    fn a_key_already_in_memory_stays_there_when_a_keyring_starts() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let (secrets, ring, up) = late_keyring();
        drive(secrets.set(name(), SecretValue::new(KEY)))
            .expect("answers")
            .expect("memory takes it");
        up.store(true, Ordering::SeqCst);
        assert_eq!(held(&secrets).as_deref(), Some(KEY));
        assert_eq!(secrets.kept_in(), KeptIn::Session);
        assert_eq!(held(&*ring), None);
    }

    #[test]
    fn what_a_session_only_store_cannot_keep_is_not_in_the_record_at_load() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let mut reader = recorded();
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: "ada@example.test".into(),
            free: false,
        });
        at_launch(&mut reader, true);
        assert!(reader.key_hints.is_empty());
        assert_eq!(reader.chatgpt_signin, None);
        // A store that keeps keys leaves the record as it is.
        let mut reader = recorded();
        at_load(&mut reader);
        assert!(reader.key_saved(Provider::OpenAi));
    }

    /// A record from an older build with exactly one key and nothing in use: that provider is in
    /// use at load, on the record alone (no store is opened here).
    #[test]
    fn one_saved_key_and_nothing_in_use_is_adopted_at_load() {
        let _leaks = crate::leak_check::watch(&["sk-ant-0000", "sk-test-000000000000"]);
        let mut reader = recorded();
        assert_eq!(reader.provider, Provider::NotConnected);
        at_load(&mut reader);
        assert_eq!(reader.provider, Provider::OpenAi);
        assert_eq!(
            crate::delu_settings::in_use_provider(&reader),
            Some(Provider::OpenAi)
        );
        // a lone ChatGPT sign-in is set up too
        let mut reader = ReaderPrefs::default();
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: "ada@example.test".into(),
            free: false,
        });
        at_load(&mut reader);
        assert_eq!(reader.provider, Provider::ChatGpt);
        // what is in use is never replaced
        let mut reader = recorded();
        reader.set_key_hint(Provider::Anthropic, Some(key_hint_for("sk-ant-0000")));
        reader.pick_provider(Provider::Anthropic);
        at_load(&mut reader);
        assert_eq!(reader.provider, Provider::Anthropic);
    }

    /// The loads of a launch each read the file again, so what the first one puts in use must be
    /// in use after the next (the window's own): the 18 Dec 2026 update, from the real file.
    #[test]
    fn the_adopted_provider_survives_the_loads_that_follow_the_first() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let name = "key_state_adopt_every_load";
        let _root = delu_doc::app_dirs::reset_test_root(name);
        crate::settings::clear_prefs_for_test();
        let mut prefs = crate::settings::Preferences::default();
        prefs.reader = recorded();
        let file = crate::store::Store::settings_dir().join("preferences.json");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        std::fs::write(&file, serde_json::to_string(&prefs).expect("serializes")).expect("writes");
        crate::settings::launch_for_test();
        let in_use = || crate::delu_settings::in_use_provider(&crate::settings::prefs().reader);
        assert_eq!(
            in_use(),
            Some(Provider::OpenAi),
            "the first load of the launch"
        );
        crate::settings::load();
        assert_eq!(in_use(), Some(Provider::OpenAi), "a window's load");
        crate::settings::load();
        assert_eq!(in_use(), Some(Provider::OpenAi), "another folder's load");
    }

    /// Two set up and none in use: Delu never picks between providers itself.
    #[test]
    fn two_saved_keys_and_nothing_in_use_are_left_for_the_person_at_load() {
        let _leaks = crate::leak_check::watch(&["sk-ant-0000", "sk-test-000000000000"]);
        let mut reader = recorded();
        reader.set_key_hint(Provider::Anthropic, Some(key_hint_for("sk-ant-0000")));
        at_load(&mut reader);
        assert_eq!(reader.provider, Provider::NotConnected);
        assert_eq!(crate::delu_settings::in_use_provider(&reader), None);
        // a key and a sign-in are two as well
        let mut reader = recorded();
        reader.chatgpt_signin = Some(ChatGptSignIn {
            account: "ada@example.test".into(),
            free: false,
        });
        at_load(&mut reader);
        assert_eq!(reader.provider, Provider::NotConnected);
    }

    /// The loads of a launch each read the file again, so a record the first one drops has to be
    /// dropped from the file, or the window's own load brings it back (the web build, reloaded).
    /// A debug run shares its file with a release build and leaves that build's record alone.
    #[test]
    fn a_dropped_record_stays_dropped_through_the_loads_that_follow_the_first() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        let name = "key_state_drop_every_load";
        let _root = delu_doc::app_dirs::reset_test_root(name);
        let file = crate::store::Store::settings_dir().join("preferences.json");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder");
        for own_file in [true, false] {
            crate::settings::clear_prefs_for_test();
            let mut prefs = crate::settings::Preferences::default();
            prefs.reader = recorded();
            std::fs::write(&file, serde_json::to_string(&prefs).expect("serializes"))
                .expect("writes");
            set_session_only_at_load_for_test(true);
            set_record_file_is_own_for_test(own_file);
            crate::settings::launch_for_test();
            crate::settings::load();
            set_session_only_at_load_for_test(false);
            set_record_file_is_own_for_test(false);
            let written = std::fs::read_to_string(&file).expect("reads");
            assert_eq!(written.contains("reader.openai"), !own_file, "{written}");
            if own_file {
                let reader = crate::settings::prefs().reader;
                assert!(!reader.key_saved(Provider::OpenAi), "a window's load");
            }
        }
    }

    #[test]
    fn the_saved_file_of_a_session_only_run_drops_the_record_on_load() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        at_load(&mut reader);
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
        at_load(&mut reader);
        assert_eq!(reader.chatgpt_account(), None);
    }

    #[test]
    fn changes_that_change_nothing_are_not_changes() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

    // ---- the hold: one fact, every automatic caller

    fn choice_for(provider: Provider) -> Choice {
        Choice {
            provider,
            model: "m".into(),
            keyed: true,
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_kind: None,
            local_base: None,
        }
    }

    /// What an automatic caller does: asks the hold first, and only then reads the key. `None`
    /// is a caller that waited.
    fn automatic_read(
        hold: &KeyHold,
        source: &crate::delu_reader::provider::KeySource,
        now: u64,
    ) -> Option<bool> {
        if hold.held(now) {
            return None;
        }
        Some(drive(source.key()).expect("the store answers").is_ok())
    }

    const T0: u64 = 1_800_000_000_000;

    /// The reader's, the decision gate's and the graph's reads all go through the one
    /// `Secrets`, so the refusal is raised by whichever of them meets it first, and every
    /// automatic caller sees the one fact.
    fn two_callers() -> (
        Secrets,
        Arc<Flaky>,
        (KeyHold, crate::delu_reader::provider::KeySource),
        (KeyHold, crate::delu_reader::provider::KeySource),
    ) {
        let (secrets, flaky) = flaky_secrets();
        drive(flaky.set(name(), SecretValue::new(KEY)))
            .expect("the store answers")
            .expect("the seed lands");
        let c = choice_for(Provider::OpenAi);
        let make = || {
            (
                KeyHold::for_choice(&secrets, &c),
                crate::delu_reader::provider::KeySource::for_choice(&secrets, &c),
            )
        };
        let (reader, graph) = (make(), make());
        (secrets, flaky, reader, graph)
    }

    #[test]
    fn a_refusal_the_graph_meets_holds_the_reader_and_the_graph_for_ten_minutes() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (_secrets, flaky, (reader_hold, reader_src), (graph_hold, graph_src)) = two_callers();
        flaky.deny(true);
        // The graph's check goes first and meets the system prompt, refused.
        assert_eq!(automatic_read(&graph_hold, &graph_src, T0), Some(false));
        assert_eq!(flaky.reads(), 1);
        // Ten simulated minutes with a note saved every half minute: nobody asks again.
        for step in 1..=20_u64 {
            let now = T0 + step * 30_000;
            assert_eq!(
                automatic_read(&graph_hold, &graph_src, now),
                None,
                "graph at {now}"
            );
            assert_eq!(
                automatic_read(&reader_hold, &reader_src, now),
                None,
                "reader at {now}"
            );
        }
        assert_eq!(flaky.reads(), 1, "ten minutes sent no read");
    }

    #[test]
    fn a_refusal_the_reader_meets_holds_the_graph_too() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (_secrets, flaky, (reader_hold, reader_src), (graph_hold, graph_src)) = two_callers();
        flaky.deny(true);
        assert_eq!(automatic_read(&reader_hold, &reader_src, T0), Some(false));
        for step in 1..=20_u64 {
            let now = T0 + step * 30_000;
            assert_eq!(automatic_read(&graph_hold, &graph_src, now), None);
            assert_eq!(automatic_read(&reader_hold, &reader_src, now), None);
        }
        assert_eq!(flaky.reads(), 1);
    }

    #[test]
    fn a_press_that_is_answered_clears_the_hold_for_every_caller() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (secrets, flaky, (reader_hold, reader_src), (graph_hold, graph_src)) = two_callers();
        flaky.deny(true);
        assert_eq!(automatic_read(&graph_hold, &graph_src, T0), Some(false));
        assert!(secrets.keys().take_hold_changed(), "the hold rose");
        assert!(reader_hold.held(T0 + 1_000) && graph_hold.held(T0 + 1_000));
        // A person presses Check me (or Try again): it is never held back, and asks again. It
        // is refused again: the hold stays, and the system was asked once for the press.
        assert!(
            drive(reader_src.key()).expect("answers").is_err(),
            "the press was asked and refused again"
        );
        assert_eq!(flaky.reads(), 2);
        assert!(reader_hold.held(T0 + 2_000) && graph_hold.held(T0 + 2_000));
        // The person allows it this time: the press is answered and both callers are free.
        flaky.deny(false);
        assert!(drive(reader_src.key()).expect("answers").is_ok());
        assert!(secrets.keys().take_hold_changed(), "the hold ended");
        assert!(!reader_hold.held(T0 + 3_000), "the reader is free");
        assert!(!graph_hold.held(T0 + 3_000), "and so is the graph");
        assert_eq!(
            automatic_read(&graph_hold, &graph_src, T0 + 4_000),
            Some(true)
        );
    }

    #[test]
    fn a_new_key_or_a_sign_in_clears_the_hold() {
        let _leaks = crate::leak_check::watch(&["sk-new-key-000000", "sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (secrets, flaky, (reader_hold, reader_src), _) = two_callers();
        flaky.deny(true);
        assert_eq!(automatic_read(&reader_hold, &reader_src, T0), Some(false));
        assert!(reader_hold.held(T0 + 1));
        flaky.deny(false);
        // A key saved in Settings goes through the same store and ends the hold.
        drive(secrets.set(name(), SecretValue::new("sk-new-key-000000")))
            .expect("answers")
            .expect("the new key lands");
        assert!(!reader_hold.held(T0 + 2));
    }

    #[test]
    fn the_hold_is_per_credential_and_session_only() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (secrets, flaky, (openai, openai_src), _) = two_callers();
        let other = KeyHold::for_choice(&secrets, &choice_for(Provider::Anthropic));
        flaky.deny(true);
        assert_eq!(automatic_read(&openai, &openai_src, T0), Some(false));
        assert!(openai.held(T0 + 1));
        assert!(!other.held(T0 + 1), "another credential is not held");
        // A key the build provides reads no stored credential: never held.
        let mut built_in = choice_for(Provider::OpenAi);
        built_in.builtin_key = true;
        assert!(!KeyHold::for_choice(&secrets, &built_in).held(T0 + 1));
        // The hold lives in this session's memory and nowhere else: a new key state (a restart)
        // has none, and nothing about it is in the record.
        let (fresh, _) = flaky_secrets();
        assert!(!KeyHold::for_choice(&fresh, &choice_for(Provider::OpenAi)).held(T0 + 1));
        assert!(secrets.keys().take_changes().is_empty());
    }

    #[test]
    fn a_hold_nobody_ends_lapses_after_a_day_and_keeps_its_first_moment() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        crate::clock::set_unix_ms(T0);
        let (_secrets, flaky, (hold, src), _) = two_callers();
        flaky.deny(true);
        assert_eq!(automatic_read(&hold, &src, T0), Some(false));
        // A press refused again later does not move the moment the hold rose.
        crate::clock::set_unix_ms(T0 + 60_000);
        assert!(drive(src.key()).expect("answers").is_err());
        assert_eq!(hold.since(T0 + 61_000), Some(T0));
        assert!(hold.held(T0 + HOLD_MS - 1));
        assert!(!hold.held(T0 + HOLD_MS), "a day, not for ever");
    }
}
