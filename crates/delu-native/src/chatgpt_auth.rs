//! "Sign in with ChatGPT" plan usage: the OAuth helper (PKCE, authorize URL, token exchange and
//! refresh). This is auth, not an adapter: the access token it produces goes to the AI harness
//! as the bearer credential for the OpenAI Responses endpoint.
//!
//! Everything here is a pure request builder or response parser over `delu-ports` types, so it
//! is testable without a network. The loopback listener is [`crate::LoopbackRedirect`].
//!
//! Facts come from the harness research (2026-12-04, OpenAI's "siwc" docs, still a preview):
//! dynamic client registration with `dynamic_agent_client`, PKCE S256, a loopback redirect on
//! `127.0.0.1`, scope `chatgpt.tokens.use.direct` required, one-hour access tokens and rotating
//! 30-day refresh tokens. The name of the callback parameter that carries the issued client id
//! is UNVERIFIED; verify with a real sign-in.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_ports::{CallbackParams, HttpMethod, HttpRequest, HttpResponse, SecretValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInConfig {
    /// The per-user client id issued on an earlier sign-in, if any.
    pub client_id: Option<String>,
    /// The stable id for this install (see [`new_host_id`]).
    pub ext_agent_host_id: String,
    /// Shown on the consent screen.
    pub agent_name_hint: String,
}

impl SignInConfig {
    /// A config for this install, named "Delupad".
    pub fn new(ext_agent_host_id: impl Into<String>) -> Self {
        Self {
            client_id: None,
            ext_agent_host_id: ext_agent_host_id.into(),
            agent_name_hint: "Delupad".into(),
        }
    }
}

/// An authorize URL has been built and the loopback listener is waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSignIn {
    /// Open this in the browser.
    pub authorize_url: String,
    pkce: Pkce,
    state: String,
    redirect_uri: String,
    client_id: String,
    ext_agent_host_id: String,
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
    ];
    if cfg.client_id.is_none() {
        pairs.push(("ext_agent_host_id", cfg.ext_agent_host_id.as_str()));
        pairs.push(("agent_name_hint", cfg.agent_name_hint.as_str()));
    }
    PendingSignIn {
        authorize_url: format!("{AUTHORIZE_URL}?{}", form(&pairs)),
        pkce,
        state: state.to_owned(),
        redirect_uri: redirect_uri.to_owned(),
        client_id,
        ext_agent_host_id: cfg.ext_agent_host_id.clone(),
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
        now_unix.saturating_add(REFRESH_MARGIN_SECS) >= self.expires_at_unix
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
        })
    }
}

/// The issued client id the redirect may carry (the parameter name is UNVERIFIED).
fn issued_client_id(params: &CallbackParams) -> Option<String> {
    params
        .get("client_id")
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
}

impl PendingSignIn {
    /// Checks the redirect and builds the code-exchange request. Returns the request and the
    /// client id issued by the redirect (falling back to the one used to start).
    ///
    /// # Errors
    /// [`AuthError::Refused`], [`AuthError::StateMismatch`] or [`AuthError::MissingCode`].
    pub fn exchange_request(
        &self,
        params: &CallbackParams,
    ) -> Result<(HttpRequest, String), AuthError> {
        if let Some(err) = params.get("error") {
            let detail = params.get("error_description").unwrap_or(err);
            return Err(AuthError::Refused(detail.chars().take(200).collect()));
        }
        if params.get("state") != Some(self.state.as_str()) {
            return Err(AuthError::StateMismatch);
        }
        let code = params
            .get("code")
            .filter(|c| !c.is_empty())
            .ok_or(AuthError::MissingCode)?;
        let client_id = issued_client_id(params).unwrap_or_else(|| self.client_id.clone());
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
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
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
    Ok(OAuthTokens {
        access: SecretValue::new(r.access_token),
        refresh: SecretValue::new(refresh),
        expires_at_unix: now_unix.saturating_add(r.expires_in.unwrap_or(3_600)),
        scopes,
        client_id: client_id.to_owned(),
        ext_agent_host_id: ext_agent_host_id.to_owned(),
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
        assert!(!u.contains("ext_agent_host_id"));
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
        // No client id in the redirect: keep the one we started with.
        let (_, c2) = p
            .exchange_request(&params(&[("code", "x"), ("state", "state-1")]))
            .unwrap();
        assert_eq!(c2, DYNAMIC_CLIENT_ID);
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
        assert!(matches!(
            p.exchange_request(&params(&[("error", "x")])),
            Err(AuthError::Refused(_))
        ));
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

    #[test]
    fn jwt_peek_is_tolerant() {
        let claims = jwt_claims("e30.eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiYUBiLmMifQ.sig").unwrap();
        assert_eq!(claims["exp"], 1_700_000_000);
        for bad in ["", "a", "a.b", "a.!!!.c", "a.bm90LWpzb24.c"] {
            assert!(jwt_claims(bad).is_none(), "{bad:?}");
        }
    }
}
