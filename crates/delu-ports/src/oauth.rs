//! The [`OAuthRedirect` port](OAuthRedirect): receives the browser redirect of an OAuth sign-in.
//!
//! Desktop adapters run a loopback listener (see `delu-native`); the core only sees this trait,
//! so it stays free of sockets.

use crate::{PortError, PortFuture};

/// The query parameters of the redirect request, in order of appearance and already
/// percent-decoded.
///
/// ```
/// use delu_ports::CallbackParams;
/// let p = CallbackParams::new(vec![("code".into(), "abc".into()), ("state".into(), "s".into())]);
/// assert_eq!(p.get("code"), Some("abc"));
/// assert_eq!(p.get("error"), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallbackParams {
    pairs: Vec<(String, String)>,
}

impl CallbackParams {
    /// Wraps decoded query pairs.
    #[must_use]
    pub fn new(pairs: Vec<(String, String)>) -> Self {
        Self { pairs }
    }

    /// The first value of `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// All pairs.
    #[must_use]
    pub fn pairs(&self) -> &[(String, String)] {
        &self.pairs
    }
}

/// A bound redirect endpoint. The listener is bound before the browser opens, so the redirect
/// can never be missed; [`OAuthRedirect::redirect_uri`] is the exact URI to register.
pub trait OAuthRedirect {
    /// The redirect URI, for example `http://127.0.0.1:1455/auth/callback`.
    fn redirect_uri(&self) -> &str;

    /// Waits for the one redirect request and returns its query parameters.
    ///
    /// # Errors
    /// [`PortError::Io`] on a timeout or socket failure.
    fn wait_for_callback(
        &self,
        timeout_ms: u64,
    ) -> PortFuture<'_, Result<CallbackParams, PortError>>;
}
