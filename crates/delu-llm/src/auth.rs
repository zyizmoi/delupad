//! What signs one request: the credential, an endpoint override and extra headers.

use delu_ports::SecretValue;

/// The credential and endpoint for one provider call. `Debug` never shows a secret.
///
/// ```
/// use delu_llm::Auth;
/// let a = Auth::api_key("sk-test");
/// assert!(!format!("{a:?}").contains("sk-test"));
/// assert!(Auth::bearer("tok").bearer.is_some());
/// ```
#[derive(Clone, Debug, Default)]
pub struct Auth {
    /// API key (every provider except the ChatGPT plan).
    pub api_key: Option<SecretValue>,
    /// OAuth access token (the ChatGPT plan).
    pub bearer: Option<SecretValue>,
    /// Endpoint override.
    pub base_url: Option<String>,
    /// Extra HTTP headers, sent on every request.
    pub extra_headers: Vec<(String, String)>,
}

impl Auth {
    /// An API-key credential.
    pub fn api_key(key: impl Into<String>) -> Self {
        Self {
            api_key: Some(SecretValue::new(key)),
            ..Self::default()
        }
    }

    /// An OAuth bearer credential.
    pub fn bearer(token: impl Into<String>) -> Self {
        Self {
            bearer: Some(SecretValue::new(token)),
            ..Self::default()
        }
    }
}
