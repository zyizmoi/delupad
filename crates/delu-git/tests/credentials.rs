//! Credentials come from the secret store port. No real secrets, no network.

#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;
use std::sync::Mutex;

use delu_git::{Credentials, ssh_key_secret_key, token_secret_key};
use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};
use futures::executor::block_on;

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl SecretStore for Memory {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        let v = self
            .0
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .map(SecretValue::new);
        Box::pin(std::future::ready(Ok(v)))
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), value.expose().to_owned());
        Box::pin(std::future::ready(Ok(())))
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.0.lock().unwrap().remove(key);
        Box::pin(std::future::ready(Ok(())))
    }
}

struct Failing;

impl SecretStore for Failing {
    fn get<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(std::future::ready(Err(PortError::Io(
            "keychain locked".into(),
        ))))
    }
    fn set<'a>(&'a self, _: &'a str, _: SecretValue) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn delete<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

const URL: &str = "https://forge.example.org/me/notes.git";

#[test]
fn saved_secrets_are_picked_up_by_host_and_never_printed() {
    let store = Memory::default();
    block_on(store.set(
        &token_secret_key(URL),
        SecretValue::new("fake-token-for-tests"),
    ))
    .unwrap();
    block_on(store.set(
        &ssh_key_secret_key(URL),
        SecretValue::new("fake-key-for-tests"),
    ))
    .unwrap();
    let c = block_on(Credentials::from_store(&store, URL, "me")).unwrap();
    assert!(c.can_sign_in());
    let shown = format!("{c:?}");
    assert!(
        !shown.contains("fake-token") && !shown.contains("fake-key"),
        "{shown}"
    );
    assert!(shown.contains("<redacted>"));
}

#[test]
fn no_saved_secret_still_offers_the_agent() {
    let c = block_on(Credentials::from_store(&Memory::default(), URL, "me")).unwrap();
    assert!(c.can_sign_in());
    assert!(format!("{c:?}").contains("agent: true"));
}

#[test]
fn a_failing_store_is_an_error_with_a_plain_message() {
    let err = block_on(Credentials::from_store(&Failing, URL, "me")).unwrap_err();
    assert!(
        err.user_message().contains("sign-in"),
        "{}",
        err.user_message()
    );
}
