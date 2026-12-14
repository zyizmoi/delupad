//! "Sign in with ChatGPT" plan usage: the OAuth helper (PKCE, authorize URL, token exchange and
//! refresh). This is auth, not an adapter: the access token it produces goes to the AI harness
//! as the bearer credential for the OpenAI Responses endpoint.
//!
//! Everything here is a pure request builder or response parser over `delu-ports` types, so it
//! is testable without a network. The loopback listener is [`crate::LoopbackRedirect`].
//!
//! Facts come from OpenAI's SIWC docs for open-source apps (read 2026-12-14; see
//! `docs/spec/specs/chatgpt-signin-conformance.md` for the requirement-by-requirement audit):
//! dynamic client registration with `dynamic_agent_client`, PKCE S256, a loopback redirect on
//! `127.0.0.1`, scope `chatgpt.tokens.use.direct` required, one-hour access tokens and rotating
//! 30-day refresh tokens, and ID-token validation against OpenAI's JWKS. The callback parameter
//! that carries the issued client id is `client_id`.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_ports::{CallbackParams, HttpMethod, HttpRequest, HttpResponse, SecretValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// OpenAI's issuer: the `iss` every ID token must carry.
pub const ISSUER: &str = "https://auth.openai.com";
/// The discovery document (issuer, endpoints, JWKS URI, revocation endpoint).
pub const DISCOVERY_URL: &str = "https://auth.openai.com/.well-known/openid-configuration";
/// OpenAI's signing keys for ID-token validation.
pub const JWKS_URL: &str = "https://auth.openai.com/.well-known/jwks.json";
/// Authorization endpoint.
pub const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
/// Token endpoint (code exchange and refresh).
pub const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
/// The `resource` parameter.
pub const RESOURCE: &str = "https://api.openai.com/v1";
/// Scopes requested at sign-in.
pub const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// The scope that actually authorises plan usage.
pub const REQUIRED_SCOPE: &str = "chatgpt.tokens.use.direct";
/// The client id used for the first sign-in; the callback returns the issued per-user id.
pub const DYNAMIC_CLIENT_ID: &str = "dynamic_agent_client";
/// The default loopback port.
pub const DEFAULT_PORT: u16 = 1455;
/// The redirect path.
pub const REDIRECT_PATH: &str = "/auth/callback";
/// Refresh this long before expiry.
pub const REFRESH_MARGIN_SECS: u64 = 120;

/// Why a sign-in step failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    /// The redirect carried an `error` parameter.
    #[error("sign-in was refused: {0}")]
    Refused(String),
    /// The redirect's `state` did not match: a forged or stale redirect.
    #[error("the sign-in response did not match this attempt")]
    StateMismatch,
    /// The redirect had no authorization code.
    #[error("the sign-in response had no code")]
    MissingCode,
    /// The token endpoint answered with an error status.
    #[error("the token endpoint returned status {0}")]
    Status(u16),
    /// The token reply could not be read.
    #[error("unreadable token reply: {0}")]
    Malformed(String),
    /// A PKCE verifier must be 43 to 128 unreserved characters.
    #[error("invalid PKCE verifier")]
    BadVerifier,
    /// The ID token did not validate (signature, issuer, audience, expiry or nonce).
    #[error("the ID token did not validate: {0}")]
    BadIdToken(String),
    /// A reauthorization callback named a different client id than the saved registration.
    #[error("the sign-in response named a different client")]
    ClientMismatch,
    /// A new-registration callback carried no issued client id.
    #[error("registration did not return a client id")]
    RegistrationIncomplete,
    /// The validated ID token belongs to a different account than the saved one.
    #[error("the sign-in returned a different account")]
    IdentityMismatch,
}

/// A PKCE verifier and its S256 challenge.
///
/// ```
/// use delu_native::chatgpt_auth::Pkce;
/// // RFC 7636 appendix B.
/// let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")?;
/// assert_eq!(p.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
/// # Ok::<(), delu_native::chatgpt_auth::AuthError>(())
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Pkce {
    verifier: SecretValue,
    challenge: String,
}

impl Pkce {
    /// From 32 random bytes (the caller supplies the randomness).
    pub fn from_random(bytes: [u8; 32]) -> Self {
        let verifier = URL_SAFE_NO_PAD.encode(bytes);
        let challenge = challenge_of(&verifier);
        Self {
            verifier: SecretValue::new(verifier),
            challenge,
        }
    }

    /// From an existing verifier.
    ///
    /// # Errors
    /// [`AuthError::BadVerifier`] unless it is 43 to 128 characters of `A-Za-z0-9-._~`.
    pub fn from_verifier(verifier: &str) -> Result<Self, AuthError> {
        let ok = (43..=128).contains(&verifier.len())
            && verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'));
        if !ok {
            return Err(AuthError::BadVerifier);
        }
        Ok(Self {
            verifier: SecretValue::new(verifier),
            challenge: challenge_of(verifier),
        })
    }

    /// The S256 challenge (sent in the authorize URL).
    pub fn challenge(&self) -> &str {
        &self.challenge
    }

    /// The verifier (sent in the token exchange). Keep it in memory only.
    pub fn verifier(&self) -> &str {
        self.verifier.expose()
    }
}

impl std::fmt::Debug for Pkce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkce")
            .field("challenge", &self.challenge)
            .finish_non_exhaustive()
    }
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Percent-encodes for a query or form value (RFC 3986 unreserved characters pass through).
///
/// ```
/// assert_eq!(delu_native::chatgpt_auth::pct_encode("a b&c/é"), "a%20b%26c%2F%C3%A9");
/// ```
pub fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", pct_encode(k), pct_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// A stable id for this install, `urn:uuid:<v4>`, from 16 random bytes. Generate once and keep.
///
/// ```
/// let id = delu_native::chatgpt_auth::new_host_id([7; 16]);
/// assert!(id.starts_with("urn:uuid:") && id.len() == 9 + 36);
/// assert_eq!(&id[9 + 14..9 + 15], "4");
/// ```
pub fn new_host_id(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Who is signing in.
#[derive(Clone, PartialEq, Eq)]
pub struct SignInConfig {
    /// The per-user client id issued on an earlier sign-in, if any.
    pub client_id: Option<String>,
    /// The stable id for this install (see [`new_host_id`]).
    pub ext_agent_host_id: String,
    /// Shown on the consent screen (new registrations only).
    pub agent_name_hint: String,
    /// The ID token retained from this account's last successful sign-in, sent as
    /// `id_token_hint` on reauthorization so the account selector is skipped. It may be
    /// expired; it identifies the account, not a session. Never shown or logged.
    pub id_token_hint: Option<SecretValue>,
    /// The account's saved email, sent as `login_hint` on reauthorization.
    pub login_hint: Option<String>,
}

impl std::fmt::Debug for SignInConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInConfig")
            .field("client_id", &self.client_id)
            .field("ext_agent_host_id", &self.ext_agent_host_id)
            .field("agent_name_hint", &self.agent_name_hint)
            .field("has_id_token_hint", &self.id_token_hint.is_some())
            .field("has_login_hint", &self.login_hint.is_some())
            .finish()
    }
}

impl SignInConfig {
    /// A config for this install, named "Delupad".
    pub fn new(ext_agent_host_id: impl Into<String>) -> Self {
        Self {
            client_id: None,
            ext_agent_host_id: ext_agent_host_id.into(),
            agent_name_hint: "Delupad".into(),
            id_token_hint: None,
            login_hint: None,
        }
    }
}

/// An authorize URL has been built and the loopback listener is waiting.
#[derive(Clone, PartialEq, Eq)]
pub struct PendingSignIn {
    /// Open this in the browser.
    pub authorize_url: String,
    pkce: Pkce,
    state: String,
    nonce: String,
    redirect_uri: String,
    client_id: String,
    ext_agent_host_id: String,
    is_new_registration: bool,
}

impl std::fmt::Debug for PendingSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The authorize URL can carry an `id_token_hint`; never print it.
        f.debug_struct("PendingSignIn")
            .field(
                "authorize_url",
                &redacted_authorize_url(&self.authorize_url),
            )
            .field("client_id", &self.client_id)
            .field("is_new_registration", &self.is_new_registration)
            .finish_non_exhaustive()
    }
}

/// The authorize URL with any `id_token_hint` value blanked, for logs and Debug output.
///
/// ```
/// let u = "https://auth.openai.com/api/accounts/authorize?id_token_hint=aaa.bbb.ccc&state=s";
/// let r = delu_native::chatgpt_auth::redacted_authorize_url(u);
/// assert!(!r.contains("aaa.bbb.ccc") && r.contains("state=s"));
/// ```
#[must_use]
pub fn redacted_authorize_url(url: &str) -> String {
    let Some((head, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let pairs: Vec<String> = query
        .split('&')
        .map(|kv| {
            if let Some((k, _)) = kv.split_once('=')
                && k == "id_token_hint"
            {
                "id_token_hint=<redacted>".to_owned()
            } else {
                kv.to_owned()
            }
        })
        .collect();
    format!("{head}?{}", pairs.join("&"))
}

/// Starts a sign-in. `redirect_uri` is [`OAuthRedirect::redirect_uri`](delu_ports::OAuthRedirect::redirect_uri)
/// of a listener that is already bound; `state` and `nonce` are random strings the caller makes.
///
/// ```
/// use delu_native::chatgpt_auth::*;
/// let cfg = SignInConfig::new(new_host_id([1; 16]));
/// let p = begin_sign_in(&cfg, "http://127.0.0.1:1455/auth/callback", Pkce::from_random([2; 32]), "st", "no");
/// assert!(p.authorize_url.starts_with(AUTHORIZE_URL));
/// assert!(p.authorize_url.contains("code_challenge_method=S256"));
/// assert!(p.authorize_url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback"));
/// ```
pub fn begin_sign_in(
    cfg: &SignInConfig,
    redirect_uri: &str,
    pkce: Pkce,
    state: &str,
    nonce: &str,
) -> PendingSignIn {
    let is_new_registration = cfg.client_id.is_none();
    let client_id = cfg
        .client_id
        .clone()
        .unwrap_or_else(|| DYNAMIC_CLIENT_ID.to_owned());
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", redirect_uri),
        ("scope", SCOPES),
        ("code_challenge", pkce.challenge()),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("nonce", nonce),
        ("resource", RESOURCE),
        // Required on every attempt, first registration and reauthorization alike: the
        // same stable host id for this host (SIWC sign-in §2).
        ("ext_agent_host_id", cfg.ext_agent_host_id.as_str()),
    ];
    if is_new_registration {
        pairs.push(("agent_name_hint", cfg.agent_name_hint.as_str()));
    } else {
        // Reauthorization: retained hints identify this account and skip the selector.
        if let Some(hint) = &cfg.id_token_hint {
            pairs.push(("id_token_hint", hint.expose()));
        }
        if let Some(login) = cfg.login_hint.as_deref().filter(|s| !s.is_empty()) {
            pairs.push(("login_hint", login));
        }
    }
    PendingSignIn {
        authorize_url: format!("{AUTHORIZE_URL}?{}", form(&pairs)),
        pkce,
        state: state.to_owned(),
        nonce: nonce.to_owned(),
        redirect_uri: redirect_uri.to_owned(),
        client_id,
        ext_agent_host_id: cfg.ext_agent_host_id.clone(),
        is_new_registration,
    }
}

/// The access and refresh tokens of a signed-in account. Serialise with
/// [`OAuthTokens::to_secret_json`] into one secret; keep only the refresh token on platforms
/// whose keychain is small.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthTokens {
    access: SecretValue,
    refresh: SecretValue,
    /// Unix seconds when the access token stops working.
    pub expires_at_unix: u64,
    /// Granted scopes.
    pub scopes: Vec<String>,
    /// The per-user client id to use for refreshes.
    pub client_id: String,
    /// The install id used at sign-in.
    pub ext_agent_host_id: String,
    /// The validated ID token's subject: the account identity. Empty until an ID token
    /// has been validated for this set (tokens saved before validation existed).
    pub subject: String,
    /// The validated ID token's email, when it carried one.
    pub email: Option<String>,
    /// When the token endpoint first allows a refresh, when it said so.
    pub earliest_refresh_at_unix: Option<u64>,
    id_token: Option<SecretValue>,
}

impl std::fmt::Debug for OAuthTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthTokens")
            .field("expires_at_unix", &self.expires_at_unix)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct StoredTokens {
    access: String,
    refresh: String,
    expires_at_unix: u64,
    scopes: Vec<String>,
    client_id: String,
    ext_agent_host_id: String,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    earliest_refresh_at_unix: Option<u64>,
}

impl OAuthTokens {
    /// The bearer token for the harness.
    pub fn access_token(&self) -> &SecretValue {
        &self.access
    }

    /// The refresh token.
    pub fn refresh_token(&self) -> &SecretValue {
        &self.refresh
    }

    /// The retained ID token, sent as `id_token_hint` on the next sign-in. Never shown.
    pub fn id_token(&self) -> Option<&SecretValue> {
        self.id_token.as_ref()
    }

    /// Records the validated identity from an ID token.
    pub fn set_identity(&mut self, subject: &str, email: Option<String>) {
        subject.clone_into(&mut self.subject);
        self.email = email;
    }

    /// True when the access token is expired or about to be (within [`REFRESH_MARGIN_SECS`]).
    ///
    /// ```
    /// use delu_native::chatgpt_auth::*;
    /// use delu_ports::HttpResponse;
    /// let body = br#"{"access_token":"a","refresh_token":"r","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}"#;
    /// let t = parse_token_response(&HttpResponse { status: 200, headers: vec![], body: body.to_vec() }, 1_000, "c", "h", None)?;
    /// assert!(!t.needs_refresh(1_000));
    /// assert!(t.needs_refresh(1_000 + 3_600 - 100));
    /// # Ok::<(), AuthError>(())
    /// ```
    pub fn needs_refresh(&self, now_unix: u64) -> bool {
        let due = now_unix.saturating_add(REFRESH_MARGIN_SECS) >= self.expires_at_unix;
        due && self
            .earliest_refresh_at_unix
            .is_none_or(|e| now_unix >= e || now_unix >= self.expires_at_unix)
    }

    /// True when the granted scopes include plan usage (`chatgpt.tokens.use.direct`):
    /// the account may share its ChatGPT plan. This granted scope, not any JWT plan
    /// claim, is the eligibility signal (spec §4.1): a Free account's identity grant
    /// omits it, and so does an Enterprise or Edu grant outside the SIWC plan set.
    ///
    /// ```
    /// use delu_native::chatgpt_auth::*;
    /// use delu_ports::HttpResponse;
    /// let granted = parse_token_response(&HttpResponse { status: 200, headers: vec![], body: br#"{"access_token":"a","refresh_token":"r","scope":"openid chatgpt.tokens.use.direct"}"#.to_vec() }, 0, "c", "h", None)?;
    /// assert!(granted.plan_eligible() && !granted.identity_only());
    /// let free = parse_token_response(&HttpResponse { status: 200, headers: vec![], body: br#"{"access_token":"a","refresh_token":"r","scope":"openid profile"}"#.to_vec() }, 0, "c", "h", None)?;
    /// assert!(!free.plan_eligible() && free.identity_only());
    /// # Ok::<(), AuthError>(())
    /// ```
    #[must_use]
    pub fn plan_eligible(&self) -> bool {
        self.scopes.iter().any(|s| s == REQUIRED_SCOPE)
    }

    /// True for an identity-only sign-in (no plan usage granted): the account is signed
    /// in, but no plan request may ever be attempted on it.
    #[must_use]
    pub fn identity_only(&self) -> bool {
        !self.plan_eligible()
    }

    /// Serialises to one JSON secret for the [`SecretStore`](delu_ports::SecretStore).
    pub fn to_secret_json(&self) -> SecretValue {
        let s = StoredTokens {
            access: self.access.expose().to_owned(),
            refresh: self.refresh.expose().to_owned(),
            expires_at_unix: self.expires_at_unix,
            scopes: self.scopes.clone(),
            client_id: self.client_id.clone(),
            ext_agent_host_id: self.ext_agent_host_id.clone(),
            id_token: self.id_token.as_ref().map(|v| v.expose().to_owned()),
            subject: self.subject.clone(),
            email: self.email.clone(),
            earliest_refresh_at_unix: self.earliest_refresh_at_unix,
        };
        SecretValue::new(serde_json::to_string(&s).unwrap_or_default())
    }

    /// Reads a secret written by [`OAuthTokens::to_secret_json`].
    ///
    /// # Errors
    /// [`AuthError::Malformed`] when the secret is not valid.
    pub fn from_secret_json(secret: &SecretValue) -> Result<Self, AuthError> {
        let s: StoredTokens = serde_json::from_str(secret.expose())
            .map_err(|e| AuthError::Malformed(e.to_string()))?;
        Ok(Self {
            access: SecretValue::new(s.access),
            refresh: SecretValue::new(s.refresh),
            expires_at_unix: s.expires_at_unix,
            scopes: s.scopes,
            client_id: s.client_id,
            ext_agent_host_id: s.ext_agent_host_id,
            subject: s.subject,
            email: s.email,
            earliest_refresh_at_unix: s.earliest_refresh_at_unix,
            id_token: s.id_token.map(SecretValue::new),
        })
    }
}

/// The issued client id the redirect may carry (`client_id`, per the sign-in guide §3).
fn issued_client_id(params: &CallbackParams) -> Option<String> {
    params
        .get("client_id")
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
}

impl PendingSignIn {
    /// The nonce this attempt sent: the returned ID token must carry the same value.
    #[must_use]
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// Whether this attempt registers a new client (`dynamic_agent_client`).
    #[must_use]
    pub fn is_new_registration(&self) -> bool {
        self.is_new_registration
    }

    /// Checks the redirect and builds the code-exchange request. Returns the request and the
    /// client id to exchange with: the issued id on a new registration, the saved id on
    /// reauthorization.
    ///
    /// # Errors
    /// [`AuthError::StateMismatch`] (checked first), [`AuthError::Refused`],
    /// [`AuthError::MissingCode`], [`AuthError::RegistrationIncomplete`] when a new
    /// registration returns no issued id, or [`AuthError::ClientMismatch`] when a
    /// reauthorization callback names a different client.
    pub fn exchange_request(
        &self,
        params: &CallbackParams,
    ) -> Result<(HttpRequest, String), AuthError> {
        if params.get("state") != Some(self.state.as_str()) {
            return Err(AuthError::StateMismatch);
        }
        if let Some(err) = params.get("error") {
            let detail = params.get("error_description").unwrap_or(err);
            return Err(AuthError::Refused(detail.chars().take(200).collect()));
        }
        let code = params
            .get("code")
            .filter(|c| !c.is_empty())
            .ok_or(AuthError::MissingCode)?;
        let client_id = if self.is_new_registration {
            match issued_client_id(params) {
                Some(id) if id != DYNAMIC_CLIENT_ID => id,
                _ => return Err(AuthError::RegistrationIncomplete),
            }
        } else {
            match issued_client_id(params) {
                Some(id) if id != self.client_id => return Err(AuthError::ClientMismatch),
                _ => self.client_id.clone(),
            }
        };
        let body = form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect_uri),
            ("client_id", &client_id),
            ("code_verifier", self.pkce.verifier()),
            ("resource", RESOURCE),
        ]);
        Ok((token_post(body), client_id))
    }

    /// The install id this sign-in used.
    pub fn ext_agent_host_id(&self) -> &str {
        &self.ext_agent_host_id
    }
}

fn token_post(body: String) -> HttpRequest {
    HttpRequest::new(HttpMethod::Post, TOKEN_URL)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(body.into_bytes())
        .timeout_ms(30_000)
}

/// The refresh request. Refresh tokens rotate: replace the stored tokens with the reply, and
/// never run two refreshes at once.
///
/// ```
/// use delu_native::chatgpt_auth::*;
/// use delu_ports::HttpResponse;
/// let body = br#"{"access_token":"a","refresh_token":"r","expires_in":3600}"#;
/// let t = parse_token_response(&HttpResponse { status: 200, headers: vec![], body: body.to_vec() }, 0, "cid", "host", None)?;
/// let req = refresh_request(&t);
/// let text = String::from_utf8_lossy(&req.body).into_owned();
/// assert!(text.contains("grant_type=refresh_token") && text.contains("client_id=cid"));
/// # Ok::<(), AuthError>(())
/// ```
pub fn refresh_request(tokens: &OAuthTokens) -> HttpRequest {
    token_post(form(&[
        ("grant_type", "refresh_token"),
        ("client_id", &tokens.client_id),
        ("refresh_token", tokens.refresh.expose()),
        ("resource", RESOURCE),
    ]))
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    earliest_refresh_at: Option<u64>,
}

/// Reads a token endpoint reply (code exchange or refresh). `previous` is the token set being
/// refreshed: its refresh token is kept when the reply omits one.
///
/// # Errors
/// [`AuthError::Status`] or [`AuthError::Malformed`]. A reply whose granted scopes omit
/// plan usage is still a sign-in: it stores as identity-only tokens (see
/// [`OAuthTokens::identity_only`]), never as a failed sign-in.
pub fn parse_token_response(
    resp: &HttpResponse,
    now_unix: u64,
    client_id: &str,
    ext_agent_host_id: &str,
    previous: Option<&OAuthTokens>,
) -> Result<OAuthTokens, AuthError> {
    if !resp.is_success() {
        return Err(AuthError::Status(resp.status));
    }
    let r: TokenReply =
        serde_json::from_slice(&resp.body).map_err(|e| AuthError::Malformed(e.to_string()))?;
    if r.access_token.is_empty() {
        return Err(AuthError::Malformed("empty access token".into()));
    }
    let refresh = r
        .refresh_token
        .filter(|t| !t.is_empty())
        .or_else(|| previous.map(|p| p.refresh.expose().to_owned()))
        .ok_or_else(|| AuthError::Malformed("no refresh token".into()))?;
    // A missing `scope` field means "as requested". A present scope list without plan
    // usage (a Free account's identity grant) parses fine and reads as identity-only.
    let scopes: Vec<String> = match r.scope {
        Some(s) => s.split_whitespace().map(str::to_owned).collect(),
        None => SCOPES.split_whitespace().map(str::to_owned).collect(),
    };
    let id_token = r
        .id_token
        .filter(|t| !t.is_empty())
        .map(SecretValue::new)
        .or_else(|| previous.and_then(|p| p.id_token.clone()));
    Ok(OAuthTokens {
        access: SecretValue::new(r.access_token),
        refresh: SecretValue::new(refresh),
        expires_at_unix: now_unix.saturating_add(r.expires_in.unwrap_or(3_600)),
        scopes,
        client_id: client_id.to_owned(),
        ext_agent_host_id: ext_agent_host_id.to_owned(),
        subject: previous.map_or_else(String::new, |p| p.subject.clone()),
        email: previous.and_then(|p| p.email.clone()),
        earliest_refresh_at_unix: r
            .earliest_refresh_at
            .or_else(|| previous.and_then(|p| p.earliest_refresh_at_unix)),
        id_token,
    })
}

/// The claims of a JWT, decoded without checking the signature. For display (account email) and
/// expiry only; never for trust.
///
/// ```
/// let claims = delu_native::chatgpt_auth::jwt_claims("e30.eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiYUBiLmMifQ.sig").unwrap();
/// assert_eq!(claims["email"], "a@b.c");
/// assert!(delu_native::chatgpt_auth::jwt_claims("not-a-jwt").is_none());
/// ```
pub fn jwt_claims(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The validated claims of an ID token: the only claims a caller may trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdTokenClaims {
    /// The account identity (`sub`).
    pub subject: String,
    /// The email claim, when present (requesting the scope does not guarantee it).
    pub email: Option<String>,
    /// Expiry, Unix seconds.
    pub expires_at_unix: u64,
}

/// OpenAI's published RSA signing keys, parsed from its JWKS document. Keys come only
/// from this document (fetched from [`JWKS_URL`]); a token header pointing at its own
/// key URL (`jku`, `x5u`) is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwkSet {
    keys: Vec<RsaKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RsaKey {
    kid: Option<String>,
    n: Vec<u8>,
    e: Vec<u8>,
}

/// How many keys one JWKS document may carry here (OpenAI publishes a handful).
const MAX_JWKS_KEYS: usize = 16;
/// Clock-skew tolerance for `exp`/`nbf`/`iat`, in seconds (small, per the website guide).
const CLOCK_LEEWAY_SECS: u64 = 30;

#[derive(Deserialize)]
struct JwkReply {
    #[serde(default)]
    keys: Vec<JwkKey>,
}

#[derive(Deserialize)]
struct JwkKey {
    #[serde(default)]
    kid: Option<String>,
    #[serde(default)]
    kty: Option<String>,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
}

fn b64url_decode(s: &str) -> Result<Vec<u8>, AuthError> {
    URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(|_| AuthError::BadIdToken("unreadable base64url".into()))
}

impl JwkSet {
    /// Parses a JWKS JSON document, keeping RSA keys only (at most [`MAX_JWKS_KEYS`]).
    ///
    /// # Errors
    /// [`AuthError::Malformed`] when the document is not a JWKS or carries no RSA key.
    pub fn from_json(json: &str) -> Result<Self, AuthError> {
        let reply: JwkReply =
            serde_json::from_str(json).map_err(|e| AuthError::Malformed(e.to_string()))?;
        let mut keys = Vec::new();
        for k in reply.keys {
            if keys.len() >= MAX_JWKS_KEYS {
                break;
            }
            if k.kty.as_deref() != Some("RSA") {
                continue;
            }
            let (Some(n), Some(e)) = (k.n, k.e) else {
                continue;
            };
            let (Ok(n), Ok(e)) = (b64url_decode(&n), b64url_decode(&e)) else {
                continue;
            };
            if n.is_empty() || e.is_empty() {
                continue;
            }
            keys.push(RsaKey { kid: k.kid, n, e });
        }
        if keys.is_empty() {
            return Err(AuthError::Malformed("no RSA keys".into()));
        }
        Ok(Self { keys })
    }

    /// True when this set holds the key an ID token names: its `kid` is present, or it
    /// carries no `kid` and this set holds exactly one key (the same rule
    /// [`verify_id_token`](Self::verify_id_token) applies). False for an unreadable
    /// header. Callers refetch the JWKS once when this is false, in case the issuer
    /// rotated its keys since the cached copy was fetched; the header is only parsed,
    /// never trusted.
    #[must_use]
    pub fn has_key_for(&self, token: &str) -> bool {
        let Some(header_b64) = token.split('.').next() else {
            return false;
        };
        let Ok(bytes) = b64url_decode(header_b64) else {
            return false;
        };
        let Ok(header) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return false;
        };
        match header.get("kid").and_then(|v| v.as_str()) {
            Some(kid) => self.keys.iter().any(|k| k.kid.as_deref() == Some(kid)),
            None => self.keys.len() == 1,
        }
    }

    /// Verifies an ID token: RS256 signature against this set, issuer, audience (the
    /// issued client id), expiry, and the nonce saved for the attempt. Returns the
    /// validated claims.
    ///
    /// # Errors
    /// [`AuthError::BadIdToken`] on any failed check.
    pub fn verify_id_token(
        &self,
        token: &str,
        issuer: &str,
        audience: &str,
        expected_nonce: Option<&str>,
        now_unix: u64,
    ) -> Result<IdTokenClaims, AuthError> {
        let bad = |m: &str| AuthError::BadIdToken(m.to_owned());
        let mut parts = token.split('.');
        let (header_b64, payload_b64, signature_b64) =
            match (parts.next(), parts.next(), parts.next()) {
                (Some(h), Some(p), Some(s)) if parts.next().is_none() => (h, p, s),
                _ => return Err(bad("not a three-part JWT")),
            };
        let header: serde_json::Value =
            serde_json::from_slice(&b64url_decode(header_b64)?).map_err(|_| bad("bad header"))?;
        if header.get("alg").and_then(|v| v.as_str()) != Some("RS256") {
            return Err(bad("not RS256"));
        }
        // Keys come from the issuer's JWKS only, never from token-supplied URLs.
        if header.get("jku").is_some() || header.get("x5u").is_some() {
            return Err(bad("token-supplied key URL"));
        }
        let kid = header.get("kid").and_then(|v| v.as_str());
        let key = match kid {
            Some(kid) => self.keys.iter().find(|k| k.kid.as_deref() == Some(kid)),
            None if self.keys.len() == 1 => self.keys.first(),
            None => None,
        }
        .ok_or_else(|| bad("unknown key"))?;
        let signature = b64url_decode(signature_b64)?;
        let signing_input = format!("{header_b64}.{payload_b64}");
        let components = ring::signature::RsaPublicKeyComponents {
            n: key.n.as_slice(),
            e: key.e.as_slice(),
        };
        components
            .verify(
                &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                signing_input.as_bytes(),
                &signature,
            )
            .map_err(|_| bad("signature"))?;
        let claims: serde_json::Value =
            serde_json::from_slice(&b64url_decode(payload_b64)?).map_err(|_| bad("bad claims"))?;
        if claims.get("iss").and_then(|v| v.as_str()) != Some(issuer) {
            return Err(bad("issuer"));
        }
        let audience_ok = match claims.get("aud") {
            Some(serde_json::Value::String(a)) => a == audience,
            Some(serde_json::Value::Array(list)) => {
                list.iter().any(|v| v.as_str() == Some(audience))
            }
            _ => false,
        };
        if !audience_ok {
            return Err(bad("audience"));
        }
        let exp = claims
            .get("exp")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| bad("expiry"))?;
        if exp.saturating_add(CLOCK_LEEWAY_SECS) < now_unix {
            return Err(bad("expired"));
        }
        if let Some(nbf) = claims.get("nbf").and_then(serde_json::Value::as_u64)
            && nbf > now_unix.saturating_add(CLOCK_LEEWAY_SECS)
        {
            return Err(bad("not yet valid"));
        }
        if let Some(iat) = claims.get("iat").and_then(serde_json::Value::as_u64)
            && iat > now_unix.saturating_add(CLOCK_LEEWAY_SECS)
        {
            return Err(bad("issued in the future"));
        }
        if let Some(expected) = expected_nonce
            && claims.get("nonce").and_then(|v| v.as_str()) != Some(expected)
        {
            return Err(bad("nonce"));
        }
        let subject = claims
            .get("sub")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| bad("subject"))?
            .to_owned();
        Ok(IdTokenClaims {
            subject,
            email: claims
                .get("email")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            expires_at_unix: exp,
        })
    }
}

/// A GET for the JWKS document at `url`.
#[must_use]
pub fn jwks_request(url: &str) -> HttpRequest {
    HttpRequest::new(HttpMethod::Get, url)
        .header("accept", "application/json")
        .timeout_ms(15_000)
}

/// A GET for the discovery document ([`DISCOVERY_URL`]).
#[must_use]
pub fn discovery_request() -> HttpRequest {
    jwks_request(DISCOVERY_URL)
}

/// The `revocation_endpoint` of a discovery document.
///
/// # Errors
/// [`AuthError::Malformed`] when the document carries none.
pub fn parse_revocation_endpoint(discovery_json: &str) -> Result<String, AuthError> {
    let doc: serde_json::Value =
        serde_json::from_str(discovery_json).map_err(|e| AuthError::Malformed(e.to_string()))?;
    doc.get("revocation_endpoint")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| AuthError::Malformed("no revocation_endpoint".into()))
}

/// The session-revocation request for sign-out: form POST of the refresh token, its
/// type hint, and the issued client id, to the discovery `revocation_endpoint`. An
/// empty HTTP 200 (even for an already-invalid token) is success.
#[must_use]
pub fn revocation_request(endpoint: &str, tokens: &OAuthTokens) -> HttpRequest {
    HttpRequest::new(HttpMethod::Post, endpoint)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(
            form(&[
                ("token", tokens.refresh.expose()),
                ("token_type_hint", "refresh_token"),
                ("client_id", &tokens.client_id),
            ])
            .into_bytes(),
        )
        .timeout_ms(15_000)
}

/// The machine-readable OAuth error code of a token-endpoint reply, when it carries one
/// (`error` as a string, `error.code`, or a top-level `code`).
#[must_use]
pub fn oauth_error_code(resp: &HttpResponse) -> Option<String> {
    let doc: serde_json::Value = serde_json::from_slice(&resp.body).ok()?;
    let code = match doc.get("error") {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(obj) => obj.get("code").and_then(|v| v.as_str()).map(str::to_owned),
        None => doc.get("code").and_then(|v| v.as_str()).map(str::to_owned),
    }?;
    let code = code.trim().chars().take(100).collect::<String>();
    if code.is_empty() { None } else { Some(code) }
}

/// True when a refresh error code means the refresh token can never work again:
/// clear the stored tokens and sign in again (errors-and-recovery guide).
#[must_use]
pub fn is_unusable_refresh_code(code: &str) -> bool {
    matches!(
        code,
        "invalid_grant"
            | "invalid_refresh_token"
            | "token_expired"
            | "refresh_token_expired"
            | "refresh_token_invalidated"
            | "refresh_token_reused"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }

    fn params(pairs: &[(&str, &str)]) -> CallbackParams {
        CallbackParams::new(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    fn pending(client: Option<&str>) -> PendingSignIn {
        let mut cfg = SignInConfig::new("urn:uuid:host");
        cfg.client_id = client.map(str::to_owned);
        begin_sign_in(
            &cfg,
            "http://127.0.0.1:1455/auth/callback",
            Pkce::from_random([9; 32]),
            "state-1",
            "nonce-1",
        )
    }

    const OK_BODY: &str = r#"{"access_token":"acc","refresh_token":"ref","expires_in":3600,"scope":"openid offline_access chatgpt.tokens.use.direct","id_token":"x"}"#;

    #[test]
    fn pkce_matches_rfc_vector_and_random_is_valid() {
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap();
        assert_eq!(p.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let r = Pkce::from_random([0xAB; 32]);
        assert_eq!(r.verifier().len(), 43);
        assert!(Pkce::from_verifier(r.verifier()).is_ok());
        assert_eq!(
            Pkce::from_verifier(r.verifier()).unwrap().challenge(),
            r.challenge()
        );
        assert_ne!(
            Pkce::from_random([1; 32]).challenge(),
            Pkce::from_random([2; 32]).challenge()
        );
        assert!(!format!("{r:?}").contains(r.verifier()));
    }

    #[test]
    fn rejects_bad_verifiers() {
        for bad in [
            "",
            "short",
            &"a".repeat(129),
            &format!("{}!", "a".repeat(50)),
            &format!("{} ", "a".repeat(50)),
        ] {
            assert_eq!(
                Pkce::from_verifier(bad),
                Err(AuthError::BadVerifier),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn percent_encoding() {
        assert_eq!(pct_encode("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(pct_encode(" +/?=&%\u{e9}"), "%20%2B%2F%3F%3D%26%25%C3%A9");
        assert_eq!(pct_encode(""), "");
    }

    #[test]
    fn host_id_is_a_v4_uuid_urn() {
        let id = new_host_id([0xFF; 16]);
        assert_eq!(id.len(), 45);
        assert_eq!(&id[9 + 14..9 + 15], "4");
        assert!(matches!(&id[9 + 19..9 + 20], "8" | "9" | "a" | "b"));
        assert_ne!(new_host_id([1; 16]), new_host_id([2; 16]));
    }

    #[test]
    fn first_sign_in_url_has_every_documented_parameter() {
        let p = pending(None);
        let u = &p.authorize_url;
        for needle in [
            "response_type=code",
            "client_id=dynamic_agent_client",
            "code_challenge_method=S256",
            "state=state-1",
            "nonce=nonce-1",
            "resource=https%3A%2F%2Fapi.openai.com%2Fv1",
            "ext_agent_host_id=urn%3Auuid%3Ahost",
            "agent_name_hint=Delupad",
            "chatgpt.tokens.use.direct",
        ] {
            assert!(u.contains(needle), "{needle} in {u}");
        }
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback"));
        assert!(!u.contains("localhost"));
    }

    #[test]
    fn later_sign_in_uses_the_issued_client_and_skips_registration_fields() {
        let u = pending(Some("client-9")).authorize_url;
        assert!(u.contains("client_id=client-9"));
        // The host id is required on reauthorization too; only the name hint is skipped.
        assert!(u.contains("ext_agent_host_id=urn%3Auuid%3Ahost"), "{u}");
        assert!(!u.contains("agent_name_hint"));
    }

    #[test]
    fn reauthorization_sends_retained_hints() {
        let mut cfg = SignInConfig::new("urn:uuid:host");
        cfg.client_id = Some("client-9".into());
        cfg.id_token_hint = Some(SecretValue::new("tok.en.sig"));
        cfg.login_hint = Some("ada@example.test".into());
        let u = begin_sign_in(
            &cfg,
            "http://127.0.0.1:1455/auth/callback",
            Pkce::from_random([3; 32]),
            "st",
            "no",
        )
        .authorize_url;
        assert!(u.contains("id_token_hint=tok.en.sig"), "{u}");
        assert!(u.contains("login_hint=ada%40example.test"), "{u}");
        assert!(!u.contains("agent_name_hint"));
        // Debug never prints the retained token.
        let p = begin_sign_in(
            &cfg,
            "http://127.0.0.1:1455/auth/callback",
            Pkce::from_random([3; 32]),
            "st",
            "no",
        );
        assert!(!format!("{p:?}").contains("tok.en.sig"));
        assert!(!format!("{cfg:?}").contains("tok.en.sig"));
    }

    #[test]
    fn exchange_request_is_a_form_post_with_the_verifier() {
        let p = pending(None);
        let (req, client) = p
            .exchange_request(&params(&[
                ("code", "c0de"),
                ("state", "state-1"),
                ("client_id", "issued-1"),
            ]))
            .unwrap();
        assert_eq!(client, "issued-1");
        assert_eq!(req.url, TOKEN_URL);
        assert_eq!(
            req.header_value("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        let body = String::from_utf8(req.body.clone()).unwrap();
        for needle in [
            "grant_type=authorization_code",
            "code=c0de",
            "client_id=issued-1",
            "resource=https%3A%2F%2Fapi.openai.com%2Fv1",
        ] {
            assert!(body.contains(needle), "{needle}");
        }
        assert!(body.contains(&format!("code_verifier={}", p.pkce.verifier())));
        // A new registration without an issued client id is incomplete, never the
        // dynamic entrypoint saved as a registration.
        assert_eq!(
            p.exchange_request(&params(&[("code", "x"), ("state", "state-1")]))
                .unwrap_err(),
            AuthError::RegistrationIncomplete
        );
        assert_eq!(
            p.exchange_request(&params(&[
                ("code", "x"),
                ("state", "state-1"),
                ("client_id", DYNAMIC_CLIENT_ID),
            ]))
            .unwrap_err(),
            AuthError::RegistrationIncomplete
        );
    }

    #[test]
    fn reauthorization_callback_client_rules() {
        let p = pending(Some("client-9"));
        // No client id in the callback: keep the saved registration.
        let (_, c) = p
            .exchange_request(&params(&[("code", "x"), ("state", "state-1")]))
            .unwrap();
        assert_eq!(c, "client-9");
        // The same client id: fine.
        let (_, c) = p
            .exchange_request(&params(&[
                ("code", "x"),
                ("state", "state-1"),
                ("client_id", "client-9"),
            ]))
            .unwrap();
        assert_eq!(c, "client-9");
        // A different client id: rejected, never substituted for the registration.
        assert_eq!(
            p.exchange_request(&params(&[
                ("code", "x"),
                ("state", "state-1"),
                ("client_id", "other-1"),
            ]))
            .unwrap_err(),
            AuthError::ClientMismatch
        );
    }

    #[test]
    fn redirect_validation() {
        let p = pending(None);
        assert_eq!(
            p.exchange_request(&params(&[("code", "c"), ("state", "other")]))
                .unwrap_err(),
            AuthError::StateMismatch
        );
        assert_eq!(
            p.exchange_request(&params(&[("code", "c")])).unwrap_err(),
            AuthError::StateMismatch
        );
        assert_eq!(
            p.exchange_request(&params(&[("state", "state-1")]))
                .unwrap_err(),
            AuthError::MissingCode
        );
        assert_eq!(
            p.exchange_request(&params(&[("state", "state-1"), ("code", "")]))
                .unwrap_err(),
            AuthError::MissingCode
        );
        let denied = p.exchange_request(&params(&[
            ("error", "access_denied"),
            ("error_description", "User said no"),
            ("state", "state-1"),
        ]));
        assert_eq!(
            denied.unwrap_err(),
            AuthError::Refused("User said no".into())
        );
        // State is validated before the error is honoured.
        assert_eq!(
            p.exchange_request(&params(&[("error", "x")])).unwrap_err(),
            AuthError::StateMismatch
        );
    }

    #[test]
    fn token_reply_becomes_tokens() {
        let t = parse_token_response(&resp(200, OK_BODY), 1_000, "cid", "host", None).unwrap();
        assert_eq!(t.access_token().expose(), "acc");
        assert_eq!(t.refresh_token().expose(), "ref");
        assert_eq!(t.expires_at_unix, 4_600);
        assert_eq!(t.client_id, "cid");
        assert!(t.scopes.contains(&REQUIRED_SCOPE.to_owned()));
        assert!(!t.needs_refresh(1_000));
        assert!(t.needs_refresh(4_600 - REFRESH_MARGIN_SECS));
        assert!(t.needs_refresh(u64::MAX), "saturates");
        let d = format!("{t:?}");
        assert!(!d.contains("acc") && !d.contains("ref\""));
    }

    #[test]
    fn identity_only_grant_parses_and_status_and_junk_are_errors() {
        // A Free identity grant (no plan scope) is a sign-in, not an error: it stores
        // as identity-only so Settings can show the Free state (review B2).
        let no_scope = r#"{"access_token":"a","refresh_token":"r","scope":"openid profile"}"#;
        let free = parse_token_response(&resp(200, no_scope), 0, "c", "h", None).unwrap();
        assert!(free.identity_only() && !free.plan_eligible());
        assert_eq!(free.scopes, ["openid", "profile"]);
        assert_eq!(
            parse_token_response(&resp(400, "{}"), 0, "c", "h", None).unwrap_err(),
            AuthError::Status(400)
        );
        for bad in [
            "",
            "null",
            "{}",
            r#"{"access_token":""}"#,
            r#"{"access_token":"a"}"#,
        ] {
            assert!(
                matches!(
                    parse_token_response(&resp(200, bad), 0, "c", "h", None),
                    Err(AuthError::Malformed(_))
                ),
                "{bad:?}"
            );
        }
        // No scope field: treated as the requested scopes.
        let t = parse_token_response(
            &resp(200, r#"{"access_token":"a","refresh_token":"r"}"#),
            0,
            "c",
            "h",
            None,
        )
        .unwrap();
        assert_eq!(t.expires_at_unix, 3_600);
    }

    #[test]
    fn refresh_rotates_or_keeps_the_refresh_token() {
        let first = parse_token_response(&resp(200, OK_BODY), 0, "cid", "host", None).unwrap();
        let req = refresh_request(&first);
        let body = String::from_utf8(req.body).unwrap();
        assert!(
            body.contains("grant_type=refresh_token")
                && body.contains("refresh_token=ref")
                && body.contains("client_id=cid")
        );
        let rotated = r#"{"access_token":"acc2","refresh_token":"ref2","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}"#;
        let t2 =
            parse_token_response(&resp(200, rotated), 10_000, "cid", "host", Some(&first)).unwrap();
        assert_eq!(
            (t2.access_token().expose(), t2.refresh_token().expose()),
            ("acc2", "ref2")
        );
        let kept = r#"{"access_token":"acc3","expires_in":60,"scope":"chatgpt.tokens.use.direct"}"#;
        let t3 = parse_token_response(&resp(200, kept), 0, "cid", "host", Some(&first)).unwrap();
        assert_eq!(t3.refresh_token().expose(), "ref");
    }

    #[test]
    fn tokens_round_trip_through_one_secret() {
        let t = parse_token_response(&resp(200, OK_BODY), 5, "cid", "host", None).unwrap();
        let secret = t.to_secret_json();
        assert_eq!(OAuthTokens::from_secret_json(&secret).unwrap(), t);
        assert!(matches!(
            OAuthTokens::from_secret_json(&SecretValue::new("nope")),
            Err(AuthError::Malformed(_))
        ));
    }

    // The RFC 7515 Appendix A.2 RSA key (a published test vector, not a credential):
    // its private components sign the tokens these tests verify.
    const TEST_N: &str = "ofgWCuLjybRlzo0tZWJjNiuSfb4p4fAkd_wWJcyQoTbji9k0l8W26mPddxHmfHQp-Vaw-4qPCJrcS2mJPMEzP1Pt0Bm4d4QlL-yRT-SFd2lZS-pCgNMsD1W_YpRPEwOWvG6b32690r2jZ47soMZo9wGzjb_7OMg0LOL-bSf63kpaSHSXndS5z5rexMdbBYUsLA9e-KXBdQOS-UTo7WTBEMa2R2CapHg665xsmtdVMTBQY4uDZlxvb3qCo5ZwKh9kG4LT6_I5IhlJH7aGhyxXFvUK-DWNmoudF8NAco9_h9iaGNj8q2ethFkMLs91kzk2PAcDTW9gb54h4FRWyuXpoQ";
    const TEST_D: &str = "Eq5xpGnNCivDflJsRQBXHx1hdR1k6Ulwe2JZD50LpXyWPEAeP88vLNO97IjlA7_GQ5sLKMgvfTeXZx9SE-7YwVol2NXOoAJe46sui395IW_GO-pWJ1O0BkTGoVEn2bKVRUCgu-GjBVaYLU6f3l9kJfFNS3E0QbVdxzubSu3Mkqzjkn439X0M_V51gfpRLI9JYanrC4D4qAdGcopV_0ZHHzQlBjudU2QvXt4ehNYTCBr6XCLQUShb1juUO1ZdiYoFaFQT5Tw8bGUl_x_jTj3ccPDVZFD9pIuhLhBOneufuBiB4cS98l2SR_RQyGWSeWjnczT0QU91p1DhOVRuOopznQ";
    const TEST_P: &str = "4BzEEOtIpmVdVEZNCqS7baC4crd0pqnRH_5IB3jw3bcxGn6QLvnEtfdUdiYrqBdss1l58BQ3KhooKeQTa9AB0Hw_Py5PJdTJNPY8cQn7ouZ2KKDcmnPGBY5t7yLc1QlQ5xHdwW1VhvKn-nXqhJTBgIPgtldC-KDV5z-y2XDwGUc";
    const TEST_Q: &str = "uQPEfgmVtjL0Uyyx88GZFF1fOunH3-7cepKmtH4pxhtCoHqpWmT8YAmZxaewHgHAjLYsp1ZSe7zFYHj7C6ul7TjeLQeZD_YwD66t62wDmpe_HlB-TnBA-njbglfIsRLtXlnDzQkv5dTltRJ11BKBBypeeF6689rjcJIDEz9RWdc";
    const TEST_DP: &str = "BwKfV3Akq5_MFZDFZCnW-wzl-CCo83WoZvnLQwCTeDv8uzluRSnm71I3QCLdhrqE2e9YkxvuxdBfpT_PI7Yz-FOKnu1R6HsJeDCjn12Sk3vmAktV2zb34MCdy7cpdTh_YVr7tss2u6vneTwrA86rZtu5Mbr1C1XsmvkxHQAdYo0";
    const TEST_DQ: &str = "h_96-mK1R_7glhsum81dZxjTnYynPbZpHziZjeeHcXYsXaaMwkOlODsWa7I9xXDoRwbKgB719rrmI2oKr6N3Do9U0ajaHF-NKJnwgjMd2w9cjz3_-kyNlxAr2v4IKhGNpmM5iIgOS1VZnOZ68m6_pbLBSp3nssTdlqvd0tIiTHU";
    const TEST_QI: &str = "IYd7DHOhrWvxkwPQsRM2tOgrjbcrfvtQJipd-DlcxyVuuM9sQLdgjVk2oy26F0EmpScGLq2MowX7fhd_QJQ3ydy5cY7YIBi87w93IKLEdfnbJtoOPLUW0ITrJReOgo1cq9SbsxYawBgfp_gh6A5603k2-ZQwVK0JKSHuLFkuQ3U";

    fn test_jwks() -> JwkSet {
        JwkSet::from_json(&format!(
            r#"{{"keys":[{{"kty":"RSA","kid":"test-1","n":"{TEST_N}","e":"AQAB"}}]}}"#
        ))
        .unwrap()
    }

    // RSAPrivateKey DER (RFC 8017 A.1.2): SEQUENCE of INTEGERs, built by hand
    // because ring does not export its component-wise key constructor. Test lengths
    // are DER lengths of a 2048-bit key, far below any truncation.
    #[allow(clippy::cast_possible_truncation)]
    fn der_len(len: usize, out: &mut Vec<u8>) {
        if len < 128 {
            out.push(len as u8);
        } else if len < 256 {
            out.push(0x81);
            out.push(len as u8);
        } else {
            out.push(0x82);
            out.push((len >> 8) as u8);
            out.push(len as u8);
        }
    }

    fn der_int(bytes: &[u8], out: &mut Vec<u8>) {
        let body: &[u8] = if bytes.first().is_some_and(|b| b & 0x80 != 0) {
            let mut padded = vec![0u8];
            padded.extend_from_slice(bytes);
            out.push(0x02);
            der_len(padded.len(), out);
            out.extend_from_slice(&padded);
            return;
        } else {
            bytes
        };
        out.push(0x02);
        der_len(body.len(), out);
        out.extend_from_slice(body);
    }

    fn test_token(claims: &str) -> String {
        use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
        let dec = |s: &str| URL_SAFE_NO_PAD.decode(s).unwrap();
        let mut body = Vec::new();
        der_int(&[0], &mut body);
        for part in [
            TEST_N, "AQAB", TEST_D, TEST_P, TEST_Q, TEST_DP, TEST_DQ, TEST_QI,
        ] {
            der_int(&dec(part), &mut body);
        }
        let mut der = vec![0x30];
        der_len(body.len(), &mut der);
        der.extend_from_slice(&body);
        let pair = RsaKeyPair::from_der(&der).unwrap();
        let enc = |s: &str| URL_SAFE_NO_PAD.encode(s);
        let input = format!(
            "{}.{}",
            enc(r#"{"alg":"RS256","kid":"test-1"}"#),
            enc(claims)
        );
        let mut sig = vec![0u8; 256];
        pair.sign(
            &RSA_PKCS1_SHA256,
            &ring::rand::SystemRandom::new(),
            input.as_bytes(),
            &mut sig,
        )
        .unwrap();
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig))
    }

    fn good_claims() -> String {
        format!(
            r#"{{"iss":"{ISSUER}","aud":"client-9","exp":2000000000,"iat":1700000000,"nonce":"nonce-1","sub":"user-42","email":"ada@example.test"}}"#
        )
    }

    #[test]
    fn id_token_validation_accepts_a_good_token() {
        let claims = test_jwks()
            .verify_id_token(
                &test_token(&good_claims()),
                ISSUER,
                "client-9",
                Some("nonce-1"),
                1_700_000_100,
            )
            .unwrap();
        assert_eq!(claims.subject, "user-42");
        assert_eq!(claims.email.as_deref(), Some("ada@example.test"));
        assert_eq!(claims.expires_at_unix, 2_000_000_000);
    }

    #[test]
    fn has_key_for_names_the_cached_keys() {
        let set = test_jwks();
        assert!(set.has_key_for(&test_token(&good_claims())));
        // A header naming an unknown kid has no key here (the rotation signal).
        let enc = |s: &str| URL_SAFE_NO_PAD.encode(s);
        let unknown = format!("{}.e30.sig", enc(r#"{"alg":"RS256","kid":"rotated-2"}"#));
        assert!(!set.has_key_for(&unknown));
        // No kid: usable only when the set holds exactly one key.
        let kidless = format!("{}.e30.sig", enc(r#"{"alg":"RS256"}"#));
        assert!(set.has_key_for(&kidless));
        let two = JwkSet::from_json(&format!(
            r#"{{"keys":[{{"kty":"RSA","kid":"a","n":"{TEST_N}","e":"AQAB"}},{{"kty":"RSA","kid":"b","n":"{TEST_N}","e":"AQAB"}}]}}"#
        ))
        .unwrap();
        assert!(!two.has_key_for(&kidless));
        assert!(two.has_key_for(&format!("{}.e30.sig", enc(r#"{"alg":"RS256","kid":"b"}"#))));
        assert!(!set.has_key_for("not-a-jwt"));
        assert!(!set.has_key_for(""));
    }

    #[test]
    fn id_token_validation_rejects_each_bad_case() {
        let jwks = test_jwks();
        let at = 1_700_000_100;
        let check = |token: &str, why: &str| {
            assert!(
                matches!(
                    jwks.verify_id_token(token, ISSUER, "client-9", Some("nonce-1"), at),
                    Err(AuthError::BadIdToken(_))
                ),
                "{why}: {token}"
            );
        };
        // Bad signature: a token signed over other claims, and a flipped signature.
        let mut flipped = test_token(&good_claims());
        let last = flipped.pop().unwrap();
        flipped.push(if last == 'A' { 'B' } else { 'A' });
        check(&flipped, "flipped signature");
        // Wrong audience, issuer, expiry, nonce, subject, key and shape.
        for claims in [
            good_claims().replace("\"client-9\"", "\"other\""),
            good_claims().replace(ISSUER, "https://evil.example"),
            good_claims().replace("2000000000", "1600000000"),
            good_claims().replace("\"nonce-1\"", "\"nonce-2\""),
            good_claims().replace("\"user-42\"", "\"\""),
        ] {
            let token = test_token(&claims);
            assert!(
                matches!(
                    jwks.verify_id_token(&token, ISSUER, "client-9", Some("nonce-1"), at),
                    Err(AuthError::BadIdToken(_))
                ),
                "{claims}"
            );
        }
        // Unknown kid: sign with the header naming another key.
        let unknown = test_token(&good_claims()).replacen(
            &URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"test-1"}"#),
            &URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"nope"}"#),
            1,
        );
        check(&unknown, "unknown kid (also breaks the signature)");
        check("not.a.jwt", "garbage parts");
        check("", "empty");
        // Wrong audience argument (the issued client id is what must match).
        assert!(matches!(
            jwks.verify_id_token(
                &test_token(&good_claims()),
                ISSUER,
                "other",
                Some("nonce-1"),
                at
            ),
            Err(AuthError::BadIdToken(_))
        ));
    }

    #[test]
    fn revocation_request_and_discovery_parse() {
        let t = parse_token_response(&resp(200, OK_BODY), 0, "cid-9", "host", None).unwrap();
        let req = revocation_request("https://auth.openai.com/revoke", &t);
        assert_eq!(req.method, delu_ports::HttpMethod::Post);
        let body = String::from_utf8(req.body).unwrap();
        assert!(body.contains("token=ref"), "{body}");
        assert!(body.contains("token_type_hint=refresh_token"), "{body}");
        assert!(body.contains("client_id=cid-9"), "{body}");
        assert_eq!(
            parse_revocation_endpoint(
                r#"{"issuer":"https://auth.openai.com","revocation_endpoint":"https://auth.openai.com/revoke"}"#
            )
            .unwrap(),
            "https://auth.openai.com/revoke"
        );
        assert!(parse_revocation_endpoint("{}").is_err());
    }

    #[test]
    fn oauth_error_codes_and_refresh_classification() {
        assert_eq!(
            oauth_error_code(&resp(400, r#"{"error":"invalid_grant"}"#)).as_deref(),
            Some("invalid_grant")
        );
        assert_eq!(
            oauth_error_code(&resp(400, r#"{"error":{"code":"invalid_client"}}"#)).as_deref(),
            Some("invalid_client")
        );
        assert_eq!(oauth_error_code(&resp(500, "boom")), None);
        for code in [
            "invalid_grant",
            "invalid_refresh_token",
            "token_expired",
            "refresh_token_expired",
            "refresh_token_invalidated",
            "refresh_token_reused",
        ] {
            assert!(is_unusable_refresh_code(code), "{code}");
        }
        assert!(!is_unusable_refresh_code("invalid_client"));
        assert!(!is_unusable_refresh_code("temporarily_unavailable"));
    }

    #[test]
    fn tokens_carry_the_id_token_and_old_secrets_still_read() {
        let body = r#"{"access_token":"a","refresh_token":"r","expires_in":3600,"scope":"chatgpt.tokens.use.direct","id_token":"tok.en.sig","earliest_refresh_at":500}"#;
        let mut t = parse_token_response(&resp(200, body), 0, "c", "h", None).unwrap();
        assert_eq!(t.id_token().map(SecretValue::expose), Some("tok.en.sig"));
        assert_eq!(t.earliest_refresh_at_unix, Some(500));
        t.set_identity("user-42", Some("ada@example.test".into()));
        let secret = t.to_secret_json();
        assert_eq!(OAuthTokens::from_secret_json(&secret).unwrap(), t);
        // A refresh reply without an id_token keeps the retained one.
        let kept = parse_token_response(
            &resp(200, r#"{"access_token":"a2","refresh_token":"r2"}"#),
            0,
            "c",
            "h",
            Some(&t),
        )
        .unwrap();
        assert_eq!(kept.id_token().map(SecretValue::expose), Some("tok.en.sig"));
        assert_eq!(kept.subject, "user-42");
        // A secret written before these fields existed still reads.
        let old = SecretValue::new(
            r#"{"access":"a","refresh":"r","expires_at_unix":9,"scopes":[],"client_id":"c","ext_agent_host_id":"h"}"#,
        );
        let old_t = OAuthTokens::from_secret_json(&old).unwrap();
        assert_eq!(old_t.subject, "");
        assert_eq!(old_t.id_token(), None);
        assert!(!format!("{t:?}").contains("tok.en.sig"));
    }

    #[test]
    fn jwt_peek_is_tolerant() {
        let claims = jwt_claims("e30.eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiYUBiLmMifQ.sig").unwrap();
        assert_eq!(claims["exp"], 1_700_000_000);
        for bad in ["", "a", "a.b", "a.!!!.c", "a.bm90LWpzb24.c"] {
            assert!(jwt_claims(bad).is_none(), "{bad:?}");
        }
    }
}
