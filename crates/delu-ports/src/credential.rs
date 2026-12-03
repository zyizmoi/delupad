//! What is stored per provider: an API key or OAuth tokens, as one JSON secret.
//!
//! Rules (research-harness §6): one secret per provider, replaced as a whole when a refresh
//! token rotates; time comes in as an argument; nothing is read from environment variables.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{PortError, SecretStore, SecretValue};

/// A provider's credential.
///
/// `Debug` never shows a token or key, because [`SecretValue`] hides it.
///
/// ```
/// use delu_ports::{Credential, SecretValue};
/// let c = Credential::ApiKey(SecretValue::new("sk-ant-123"));
/// let json = c.to_secret()?;
/// assert_eq!(Credential::from_secret(&json)?, c);
/// assert!(!format!("{c:?}").contains("sk-ant"));
/// # Ok::<(), delu_ports::CredentialError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Credential {
    /// A key the user pasted.
    ApiKey(SecretValue),
    /// Tokens from a sign-in flow.
    OAuth(OAuthTokens),
}

/// Tokens from an OAuth sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthTokens {
    /// Short-lived access token.
    pub access: SecretValue,
    /// Refresh token. It rotates: store the new one with every refresh.
    pub refresh: SecretValue,
    /// When `access` stops working, in Unix seconds.
    pub expires_at_unix: u64,
    /// The client id the provider issued to this install.
    pub client_id: String,
    /// Granted scopes.
    pub scopes: Vec<String>,
}

impl OAuthTokens {
    /// Whether the access token is expired, or will be within `skew_secs`.
    ///
    /// `now_unix` is passed in: core code never reads a clock.
    ///
    /// ```
    /// use delu_ports::{OAuthTokens, SecretValue};
    /// let t = OAuthTokens {
    ///     access: SecretValue::new("a"), refresh: SecretValue::new("r"),
    ///     expires_at_unix: 1_000, client_id: "c".into(), scopes: vec![],
    /// };
    /// assert!(!t.is_expired(900, 60));
    /// assert!(t.is_expired(950, 60));
    /// ```
    #[must_use]
    pub fn is_expired(&self, now_unix: u64, skew_secs: u64) -> bool {
        now_unix.saturating_add(skew_secs) >= self.expires_at_unix
    }
}

/// Why a credential could not be stored or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CredentialError {
    /// The secret store failed.
    #[error(transparent)]
    Store(#[from] PortError),
    /// The stored secret is not a credential this version understands.
    #[error("stored credential is not valid: {0}")]
    Corrupt(String),
    /// The provider id is empty or has characters outside `a-z 0-9 . _ -`.
    #[error("invalid provider id {0:?}")]
    BadProvider(String),
}

/// The wire form. Its strings are wiped when it drops.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Wire {
    ApiKey {
        key: Zeroizing<String>,
    },
    Oauth {
        access: Zeroizing<String>,
        refresh: Zeroizing<String>,
        expires_at_unix: u64,
        client_id: String,
        #[serde(default)]
        scopes: Vec<String>,
    },
}

impl Credential {
    /// The credential as one JSON secret.
    ///
    /// # Errors
    /// [`CredentialError::Corrupt`] if JSON encoding fails (it does not for these types).
    pub fn to_secret(&self) -> Result<SecretValue, CredentialError> {
        let wire = match self {
            Self::ApiKey(k) => Wire::ApiKey {
                key: Zeroizing::new(k.expose().to_owned()),
            },
            Self::OAuth(t) => Wire::Oauth {
                access: Zeroizing::new(t.access.expose().to_owned()),
                refresh: Zeroizing::new(t.refresh.expose().to_owned()),
                expires_at_unix: t.expires_at_unix,
                client_id: t.client_id.clone(),
                scopes: t.scopes.clone(),
            },
        };
        let json = serde_json::to_string(&wire)
            .map(Zeroizing::new)
            .map_err(|e| CredentialError::Corrupt(e.to_string()))?;
        Ok(SecretValue::new(json.as_str()))
    }

    /// Reads a credential from the JSON written by [`Credential::to_secret`].
    ///
    /// # Errors
    /// [`CredentialError::Corrupt`] if the text is not a known credential. The message never
    /// contains the secret.
    pub fn from_secret(secret: &SecretValue) -> Result<Self, CredentialError> {
        // serde_json errors can quote input; report only the position.
        let wire: Wire = serde_json::from_str(secret.expose()).map_err(|e| {
            CredentialError::Corrupt(format!("line {} column {}", e.line(), e.column()))
        })?;
        Ok(match wire {
            Wire::ApiKey { key } => Self::ApiKey(SecretValue::new(key.as_str())),
            Wire::Oauth {
                access,
                refresh,
                expires_at_unix,
                client_id,
                scopes,
            } => Self::OAuth(OAuthTokens {
                access: SecretValue::new(access.as_str()),
                refresh: SecretValue::new(refresh.as_str()),
                expires_at_unix,
                client_id,
                scopes,
            }),
        })
    }
}

/// One credential per provider on top of any [`SecretStore`].
///
/// ```
/// use delu_ports::{Credential, MemorySecretStore, ProviderCredentials, SecretValue};
/// use futures::executor::block_on;
/// let creds = ProviderCredentials::new(MemorySecretStore::new());
/// assert!(block_on(creds.load("anthropic"))?.is_none());
/// block_on(creds.save("anthropic", &Credential::ApiKey(SecretValue::new("sk-1"))))?;
/// assert!(block_on(creds.load("anthropic"))?.is_some());
/// block_on(creds.forget("anthropic"))?;
/// assert!(block_on(creds.load("anthropic"))?.is_none());
/// # Ok::<(), delu_ports::CredentialError>(())
/// ```
#[derive(Debug, Clone)]
pub struct ProviderCredentials<S> {
    store: S,
}

impl<S: SecretStore> ProviderCredentials<S> {
    /// Wraps a secret store.
    pub fn new(store: S) -> Self {
        Self { store }
    }

    /// The key used in the underlying store for `provider`.
    ///
    /// # Errors
    /// [`CredentialError::BadProvider`] for an empty id or one with other characters than
    /// `a-z 0-9 . _ -`.
    pub fn key(provider: &str) -> Result<String, CredentialError> {
        let ok = !provider.is_empty()
            && provider
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if ok {
            Ok(format!("provider/{provider}"))
        } else {
            Err(CredentialError::BadProvider(provider.to_owned()))
        }
    }

    /// The saved credential for `provider`, if any.
    ///
    /// # Errors
    /// A store failure, a bad id, or [`CredentialError::Corrupt`].
    pub async fn load(&self, provider: &str) -> Result<Option<Credential>, CredentialError> {
        let key = Self::key(provider)?;
        match self.store.get(&key).await? {
            Some(secret) => Credential::from_secret(&secret).map(Some),
            None => Ok(None),
        }
    }

    /// Saves `credential` for `provider`, replacing any earlier one.
    ///
    /// # Errors
    /// A store failure or a bad id.
    pub async fn save(
        &self,
        provider: &str,
        credential: &Credential,
    ) -> Result<(), CredentialError> {
        let key = Self::key(provider)?;
        self.store.set(&key, credential.to_secret()?).await?;
        Ok(())
    }

    /// Removes the credential for `provider`. A missing one is not an error.
    ///
    /// # Errors
    /// A store failure or a bad id.
    pub async fn forget(&self, provider: &str) -> Result<(), CredentialError> {
        let key = Self::key(provider)?;
        self.store.delete(&key).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::MemorySecretStore;

    fn oauth() -> Credential {
        Credential::OAuth(OAuthTokens {
            access: SecretValue::new("acc-SECRET"),
            refresh: SecretValue::new("ref-SECRET"),
            expires_at_unix: 1_800_000_000,
            client_id: "client-1".into(),
            scopes: vec!["openid".into(), "offline_access".into()],
        })
    }

    #[test]
    fn both_kinds_round_trip_through_one_json_secret() {
        for c in [Credential::ApiKey(SecretValue::new("sk-1")), oauth()] {
            let secret = c.to_secret().unwrap();
            assert!(serde_json::from_str::<serde_json::Value>(secret.expose()).is_ok());
            assert_eq!(Credential::from_secret(&secret).unwrap(), c);
        }
    }

    #[test]
    fn debug_hides_every_token() {
        let shown = format!("{:?}", oauth());
        assert!(!shown.contains("SECRET"), "{shown}");
        assert!(shown.contains("client-1"));
    }

    #[test]
    fn corrupt_secrets_are_reported_without_the_text() {
        let err = Credential::from_secret(&SecretValue::new("sk-LEAK not json")).unwrap_err();
        assert!(matches!(err, CredentialError::Corrupt(_)));
        assert!(!err.to_string().contains("LEAK"));
        let unknown = SecretValue::new(r#"{"type":"mystery","key":"sk-LEAK"}"#);
        let err = Credential::from_secret(&unknown).unwrap_err();
        assert!(!err.to_string().contains("LEAK"));
    }

    #[test]
    fn expiry_uses_the_time_it_is_given() {
        let Credential::OAuth(t) = oauth() else {
            unreachable!()
        };
        assert!(!t.is_expired(1_799_999_000, 60));
        assert!(t.is_expired(1_799_999_950, 60));
        assert!(t.is_expired(u64::MAX, u64::MAX));
    }

    #[test]
    fn providers_are_independent_and_saves_replace() {
        let creds = ProviderCredentials::new(MemorySecretStore::new());
        block_on(creds.save("anthropic", &Credential::ApiKey(SecretValue::new("a")))).unwrap();
        block_on(creds.save("openai", &oauth())).unwrap();
        block_on(creds.save("anthropic", &Credential::ApiKey(SecretValue::new("b")))).unwrap();
        assert_eq!(
            block_on(creds.load("anthropic")).unwrap(),
            Some(Credential::ApiKey(SecretValue::new("b")))
        );
        block_on(creds.forget("anthropic")).unwrap();
        assert!(block_on(creds.load("anthropic")).unwrap().is_none());
        assert_eq!(block_on(creds.load("openai")).unwrap(), Some(oauth()));
    }

    #[test]
    fn bad_provider_ids_are_rejected() {
        let creds = ProviderCredentials::new(MemorySecretStore::new());
        for bad in ["", "A", "a/b", "a b", "../x"] {
            assert!(matches!(
                block_on(creds.load(bad)),
                Err(CredentialError::BadProvider(_))
            ));
        }
    }

    #[test]
    fn a_corrupt_stored_secret_surfaces_on_load() {
        let store = MemorySecretStore::new();
        block_on(store.set("provider/x", SecretValue::new("garbage"))).unwrap();
        let creds = ProviderCredentials::new(store);
        assert!(matches!(
            block_on(creds.load("x")),
            Err(CredentialError::Corrupt(_))
        ));
    }
}
