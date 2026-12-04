//! Design for the opt-in encrypted browser store, and the stub that stands in for it.
//!
//! # Design
//!
//! - **Default: session only.** The web build uses [`MemorySecretStore`](crate::MemorySecretStore).
//!   Keys vanish when the tab closes and are never written anywhere.
//! - **Opt-in "remember on this device".** The user picks a passphrase. A key is derived with
//!   PBKDF2-SHA256 (`WebCrypto` `deriveKey`, at least 600 000 iterations, random 16-byte salt)
//!   or Argon2id compiled to wasm, and used for AES-GCM with a fresh 12-byte nonce per write.
//!   Salt, nonce and ciphertext go into one `IndexedDB` object store, one record per key. The
//!   passphrase is never stored; after a reload the user types it again to unlock.
//! - **What it protects.** The disk and a copy of the browser profile. It does not protect against
//!   script injection in the page, which can read the key while it is unlocked. A non-extractable
//!   `CryptoKey` kept in `IndexedDB` without a passphrase would give the same weak guarantee, so
//!   it is not offered.
//! - **What it holds.** API keys only (`OpenRouter`, Anthropic, `OpenAI`). ChatGPT-plan OAuth tokens
//!   are never stored in a browser (their terms say to keep tokens out of browser storage), so
//!   that provider is desktop only.
//! - **Wiring.** The implementation lives in the web app (`platforms/web/secrets.js` plus a thin
//!   wasm-bindgen adapter), because `WebCrypto` and `IndexedDB` are only reachable from JS.
//!   Until it lands, [`EncryptedBrowserStore`] reports [`PortError::Unsupported`] on every call
//!   and the app falls back to the session store.

use crate::{PortError, PortFuture, SecretStore, SecretValue};

/// Stub for the passphrase-encrypted `IndexedDB` store. See the module docs for the design.
///
/// Every method returns [`PortError::Unsupported`].
///
/// ```
/// use delu_ports::{EncryptedBrowserStore, PortError, SecretStore};
/// let store = EncryptedBrowserStore::new();
/// let got = futures::executor::block_on(store.get("provider/openrouter"));
/// assert!(matches!(got, Err(PortError::Unsupported(_))));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncryptedBrowserStore;

impl EncryptedBrowserStore {
    /// The stub.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    fn unsupported<T>() -> Result<T, PortError> {
        Err(PortError::Unsupported(
            "the encrypted browser store is not built yet; keys last for the session only".into(),
        ))
    }
}

impl SecretStore for EncryptedBrowserStore {
    fn get<'a>(&'a self, _key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(std::future::ready(Self::unsupported()))
    }

    fn set<'a>(
        &'a self,
        _key: &'a str,
        _value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(std::future::ready(Self::unsupported()))
    }

    fn delete<'a>(&'a self, _key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(std::future::ready(Self::unsupported()))
    }
}
