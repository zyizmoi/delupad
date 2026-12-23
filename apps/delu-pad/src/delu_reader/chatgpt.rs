//! "Sign in with ChatGPT" on desktop: the PKCE flow of `delu_native::chatgpt_auth` over a loopback
//! redirect, with the tokens kept in the secret store.
//!
//! The browser is opened by the caller (`start` only builds the URL), so tests can stand in a fake
//! browser and a fake authorize/token server. Nothing here talks to the real service by itself.

#![cfg(not(target_family = "wasm"))]

use std::time::{SystemTime, UNIX_EPOCH};

use delu_ai::{LlmError, LlmFuture};
use delu_native::LoopbackRedirect;
use delu_native::chatgpt_auth::{self as auth, OAuthTokens, PendingSignIn, Pkce, SignInConfig};
use delu_ports::{HttpClient, OAuthRedirect, SecretStore, SecretValue};

/// Where the signed-in tokens are kept in the secret store.
pub(crate) const TOKENS_KEY: &str = "chatgpt/tokens";
/// How long to wait for the browser to come back.
const WAIT_MS: u64 = 180_000;

/// A sign-in that has begun: the URL to open and the listener that waits for the redirect.
pub(crate) struct Started {
    pub(crate) pending: PendingSignIn,
    redirect: LoopbackRedirect,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Binds the loopback listener on `port` (0 for any) and builds the authorize URL. The caller
/// opens `pending.authorize_url` in the system browser, then calls [`sign_in_blocking`].
/// `host_id` is this host's persisted `ext_agent_host_id`; `saved` is the stored account's
/// tokens when reauthorizing (their issued client id and hints ride along).
pub(crate) fn start(
    port: u16,
    host_id: String,
    saved: Option<&OAuthTokens>,
) -> Result<Started, String> {
    let id = || uuid::Uuid::new_v4();
    let mut pkce = [0u8; 32];
    pkce[..16].copy_from_slice(id().as_bytes());
    pkce[16..].copy_from_slice(id().as_bytes());
    let state = id().simple().to_string();
    let redirect = LoopbackRedirect::bind(port)
        .map_err(|e| format!("Could not listen for the sign-in: {e}"))?
        .expecting_state(state.clone());
    let mut cfg = SignInConfig::new(host_id);
    if let Some(saved) = saved {
        cfg.client_id = Some(saved.client_id.clone());
        cfg.id_token_hint = saved.id_token().cloned();
        cfg.login_hint = saved.email.clone();
    }
    let pending = auth::begin_sign_in(
        &cfg,
        redirect.redirect_uri(),
        Pkce::from_random(pkce),
        &state,
        &id().simple().to_string(),
    );
    Ok(Started { pending, redirect })
}

/// The stored tokens, when somebody is signed in.
pub(crate) fn saved_tokens<S: SecretStore + ?Sized>(store: &S) -> Option<OAuthTokens> {
    let secret = super::bridge::drive(store.get(TOKENS_KEY))
        .and_then(Result::ok)
        .flatten()?;
    OAuthTokens::from_secret_json(&secret).ok()
}

/// The account name to show: the validated ID token's email, else the access token's
/// email claim (display only), else a plain label.
pub(crate) fn account_of(tokens: &OAuthTokens) -> String {
    if let Some(email) = tokens.email.as_deref().filter(|e| !e.is_empty()) {
        return email.to_owned();
    }
    let claims = auth::jwt_claims(tokens.access_token().expose());
    let find = |c: &serde_json::Value| {
        c.get("email")
            .or_else(|| {
                c.get("https://api.openai.com/profile")
                    .and_then(|p| p.get("email"))
            })
            .and_then(|v| v.as_str())
            .map(str::to_owned)
    };
    claims
        .as_ref()
        .and_then(find)
        .unwrap_or_else(|| "ChatGPT account".to_owned())
}

/// The non-secret record of a sign-in held in `secret` (the account name and whether the
/// plan is Free), or `None` when the secret is no usable sign-in: unreadable, or saved before
/// identity validation existed (no validated account, which [`Bearer`] refuses too). The
/// key state keeps the settings' record in step with the store through this.
pub(crate) fn signin_of(secret: &SecretValue) -> Option<crate::delu_settings::ChatGptSignIn> {
    let tokens = OAuthTokens::from_secret_json(secret).ok()?;
    (!tokens.subject.is_empty()).then(|| signin_for(&tokens))
}

fn signin_for(tokens: &OAuthTokens) -> crate::delu_settings::ChatGptSignIn {
    crate::delu_settings::ChatGptSignIn {
        account: account_of(tokens),
        free: !tokens.plan_eligible(),
    }
}

/// True when the signed-in account's grant includes plan usage
/// (`chatgpt.tokens.use.direct`). Tests only: the app learns the plan once, at sign-in
/// (`finish`), and keeps it in the settings' record. The granted scope is the eligibility signal (spec
/// §4.1, review B2): a Free identity grant omits it, as do Enterprise/Edu grants
/// outside the SIWC plan set, so no unverified JWT plan claim is consulted.
#[cfg(test)]
pub(crate) fn plan_eligible<S: SecretStore + ?Sized>(store: &S) -> bool {
    let secret = match super::bridge::drive(store.get(TOKENS_KEY)) {
        Some(Ok(Some(s))) => s,
        _ => return false,
    };
    OAuthTokens::from_secret_json(&secret)
        .map(|t| t.plan_eligible())
        .unwrap_or(false)
}

/// True when the signed-in account is identity-only (a Free sign-in): the sign-in
/// completes and stores, but the grant carries no plan usage, so no plan request is
/// ever attempted on this account. False when nobody is signed in. Tests only (see
/// [`plan_eligible`]).
#[cfg(test)]
pub(crate) fn is_free_plan<S: SecretStore + ?Sized>(store: &S) -> bool {
    account(store).is_some() && !plan_eligible(store)
}

/// The JWKS document, cached in memory for ten minutes: OpenAI rotates signing keys
/// rarely, and a sign-in or refresh should not need a fetch every time. A failed
/// refetch falls back to the stale copy rather than failing the sign-in. A token
/// naming a key the cached set lacks (a rotation inside the ten minutes) triggers
/// one forced refetch, rate-limited by [`JWKS_REFETCH_MIN_SECS`] since the last
/// network fetch, so a stream of bad tokens cannot hammer the JWKS endpoint.
static JWKS_CACHE: std::sync::LazyLock<std::sync::Mutex<Option<(String, u64)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));
const JWKS_TTL_SECS: u64 = 600;
/// When the JWKS endpoint was last fetched over the network (the cache fill after a
/// sign-in counts): a forced rotation refetch waits at least this long after it.
static JWKS_LAST_FETCH: std::sync::LazyLock<std::sync::Mutex<Option<u64>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));
const JWKS_REFETCH_MIN_SECS: u64 = 60;

/// True when a forced JWKS refetch may run: none has run yet, or the last network
/// fetch is at least [`JWKS_REFETCH_MIN_SECS`] old. A clock step backwards counts
/// as recent (the saturating subtraction), so it never opens the gate.
fn refetch_allowed(last_fetch: Option<u64>, now: u64) -> bool {
    last_fetch.is_none_or(|t| now.saturating_sub(t) >= JWKS_REFETCH_MIN_SECS)
}

async fn fetch_jwks_inner<H>(http: &H, url: &str, force: bool) -> Result<auth::JwkSet, String>
where
    H: HttpClient + ?Sized,
{
    let now = now_unix();
    let cached = JWKS_CACHE.lock().ok().and_then(|c| c.clone());
    if !force
        && let Some((json, fetched)) = &cached
        && now.saturating_sub(*fetched) < JWKS_TTL_SECS
        && let Ok(set) = auth::JwkSet::from_json(json)
    {
        return Ok(set);
    }
    if let Ok(mut last) = JWKS_LAST_FETCH.lock() {
        *last = Some(now);
    }
    match http.send(auth::jwks_request(url)).await {
        Ok(resp) if resp.is_success() => {
            let json = resp.text();
            let set = auth::JwkSet::from_json(&json).map_err(|e| e.to_string())?;
            if let Ok(mut c) = JWKS_CACHE.lock() {
                *c = Some((json, now));
            }
            Ok(set)
        }
        _ => match &cached {
            Some((json, _)) => auth::JwkSet::from_json(json).map_err(|e| e.to_string()),
            None => Err("Could not fetch ChatGPT's signing keys".to_owned()),
        },
    }
}

async fn fetch_jwks<H>(http: &H, url: &str) -> Result<auth::JwkSet, String>
where
    H: HttpClient + ?Sized,
{
    fetch_jwks_inner(http, url, false).await
}

/// One forced JWKS refetch past the cache, rate-limited: claims the slot before
/// fetching so concurrent validations cannot stampede the endpoint. `None` when
/// the rate limit (or the fetch) says no; the caller keeps the first verdict.
async fn refetch_jwks_once<H>(http: &H, url: &str) -> Option<auth::JwkSet>
where
    H: HttpClient + ?Sized,
{
    let now = now_unix();
    {
        let mut last = JWKS_LAST_FETCH.lock().ok()?;
        if !refetch_allowed(*last, now) {
            return None;
        }
        *last = Some(now);
    }
    fetch_jwks_inner(http, url, true).await.ok()
}

/// Validates a token set's ID token (signature, issuer, audience = issued client id,
/// expiry, and `expected_nonce` when this attempt sent one) and stamps the validated
/// identity onto the set.
async fn validate_id_token<H>(
    tokens: &mut OAuthTokens,
    http: &H,
    jwks_url: &str,
    expected_nonce: Option<&str>,
) -> Result<(), String>
where
    H: HttpClient + ?Sized,
{
    let id_token = tokens
        .id_token()
        .ok_or_else(|| "the sign-in response had no ID token".to_owned())?
        .expose()
        .to_owned();
    let jwks = fetch_jwks(http, jwks_url).await?;
    let verify = |set: &auth::JwkSet| {
        set.verify_id_token(
            &id_token,
            auth::ISSUER,
            &tokens.client_id,
            expected_nonce,
            now_unix(),
        )
    };
    let claims = match verify(&jwks) {
        Ok(claims) => claims,
        Err(e) if !jwks.has_key_for(&id_token) => {
            // The token names a key the cached set lacks: OpenAI may have rotated
            // keys inside the cache TTL. Refetch once (rate-limited) and retry
            // once; a still-unknown key keeps the first verdict.
            let Some(fresh) = refetch_jwks_once(http, jwks_url).await else {
                return Err(e.to_string());
            };
            verify(&fresh).map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
    };
    tokens.set_identity(&claims.subject, claims.email);
    Ok(())
}

/// Waits for the redirect, exchanges the code at `token_url`, validates the ID token
/// against `jwks_url`, stores the tokens and returns the non-secret record of the sign-in
/// (the account name and whether the plan is Free) for the settings to keep. A returning
/// account's validated identity must match the saved one before anything is replaced.
pub(crate) async fn finish<H, S>(
    started: &Started,
    http: &H,
    store: &S,
    token_url: &str,
    jwks_url: &str,
) -> Result<crate::delu_settings::ChatGptSignIn, String>
where
    H: HttpClient + ?Sized,
    S: SecretStore + ?Sized,
{
    let previous = store
        .get(TOKENS_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|s| OAuthTokens::from_secret_json(&s).ok());
    let params = started
        .redirect
        .wait_for_callback(WAIT_MS)
        .await
        .map_err(|e| e.to_string())?;
    let (mut req, client_id) = started
        .pending
        .exchange_request(&params)
        .map_err(|e| e.to_string())?;
    req.url = token_url.to_owned();
    let resp = http.send(req).await.map_err(|e| e.to_string())?;
    let mut tokens = auth::parse_token_response(
        &resp,
        now_unix(),
        &client_id,
        started.pending.ext_agent_host_id(),
        None,
    )
    .map_err(|e| e.to_string())?;
    validate_id_token(&mut tokens, http, jwks_url, Some(started.pending.nonce())).await?;
    // Tokens saved before identity validation existed have no validated subject to match
    // against: they carry no account the app can show, so a fresh sign-in replaces them.
    if let Some(prev) = previous.as_ref().filter(|p| !p.subject.is_empty())
        && prev.subject != tokens.subject
    {
        return Err(auth::AuthError::IdentityMismatch.to_string());
    }
    store
        .set(TOKENS_KEY, tokens.to_secret_json())
        .await
        .map_err(|e| format!("Could not save the sign-in: {e}"))?;
    Ok(signin_for(&tokens))
}

/// `finish` on a private runtime with reqwest, for a background thread.
pub(crate) fn sign_in_blocking<S: SecretStore + ?Sized>(
    started: &Started,
    store: &S,
    token_url: &str,
    jwks_url: &str,
) -> Result<crate::delu_settings::ChatGptSignIn, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let http = crate::delu_egress::oauth_http();
    rt.block_on(finish(started, &*http, store, token_url, jwks_url))
}

/// The bearer token of the signed-in account for `delu-llm`, refreshed when it is about to expire.
/// Refresh tokens rotate, so the new set replaces the stored one at once and two refreshes never
/// run at the same time.
pub(crate) struct Bearer<S> {
    store: S,
    token_url: String,
    jwks_url: String,
    lock_path: Option<std::path::PathBuf>,
    /// How long to wait for another process's refresh lock before giving up with
    /// `Unavailable` (credentials kept): longer than the holder's bounded network
    /// steps (the 30 s refresh POST plus a JWKS fetch), so a live holder finishes
    /// and a hung one cannot hang the caller.
    lock_wait: std::time::Duration,
    http: crate::delu_egress::HttpArc,
}

/// The cross-process refresh lock for the real app: one file in the app data folder, so
/// two Delupad processes over one keychain cannot spend one rotating refresh token twice.
fn default_lock_path() -> Option<std::path::PathBuf> {
    let dir = delu_doc::app_dirs::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("chatgpt-refresh.lock"))
}

/// One refresh at a time in the whole process (A09-05): every window and every client rebuild makes
/// its own `Bearer` over the one token store, and two refreshes with the same rotating refresh token
/// fail one of them (and may revoke the family). The holder re-reads the store, so a waiter finds
/// the set the first refresh saved.
static REFRESHING: std::sync::LazyLock<futures::lock::Mutex<()>> =
    std::sync::LazyLock::new(|| futures::lock::Mutex::new(()));

impl<S: SecretStore> Bearer<S> {
    /// A source over `store` that refreshes at the real token endpoint.
    pub(crate) fn new(store: S) -> Self {
        Self::with_urls(store, auth::TOKEN_URL, auth::JWKS_URL, default_lock_path())
    }

    /// A source that refreshes at `token_url` (tests).
    #[cfg(test)]
    pub(crate) fn with_token_url(store: S, token_url: &str) -> Self {
        Self::with_urls(store, token_url, auth::JWKS_URL, None)
    }

    /// A source with explicit endpoints and refresh-lock path (tests).
    pub(crate) fn with_urls(
        store: S,
        token_url: &str,
        jwks_url: &str,
        lock_path: Option<std::path::PathBuf>,
    ) -> Self {
        Self {
            store,
            token_url: token_url.to_owned(),
            jwks_url: jwks_url.to_owned(),
            lock_path,
            lock_wait: std::time::Duration::from_secs(60),
            http: crate::delu_egress::oauth_http(),
        }
    }

    async fn current(&self) -> Result<SecretValue, LlmError> {
        let _one_at_a_time = REFRESHING.lock().await;
        // Serialize refreshes across processes too (rotating tokens): hold the lock file
        // for the whole read-refresh-store sequence, then re-read inside it so a waiter
        // finds the set the winner saved.
        let lock_file = self
            .lock_path
            .as_ref()
            .and_then(|p| std::fs::File::create(p).ok());
        let _file_lock = match &lock_file {
            Some(file) => {
                let waited = std::time::Instant::now();
                loop {
                    match file.try_lock() {
                        Ok(guard) => break Some(guard),
                        Err(std::fs::TryLockError::WouldBlock) => {
                            if waited.elapsed() >= self.lock_wait {
                                return Err(LlmError::Unavailable { status: 0 });
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        }
                        // A filesystem that cannot lock must fail plainly, not spin.
                        Err(std::fs::TryLockError::Error(_)) => {
                            return Err(LlmError::Unavailable { status: 0 });
                        }
                    }
                }
            }
            None => None,
        };
        // A store that cannot answer (the person refused the system prompt) is not a
        // refused sign-in: it says so, and a person asking again may be answered.
        let stored = self
            .store
            .get(TOKENS_KEY)
            .await
            .map_err(|_| LlmError::KeyUnreachable)?;
        let tokens = stored
            .and_then(|s| OAuthTokens::from_secret_json(&s).ok())
            .ok_or(LlmError::Auth)?;
        if tokens.subject.is_empty() {
            // Saved before identity validation existed: no validated subject to
            // match a refresh against, so these credentials are not usable.
            // The store keeps them until a fresh sign-in replaces them.
            return Err(LlmError::Auth);
        }
        let now = now_unix();
        if !tokens.needs_refresh(now) {
            return Ok(tokens.access_token().clone());
        }
        let mut req = auth::refresh_request(&tokens);
        req.url.clone_from(&self.token_url);
        let resp = self
            .http
            .send(req)
            .await
            .map_err(|e| LlmError::Network(e.to_string()))?;
        if !resp.is_success() {
            // Unusable refresh token: clear locally and sign in again. A 5xx or other
            // transient answer keeps the stored tokens for the next attempt.
            if auth::oauth_error_code(&resp)
                .as_deref()
                .is_some_and(auth::is_unusable_refresh_code)
            {
                let _ = self.store.delete(TOKENS_KEY).await;
                return Err(LlmError::Auth);
            }
            if resp.status >= 500 {
                return Err(LlmError::Unavailable {
                    status: resp.status,
                });
            }
            return Err(LlmError::Auth);
        }
        let mut fresh = auth::parse_token_response(
            &resp,
            now,
            &tokens.client_id,
            &tokens.ext_agent_host_id,
            Some(&tokens),
        )
        .map_err(|_| LlmError::Auth)?;
        // A refresh reply carrying an ID token gets the same validation as a sign-in;
        // its identity must still be this account before anything replaces the store.
        let has_new_id_token = fresh.id_token().is_some_and(|id| {
            tokens
                .id_token()
                .is_none_or(|old| old.expose() != id.expose())
        });
        if has_new_id_token {
            validate_id_token(&mut fresh, &*self.http, &self.jwks_url, None)
                .await
                .map_err(|_| LlmError::Auth)?;
            if tokens.subject != fresh.subject {
                return Err(LlmError::Auth);
            }
        }
        self.store
            .set(TOKENS_KEY, fresh.to_secret_json())
            .await
            .map_err(|_| LlmError::Auth)?;
        Ok(fresh.access_token().clone())
    }
}

impl<S: SecretStore + Send + Sync> delu_llm::BearerSource for Bearer<S> {
    fn bearer(&self) -> LlmFuture<'_, Result<SecretValue, LlmError>> {
        Box::pin(self.current())
    }
}

/// The signed-in account, if tokens are stored. Tests only: Settings reads the record.
#[cfg(test)]
pub(crate) fn account<S: SecretStore + ?Sized>(store: &S) -> Option<String> {
    let secret = super::bridge::drive(store.get(TOKENS_KEY))
        .and_then(Result::ok)
        .flatten()?;
    OAuthTokens::from_secret_json(&secret)
        .ok()
        .map(|t| account_of(&t))
}

/// Signs out: forgets the tokens locally at once, then revokes the renewable session
/// at OpenAI (discovery `revocation_endpoint`, refresh-token POST) with bounded retry
/// on network failure or 5xx, discovery included. For background threads only; never
/// log the tokens. Returns whether revocation was confirmed.
pub(crate) fn revoke_and_clear_blocking<S: SecretStore + ?Sized>(
    store: &S,
    discovery_url: &str,
) -> bool {
    let tokens = saved_tokens(store);
    let _ = super::bridge::drive(store.delete(TOKENS_KEY));
    let Some(tokens) = tokens else {
        return true;
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return false,
    };
    let http = crate::delu_egress::oauth_http();
    let revoke = async {
        // Discovery gets the same bounded retry as the revocation POST itself: a
        // transient failure there must not strand an otherwise confirmable sign-out.
        let mut endpoint = None;
        for attempt in 0..3u32 {
            let mut req = auth::discovery_request();
            req.url = discovery_url.to_owned();
            if let Ok(doc) = http.send(req).await
                && doc.is_success()
                && let Ok(found) = auth::parse_revocation_endpoint(&doc.text())
            {
                endpoint = Some(found);
                break;
            }
            if attempt < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(200 << attempt)).await;
            }
        }
        let Some(endpoint) = endpoint else {
            return Some(false);
        };
        for attempt in 0..3u32 {
            let req = auth::revocation_request(&endpoint, &tokens);
            match http.send(req).await {
                Ok(resp) if resp.status == 200 => return Some(true),
                _ => {}
            }
            if attempt < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(200 << attempt)).await;
            }
        }
        Some(false)
    };
    rt.block_on(revoke).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::MemorySecretStore;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// A fake authorize + token server. /authorize redirects to the `redirect_uri` with a code;
    /// /token checks the PKCE verifier against the challenge it saw and hands out tokens.
    struct Fake {
        origin: String,
        seen: Arc<Mutex<Vec<String>>>,
    }

    fn jwt(email: &str) -> String {
        use base64::Engine as _;
        let b = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!(
            "{}.{}.sig",
            b("{}"),
            b(&format!(r#"{{"email":"{email}"}}"#))
        )
    }

    fn query(target: &str, key: &str) -> Option<String> {
        let q = target.split_once('?')?.1;
        q.split('&').find_map(|kv| {
            kv.split_once('=')
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.to_owned())
        })
    }

    fn pct_decode(s: &str) -> String {
        let mut out = Vec::new();
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%'
                && i + 2 < b.len()
                && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn read_http(s: &mut TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        loop {
            let n = s.read(&mut chunk).unwrap_or(0);
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let len = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if body.len() >= len || n == 0 {
                    return (head.to_owned(), body.to_owned());
                }
            } else if n == 0 {
                return (text, String::new());
            }
        }
    }

    // The RFC 7515 Appendix A.2 key (published test vector): the fake signs ID tokens
    // with it and publishes the public half at /jwks, like OpenAI.
    const TEST_N: &str = "ofgWCuLjybRlzo0tZWJjNiuSfb4p4fAkd_wWJcyQoTbji9k0l8W26mPddxHmfHQp-Vaw-4qPCJrcS2mJPMEzP1Pt0Bm4d4QlL-yRT-SFd2lZS-pCgNMsD1W_YpRPEwOWvG6b32690r2jZ47soMZo9wGzjb_7OMg0LOL-bSf63kpaSHSXndS5z5rexMdbBYUsLA9e-KXBdQOS-UTo7WTBEMa2R2CapHg665xsmtdVMTBQY4uDZlxvb3qCo5ZwKh9kG4LT6_I5IhlJH7aGhyxXFvUK-DWNmoudF8NAco9_h9iaGNj8q2ethFkMLs91kzk2PAcDTW9gb54h4FRWyuXpoQ";
    const TEST_D: &str = "Eq5xpGnNCivDflJsRQBXHx1hdR1k6Ulwe2JZD50LpXyWPEAeP88vLNO97IjlA7_GQ5sLKMgvfTeXZx9SE-7YwVol2NXOoAJe46sui395IW_GO-pWJ1O0BkTGoVEn2bKVRUCgu-GjBVaYLU6f3l9kJfFNS3E0QbVdxzubSu3Mkqzjkn439X0M_V51gfpRLI9JYanrC4D4qAdGcopV_0ZHHzQlBjudU2QvXt4ehNYTCBr6XCLQUShb1juUO1ZdiYoFaFQT5Tw8bGUl_x_jTj3ccPDVZFD9pIuhLhBOneufuBiB4cS98l2SR_RQyGWSeWjnczT0QU91p1DhOVRuOopznQ";
    const TEST_P: &str = "4BzEEOtIpmVdVEZNCqS7baC4crd0pqnRH_5IB3jw3bcxGn6QLvnEtfdUdiYrqBdss1l58BQ3KhooKeQTa9AB0Hw_Py5PJdTJNPY8cQn7ouZ2KKDcmnPGBY5t7yLc1QlQ5xHdwW1VhvKn-nXqhJTBgIPgtldC-KDV5z-y2XDwGUc";
    const TEST_Q: &str = "uQPEfgmVtjL0Uyyx88GZFF1fOunH3-7cepKmtH4pxhtCoHqpWmT8YAmZxaewHgHAjLYsp1ZSe7zFYHj7C6ul7TjeLQeZD_YwD66t62wDmpe_HlB-TnBA-njbglfIsRLtXlnDzQkv5dTltRJ11BKBBypeeF6689rjcJIDEz9RWdc";
    const TEST_DP: &str = "BwKfV3Akq5_MFZDFZCnW-wzl-CCo83WoZvnLQwCTeDv8uzluRSnm71I3QCLdhrqE2e9YkxvuxdBfpT_PI7Yz-FOKnu1R6HsJeDCjn12Sk3vmAktV2zb34MCdy7cpdTh_YVr7tss2u6vneTwrA86rZtu5Mbr1C1XsmvkxHQAdYo0";
    const TEST_DQ: &str = "h_96-mK1R_7glhsum81dZxjTnYynPbZpHziZjeeHcXYsXaaMwkOlODsWa7I9xXDoRwbKgB719rrmI2oKr6N3Do9U0ajaHF-NKJnwgjMd2w9cjz3_-kyNlxAr2v4IKhGNpmM5iIgOS1VZnOZ68m6_pbLBSp3nssTdlqvd0tIiTHU";
    const TEST_QI: &str = "IYd7DHOhrWvxkwPQsRM2tOgrjbcrfvtQJipd-DlcxyVuuM9sQLdgjVk2oy26F0EmpScGLq2MowX7fhd_QJQ3ydy5cY7YIBi87w93IKLEdfnbJtoOPLUW0ITrJReOgo1cq9SbsxYawBgfp_gh6A5603k2-ZQwVK0JKSHuLFkuQ3U";

    fn sign_id_token(claims: &str) -> String {
        use base64::Engine as _;
        use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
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
            out.push(0x02);
            if bytes.first().is_some_and(|b| b & 0x80 != 0) {
                der_len(bytes.len() + 1, out);
                out.push(0);
            } else {
                der_len(bytes.len(), out);
            }
            out.extend_from_slice(bytes);
        }
        let dec = |s: &str| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(s)
                .unwrap()
        };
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
        let enc = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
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
        format!(
            "{input}.{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&sig)
        )
    }

    fn id_token_for(nonce: &str, client_id: &str, subject: &str, email: &str) -> String {
        sign_id_token(&format!(
            r#"{{"iss":"{}","aud":"{client_id}","exp":{},"nonce":"{nonce}","sub":"{subject}","email":"{email}"}}"#,
            auth::ISSUER,
            now_unix() + 3600
        ))
    }

    impl Fake {
        fn start(email: &'static str, token_status: u16) -> Self {
            Self::start_with(email, "user-42", token_status)
        }

        fn start_with(email: &'static str, subject: &'static str, token_status: u16) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let origin_for_thread = origin.clone();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&seen);
            std::thread::spawn(move || {
                let mut challenge = String::new();
                let mut nonce = String::new();
                for stream in listener.incoming() {
                    let Ok(mut s) = stream else { break };
                    let (head, body) = read_http(&mut s);
                    let line = head.lines().next().unwrap_or("").to_owned();
                    let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let resp = if target.starts_with("/authorize") {
                        challenge = query(&target, "code_challenge").unwrap_or_default();
                        nonce = pct_decode(&query(&target, "nonce").unwrap_or_default());
                        let redirect =
                            pct_decode(&query(&target, "redirect_uri").unwrap_or_default());
                        let state = query(&target, "state").unwrap_or_default();
                        log.lock().unwrap().push(format!(
                            "authorize {}",
                            query(&target, "code_challenge_method").unwrap_or_default()
                        ));
                        format!(
                            "HTTP/1.1 302 Found\r\nlocation: {redirect}?code=c0de&state={state}&client_id=oaiapp_fake1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        )
                    } else if target.starts_with("/jwks") {
                        let json = format!(
                            r#"{{"keys":[{{"kty":"RSA","kid":"test-1","n":"{TEST_N}","e":"AQAB"}}]}}"#
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                            json.len()
                        )
                    } else if target.starts_with("/discovery") {
                        let json = format!(
                            r#"{{"issuer":"{0}","revocation_endpoint":"{0}/revoke"}}"#,
                            origin_for_thread
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                            json.len()
                        )
                    } else if target.starts_with("/revoke") {
                        log.lock().unwrap().push(format!("revoke {body}"));
                        "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_owned()
                    } else if target.starts_with("/token") {
                        let verifier = body
                            .split('&')
                            .find_map(|kv| kv.strip_prefix("code_verifier="))
                            .unwrap_or("")
                            .to_owned();
                        let ok = body.contains("code=c0de")
                            && Pkce::from_verifier(&verifier)
                                .map(|p| p.challenge() == challenge)
                                .unwrap_or(false);
                        log.lock().unwrap().push(format!("token ok={ok}"));
                        if ok && token_status == 200 {
                            let client = body
                                .split('&')
                                .find_map(|kv| kv.strip_prefix("client_id="))
                                .unwrap_or("oaiapp_fake1")
                                .to_owned();
                            let id_token = id_token_for(&nonce, &client, subject, email);
                            let json = format!(
                                r#"{{"access_token":"{}","refresh_token":"made-up-sign-in-refresh","expires_in":3600,"scope":"openid chatgpt.tokens.use.direct","id_token":"{id_token}"}}"#,
                                jwt(email)
                            );
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                                json.len()
                            )
                        } else {
                            format!(
                                "HTTP/1.1 {} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                                if token_status == 200 {
                                    400
                                } else {
                                    token_status
                                }
                            )
                        }
                    } else {
                        "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_owned()
                    };
                    let _ = s.write_all(resp.as_bytes());
                }
            });
            Self { origin, seen }
        }
    }

    /// A browser that follows the authorize URL to the fake and then the redirect to the app.
    fn fake_browser(fake: &Fake, authorize_url: &str) {
        let tail = authorize_url
            .strip_prefix(auth::AUTHORIZE_URL)
            .expect("the real authorize base");
        let host = fake.origin.trim_start_matches("http://").to_owned();
        let target = format!("/authorize{tail}");
        let loc = {
            let mut s = TcpStream::connect(&host).unwrap();
            write!(
                s,
                "GET {target} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n\r\n"
            )
            .unwrap();
            let (head, _) = read_http(&mut s);
            head.lines()
                .find_map(|l| l.strip_prefix("location: "))
                .expect("a redirect")
                .to_owned()
        };
        let rest = loc.strip_prefix("http://").expect("http redirect");
        let (addr, path) = rest.split_once('/').expect("path");
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "GET /{path} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n\r\n"
        )
        .unwrap();
        let _ = read_http(&mut s);
    }

    fn run(fake: &Fake, store: &MemorySecretStore) -> Result<String, String> {
        run_saved(fake, store, None)
    }

    fn run_saved(
        fake: &Fake,
        store: &MemorySecretStore,
        saved: Option<&OAuthTokens>,
    ) -> Result<String, String> {
        let started = start(0, "urn:uuid:test-host".into(), saved).unwrap();
        let url = started.pending.authorize_url.clone();
        std::thread::scope(|sc| {
            let h = sc.spawn(|| fake_browser(fake, &url));
            let r = sign_in_blocking(
                &started,
                store,
                &format!("{}/token", fake.origin),
                &format!("{}/jwks", fake.origin),
            )
            .map(|signed_in| signed_in.account);
            h.join().unwrap();
            r
        })
    }

    #[test]
    fn signing_in_stores_the_tokens_and_shows_the_account() {
        let _leaks = crate::leak_check::watch(&["made-up-sign-in-refresh"]);
        let fake = Fake::start("ada@example.test", 200);
        let store = MemorySecretStore::new();
        assert_eq!(account(&store), None);
        assert_eq!(run(&fake, &store).as_deref(), Ok("ada@example.test"));
        assert_eq!(account(&store).as_deref(), Some("ada@example.test"));
        let seen = fake.seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            ["authorize S256", "token ok=true"],
            "PKCE verifier matched the challenge"
        );
        assert_eq!(
            store.keys().unwrap(),
            [TOKENS_KEY],
            "tokens only live in the secret store"
        );
    }

    #[test]
    fn signing_out_forgets_the_tokens_and_revokes_the_session() {
        let _leaks = crate::leak_check::watch(&["made-up-sign-in-refresh"]);
        let fake = Fake::start("ada@example.test", 200);
        let store = MemorySecretStore::new();
        run(&fake, &store).unwrap();
        let confirmed = revoke_and_clear_blocking(&store, &format!("{}/discovery", fake.origin));
        assert!(confirmed, "the fake revocation endpoint answered 200");
        assert_eq!(account(&store), None);
        let seen = fake.seen.lock().unwrap().clone();
        assert!(
            seen.iter().any(|l| l.starts_with("revoke ")
                && l.contains("token_type_hint=refresh_token")
                && l.contains("client_id=oaiapp_fake1")),
            "{seen:?}"
        );
    }

    /// A discovery endpoint that fails its first `failures` fetches, then serves
    /// the revocation endpoint like the fake above.
    fn discovery_flake_server(
        failures: usize,
    ) -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let origin_thread = origin.clone();
        let discovery_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let revoke_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (d, r) = (Arc::clone(&discovery_hits), Arc::clone(&revoke_hits));
        let h = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { break };
                let (head, _) = read_http(&mut s);
                let resp = if head.contains("/discovery") {
                    let n = d.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if n <= failures {
                        "HTTP/1.1 500 X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_owned()
                    } else {
                        let json = format!(
                            r#"{{"issuer":"{origin_thread}","revocation_endpoint":"{origin_thread}/revoke"}}"#
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                            json.len()
                        )
                    }
                } else if head.contains("/revoke") {
                    r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned()
                } else {
                    "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        .to_owned()
                };
                let _ = s.write_all(resp.as_bytes());
            }
        });
        (origin, discovery_hits, revoke_hits, h)
    }

    #[test]
    fn revocation_retries_a_flaky_discovery_fetch() {
        let _leaks = crate::leak_check::watch(&["old-access"]);
        let (origin, discovery_hits, revoke_hits, server) = discovery_flake_server(2);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let confirmed = revoke_and_clear_blocking(&store, &format!("{origin}/discovery"));
        assert!(confirmed, "discovery succeeded on the third attempt");
        assert_eq!(
            discovery_hits.load(std::sync::atomic::Ordering::SeqCst),
            3,
            "discovery retried with the revocation backoff"
        );
        assert_eq!(revoke_hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(account(&store), None, "tokens forgotten locally");
        drop(server);
    }

    #[test]
    fn revocation_unconfirmed_when_discovery_never_answers() {
        let _leaks = crate::leak_check::watch(&["old-access"]);
        let (origin, discovery_hits, revoke_hits, server) = discovery_flake_server(usize::MAX);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let confirmed = revoke_and_clear_blocking(&store, &format!("{origin}/discovery"));
        assert!(!confirmed);
        assert_eq!(discovery_hits.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert_eq!(revoke_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(
            account(&store),
            None,
            "still forgotten locally, told to disconnect in ChatGPT Settings"
        );
        drop(server);
    }

    #[test]
    fn a_returning_sign_in_with_another_identity_replaces_nothing() {
        let _leaks = crate::leak_check::watch(&["old-refresh"]);
        let fake = Fake::start_with("ada@example.test", "user-99", 200);
        let store = MemorySecretStore::new();
        // The saved account is user-42; the fake hands back user-99's ID token.
        let mut saved = tokens(&jwt("ada@example.test"), 3600, now_unix());
        saved.set_identity("user-42", Some("ada@example.test".into()));
        saved.client_id = "oaiapp_fake1".into();
        super::super::bridge::drive(store.set(TOKENS_KEY, saved.to_secret_json()));
        let e = run_saved(&fake, &store, Some(&saved)).unwrap_err();
        assert!(e.contains("different account"), "{e}");
        let kept = saved_tokens(&store).unwrap();
        assert_eq!(kept.subject, "user-42");
        assert_eq!(kept.refresh_token().expose(), "old-refresh");
    }

    /// Serves a JWKS naming `kid` (the test-vector key material) on every fetch,
    /// counting the fetches.
    struct JwksHttp {
        kid: &'static str,
        hits: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl delu_ports::HttpClient for JwksHttp {
        fn send(
            &self,
            _request: delu_ports::HttpRequest,
        ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>>
        {
            let hits = Arc::clone(&self.hits);
            let kid = self.kid;
            Box::pin(async move {
                hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let json = format!(
                    r#"{{"keys":[{{"kty":"RSA","kid":"{kid}","n":"{TEST_N}","e":"AQAB"}}]}}"#
                );
                Ok(delu_ports::HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: json.into_bytes(),
                })
            })
        }
    }

    fn prime_jwks_cache(kid: &str, fetched: u64) {
        let json =
            format!(r#"{{"keys":[{{"kty":"RSA","kid":"{kid}","n":"{TEST_N}","e":"AQAB"}}]}}"#);
        if let Ok(mut cache) = JWKS_CACHE.lock() {
            *cache = Some((json, fetched));
        }
        if let Ok(mut last) = JWKS_LAST_FETCH.lock() {
            *last = Some(fetched);
        }
    }

    fn tokens_with_id_token(id_token: &str) -> OAuthTokens {
        let body = format!(
            r#"{{"access_token":"a","refresh_token":"r","expires_in":3600,"scope":"chatgpt.tokens.use.direct","id_token":"{id_token}"}}"#
        );
        auth::parse_token_response(
            &delu_ports::HttpResponse {
                status: 200,
                headers: vec![],
                body: body.into_bytes(),
            },
            now_unix(),
            "cid",
            "host",
            None,
        )
        .unwrap()
    }

    fn validate_now(
        tokens: &mut OAuthTokens,
        http: &JwksHttp,
        nonce: Option<&str>,
    ) -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(validate_id_token(tokens, http, "https://jwks.test/", nonce))
    }

    #[test]
    fn jwks_refetch_gate_opens_a_minute_after_the_last_fetch() {
        assert!(refetch_allowed(None, 1_000));
        assert!(!refetch_allowed(Some(1_000), 1_000));
        assert!(!refetch_allowed(Some(1_000), 1_059));
        assert!(refetch_allowed(Some(1_000), 1_060));
        assert!(
            !refetch_allowed(Some(2_000), 1_000),
            "a clock step backwards stays closed"
        );
    }

    #[test]
    fn an_unknown_kid_refetches_the_jwks_once_and_then_verifies() {
        // The cache holds the pre-rotation set, fetched inside its ten minutes
        // but over a minute ago: the rate limit lets one refetch through.
        let id_token = id_token_for("nonce-1", "cid", "user-42", "ada@example.test");
        prime_jwks_cache("old-1", now_unix().saturating_sub(61));
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let http = JwksHttp {
            kid: "test-1",
            hits: Arc::clone(&hits),
        };
        let mut t = tokens_with_id_token(&id_token);
        validate_now(&mut t, &http, Some("nonce-1")).expect("the rotated key verifies");
        assert_eq!(t.subject, "user-42");
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "exactly one forced refetch"
        );
        // A kid the refetched set still lacks keeps the refusal, after one refetch.
        use base64::Engine as _;
        let enc = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        let unknown = id_token.replacen(
            &enc(r#"{"alg":"RS256","kid":"test-1"}"#),
            &enc(r#"{"alg":"RS256","kid":"nope"}"#),
            1,
        );
        prime_jwks_cache("old-1", now_unix().saturating_sub(61));
        let hits2 = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let http2 = JwksHttp {
            kid: "test-1",
            hits: Arc::clone(&hits2),
        };
        let mut t2 = tokens_with_id_token(&unknown);
        let e = validate_now(&mut t2, &http2, Some("nonce-1")).unwrap_err();
        assert!(e.contains("unknown key"), "{e}");
        assert_eq!(
            hits2.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one refetch, no retry loop"
        );
    }

    #[test]
    fn a_sign_in_over_legacy_tokens_without_a_subject_replaces_them() {
        let _leaks = crate::leak_check::watch(&["made-up-sign-in-refresh", "old-access"]);
        let fake = Fake::start_with("ada@example.test", "user-42", 200);
        let store = MemorySecretStore::new();
        // Saved before identity validation: there is no validated subject to match
        // against and no account shown, so a fresh sign-in replaces them.
        let mut saved = legacy_tokens(&jwt("ada@example.test"), 3600, now_unix());
        saved.client_id = "oaiapp_fake1".into();
        super::super::bridge::drive(store.set(TOKENS_KEY, saved.to_secret_json()));
        assert!(saved_tokens(&store).unwrap().subject.is_empty());
        run_saved(&fake, &store, Some(&saved)).expect("a fresh sign-in replaces them");
        let kept = saved_tokens(&store).unwrap();
        assert!(!kept.subject.is_empty(), "now a validated sign-in");
    }

    #[test]
    fn identity_only_grant_is_free_and_plan_grant_is_not() {
        let store = MemorySecretStore::new();
        assert!(!is_free_plan(&store), "signed out is not a Free sign-in");
        assert!(!plan_eligible(&store));
        let body = format!(
            r#"{{"access_token":"{}","refresh_token":"r","expires_in":3600,"scope":"openid profile email"}}"#,
            jwt("ada@example.test")
        );
        let resp = delu_ports::HttpResponse {
            status: 200,
            headers: vec![],
            body: body.into_bytes(),
        };
        let free = auth::parse_token_response(&resp, 1_700_000_000, "cid", "host", None)
            .expect("an identity grant is a sign-in, not MissingScope");
        assert!(free.identity_only() && !free.plan_eligible());
        super::super::bridge::drive(store.set(TOKENS_KEY, free.to_secret_json()))
            .expect("the set answers")
            .expect("the set succeeds");
        assert_eq!(account(&store).as_deref(), Some("ada@example.test"));
        assert!(
            is_free_plan(&store),
            "identity-only reads as the Free state"
        );
        assert!(!plan_eligible(&store));
        let paid = tokens(&jwt("ada@example.test"), 3600, 1_700_000_000);
        super::super::bridge::drive(store.set(TOKENS_KEY, paid.to_secret_json()))
            .expect("the set answers")
            .expect("the set succeeds");
        assert!(!is_free_plan(&store));
    }

    #[test]
    fn a_failing_token_endpoint_signs_nobody_in() {
        let fake = Fake::start("ada@example.test", 500);
        let store = MemorySecretStore::new();
        let e = run(&fake, &store).unwrap_err();
        assert!(e.contains("500"), "{e}");
        assert_eq!(account(&store), None);
    }

    #[test]
    fn a_redirect_with_the_wrong_state_is_ignored() {
        let started = start(0, "urn:uuid:test-host".into(), None).unwrap();
        let uri = started.redirect.redirect_uri().to_owned();
        let addr = uri
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap()
            .to_owned();
        // The real state rides in the authorize URL the browser would open.
        let state = started
            .pending
            .authorize_url
            .split("state=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_owned();
        let h = std::thread::spawn(move || {
            let mut s = TcpStream::connect(&addr).unwrap();
            write!(
                s,
                "GET /auth/callback?code=x&state=forged HTTP/1.1\r\nhost: {addr}\r\n\r\n"
            )
            .unwrap();
            let (head, _) = read_http(&mut s);
            assert!(
                head.contains("400"),
                "the forged callback is refused: {head}"
            );
            let mut s = TcpStream::connect(&addr).unwrap();
            write!(
                s,
                "GET /auth/callback?code=x&state={state} HTTP/1.1\r\nhost: {addr}\r\n\r\n"
            )
            .unwrap();
            let _ = read_http(&mut s);
        });
        // The real callback ends the wait and reaches the (dead) token endpoint.
        let e = sign_in_blocking(
            &started,
            &MemorySecretStore::new(),
            "http://127.0.0.1:1/token",
            "http://127.0.0.1:1/jwks",
        )
        .unwrap_err();
        h.join().unwrap();
        assert!(!e.contains("did not match"), "{e}");
    }

    /// A one-shot token endpoint that answers a refresh with rotated tokens.
    fn refresh_server() -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (_, body) = read_http(&mut s);
            let json = r#"{"access_token":"new-access","refresh_token":"new-refresh","expires_in":3600,"scope":"openid chatgpt.tokens.use.direct"}"#;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                json.len()
            );
            body
        });
        (url, h)
    }

    fn tokens(access: &str, expires_in: u64, now: u64) -> OAuthTokens {
        let body = format!(
            r#"{{"access_token":"{access}","refresh_token":"old-refresh","expires_in":{expires_in},"scope":"chatgpt.tokens.use.direct"}}"#
        );
        let resp = delu_ports::HttpResponse {
            status: 200,
            headers: vec![],
            body: body.into_bytes(),
        };
        let mut t = auth::parse_token_response(&resp, now, "cid", "host", None).unwrap();
        // A stored set a validated sign-in left behind: subject present.
        t.set_identity("user-42", Some("ada@example.test".into()));
        t
    }

    fn legacy_tokens(access: &str, expires_in: u64, now: u64) -> OAuthTokens {
        // As saved before identity validation existed: no subject at all.
        let mut t = tokens(access, expires_in, now);
        t.subject = String::new();
        t.email = None;
        t
    }

    fn bearer_now(b: &Bearer<MemorySecretStore>) -> Result<SecretValue, LlmError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(b.current())
    }

    #[test]
    fn a_fresh_token_is_used_as_it_is() {
        let _leaks = crate::leak_check::watch(&["fresh-access"]);
        let store = MemorySecretStore::new();
        let t = tokens("fresh-access", 3600, now_unix());
        super::super::bridge::drive(store.set(TOKENS_KEY, t.to_secret_json()));
        let b = Bearer::with_token_url(store, "http://127.0.0.1:1/never");
        assert_eq!(bearer_now(&b).unwrap().expose(), "fresh-access");
    }

    #[test]
    fn an_expired_token_is_refreshed_and_the_rotated_set_is_stored() {
        let _leaks =
            crate::leak_check::watch(&["new-access", "new-refresh", "old-access", "old-refresh"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let (url, server) = refresh_server();
        let b = Bearer::with_token_url(store.clone(), &url);
        assert_eq!(bearer_now(&b).unwrap().expose(), "new-access");
        let sent = server.join().unwrap();
        assert!(
            sent.contains("grant_type=refresh_token") && sent.contains("refresh_token=old-refresh"),
            "{sent}"
        );
        let saved = super::super::bridge::drive(store.get(TOKENS_KEY))
            .unwrap()
            .unwrap()
            .unwrap();
        let saved = OAuthTokens::from_secret_json(&saved).unwrap();
        assert_eq!(saved.refresh_token().expose(), "new-refresh");
    }

    /// A09-05: two windows' bearers over one store refresh once between them; the second finds the
    /// rotated set the first saved instead of spending the old refresh token again.
    #[test]
    fn two_bearers_on_one_store_refresh_once() {
        let _leaks = crate::leak_check::watch(&["new-access", "old-access"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        // the endpoint answers one refresh, then is gone
        let (url, server) = refresh_server();
        let one = Bearer::with_token_url(store.clone(), &url);
        let two = Bearer::with_token_url(store.clone(), &url);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (a, b) = rt.block_on(async { futures::join!(one.current(), two.current()) });
        assert_eq!(a.unwrap().expose(), "new-access");
        assert_eq!(b.unwrap().expose(), "new-access");
        server.join().unwrap();
    }

    /// A refresh endpoint answering `status` with `body`, counting its hits.
    fn refresh_server_reply(
        status: u16,
        body: String,
    ) -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        std::thread::JoinHandle<()>,
    ) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/token", l.local_addr().unwrap());
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&hits);
        let h = std::thread::spawn(move || {
            for stream in l.incoming() {
                let Ok(mut s) = stream else { break };
                let (head, _) = read_http(&mut s);
                if head.starts_with("GET /jwks") {
                    let json = format!(
                        r#"{{"keys":[{{"kty":"RSA","kid":"test-1","n":"{TEST_N}","e":"AQAB"}}]}}"#
                    );
                    let _ = write!(
                        s,
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                        json.len()
                    );
                    continue;
                }
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = write!(
                    s,
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                return;
            }
        });
        (url, hits, h)
    }

    #[test]
    fn an_unusable_refresh_token_is_cleared() {
        let _leaks = crate::leak_check::watch(&["old-access"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let (url, _hits, server) =
            refresh_server_reply(400, r#"{"error":"invalid_grant"}"#.to_owned());
        let b = Bearer::with_token_url(store.clone(), &url);
        assert_eq!(bearer_now(&b).unwrap_err(), LlmError::Auth);
        server.join().unwrap();
        assert_eq!(account(&store), None, "the dead token set is forgotten");
    }

    #[test]
    fn a_refresh_from_another_identity_is_refused_and_kept_out() {
        let _leaks = crate::leak_check::watch(&["old-access", "old-refresh"]);
        let store = MemorySecretStore::new();
        let mut saved = tokens("old-access", 10, 0);
        saved.set_identity("user-42", Some("ada@example.test".into()));
        super::super::bridge::drive(store.set(TOKENS_KEY, saved.to_secret_json()));
        let id_token = id_token_for("any-nonce", &saved.client_id, "user-99", "ada@example.test");
        let body = format!(
            r#"{{"access_token":"new-access","refresh_token":"new-refresh","expires_in":3600,"scope":"chatgpt.tokens.use.direct","id_token":"{id_token}"}}"#
        );
        let (url, _hits, server) = refresh_server_reply(200, body);
        let jwks_url = url.replacen("/token", "/jwks", 1);
        let b = Bearer::with_urls(store.clone(), &url, &jwks_url, None);
        assert_eq!(bearer_now(&b).unwrap_err(), LlmError::Auth);
        server.join().unwrap();
        let kept = saved_tokens(&store).unwrap();
        assert_eq!(kept.subject, "user-42");
        assert_eq!(kept.refresh_token().expose(), "old-refresh");
    }

    #[test]
    fn the_file_lock_holds_a_refresh_until_the_other_process_is_done() {
        let _leaks = crate::leak_check::watch(&["new-access", "old-access"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let body = r#"{"access_token":"new-access","refresh_token":"new-refresh","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}"#.to_owned();
        let (url, hits, server) = refresh_server_reply(200, body);
        let lock_path = delu_doc::test_dir::test_dir("delu-chatgpt-refresh").join("refresh.lock");
        let holder = std::fs::File::create(&lock_path).unwrap();
        holder.try_lock().unwrap();
        let bearer = Bearer::with_urls(
            store,
            &url,
            "http://127.0.0.1:1/jwks",
            Some(lock_path.clone()),
        );
        let worker = std::thread::spawn(move || bearer_now(&bearer));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no refresh while another process holds the lock"
        );
        drop(holder);
        let got = worker.join().unwrap();
        assert_eq!(got.unwrap().expose(), "new-access");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        server.join().unwrap();
    }

    #[test]
    fn legacy_tokens_without_a_subject_are_not_usable_and_need_signing_in_again() {
        let _leaks = crate::leak_check::watch(&["fresh-access"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(store.set(
            TOKENS_KEY,
            legacy_tokens("fresh-access", 3600, now_unix()).to_secret_json(),
        ));
        assert!(saved_tokens(&store).unwrap().subject.is_empty());
        let (url, hits, server) = refresh_server_reply(
            200,
            r#"{"access_token":"new-access","refresh_token":"new-refresh","expires_in":3600}"#
                .to_owned(),
        );
        let b = Bearer::with_token_url(store.clone(), &url);
        assert_eq!(
            bearer_now(&b).unwrap_err(),
            LlmError::Auth,
            "even a fresh legacy access token is refused"
        );
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(
            saved_tokens(&store).is_some(),
            "kept until a fresh sign-in replaces them"
        );
        drop(server);
        // A validated set needs no such line.
        let store2 = MemorySecretStore::new();
        super::super::bridge::drive(store2.set(
            TOKENS_KEY,
            tokens("fresh-access", 3600, now_unix()).to_secret_json(),
        ));
        assert!(!saved_tokens(&store2).unwrap().subject.is_empty());
    }

    #[test]
    fn a_held_refresh_lock_times_out_plainly_and_keeps_the_tokens() {
        let _leaks = crate::leak_check::watch(&["old-access"]);
        let store = MemorySecretStore::new();
        super::super::bridge::drive(
            store.set(TOKENS_KEY, tokens("old-access", 10, 0).to_secret_json()),
        );
        let body = r#"{"access_token":"new-access","refresh_token":"new-refresh","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}"#.to_owned();
        let (url, hits, server) = refresh_server_reply(200, body);
        let lock_path = delu_doc::test_dir::test_dir("delu-chatgpt-refresh").join("refresh.lock");
        let holder = std::fs::File::create(&lock_path).unwrap();
        // The lock rides on the file itself: it holds until `holder` drops.
        holder.try_lock().unwrap();
        let mut bearer = Bearer::with_urls(
            store.clone(),
            &url,
            "http://127.0.0.1:1/jwks",
            Some(lock_path.clone()),
        );
        bearer.lock_wait = std::time::Duration::from_millis(150);
        let started = std::time::Instant::now();
        let err = bearer_now(&bearer).unwrap_err();
        assert_eq!(
            err,
            LlmError::Unavailable { status: 0 },
            "a plain unavailable, no hang and no sign-in prompt"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "the wait is bounded"
        );
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no refresh ran under the other process's lock"
        );
        assert!(saved_tokens(&store).is_some(), "credentials kept");
        drop(holder);
        drop(server);
    }

    #[test]
    fn nobody_signed_in_is_an_auth_error() {
        let b = Bearer::with_token_url(MemorySecretStore::new(), "http://127.0.0.1:1/never");
        assert_eq!(bearer_now(&b).unwrap_err(), LlmError::Auth);
    }

    fn bearer_over(b: &Bearer<crate::delu_settings::Secrets>) -> Result<SecretValue, LlmError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(b.current())
    }

    /// The tokens the way a store holds them, read back: what the key state learns from them.
    fn secrets_holding(t: &OAuthTokens) -> (crate::delu_settings::Secrets, Arc<MemorySecretStore>) {
        let store = Arc::new(MemorySecretStore::new());
        super::super::bridge::drive(store.set(TOKENS_KEY, t.to_secret_json()));
        (crate::delu_settings::Secrets::over(store.clone()), store)
    }

    #[test]
    fn a_sign_in_is_named_by_its_account_and_a_legacy_one_is_none() {
        let signed = signin_of(&tokens("a", 3600, now_unix()).to_secret_json()).unwrap();
        assert_eq!(signed.account, "ada@example.test");
        assert!(!signed.free, "the grant names plan usage");
        assert_eq!(
            signin_of(&legacy_tokens("a", 3600, now_unix()).to_secret_json()),
            None,
            "no validated account is no sign-in"
        );
        assert_eq!(signin_of(&SecretValue::new("not json")), None);
    }

    /// A refresh that deletes the tokens is the ordinary end of a ChatGPT sign-in (the refresh
    /// token expired, or the person disconnected Delupad in ChatGPT). The record follows: signed
    /// out, with nothing in use, and Settings offers Sign in.
    #[test]
    fn a_refresh_that_clears_the_tokens_clears_the_record() {
        let _leaks = crate::leak_check::watch(&["old-access"]);
        let (secrets, _store) = secrets_holding(&tokens("old-access", 10, 0));
        let mut reader = crate::delu_settings::ReaderPrefs::default();
        reader.pick_provider(crate::delu_settings::Provider::ChatGpt);
        reader.chatgpt_signin = signin_of(&tokens("old-access", 10, 0).to_secret_json());
        assert!(reader.chatgpt_account().is_some());
        let (url, _hits, server) =
            refresh_server_reply(400, r#"{"error":"invalid_grant"}"#.to_owned());
        let b = Bearer::with_token_url(secrets.clone(), &url);
        assert_eq!(bearer_over(&b).unwrap_err(), LlmError::Auth);
        server.join().unwrap();
        let changes = secrets.keys().take_changes();
        assert!(
            changes.contains(&crate::key_state::RecordChange::SignIn(None)),
            "the bearer's delete told the key state: {changes:?}"
        );
        assert!(crate::key_state::would_change(&changes, &reader));
        for c in &changes {
            c.apply(&mut reader);
        }
        assert_eq!(reader.chatgpt_account(), None);
        assert_eq!(
            reader.provider,
            crate::delu_settings::Provider::NotConnected,
            "signed out leaves nothing in use"
        );
    }

    /// The tokens behind a denied prompt are not a refused sign-in: the bearer says the store
    /// did not answer, so the reader holds (and a person's retry asks again) instead of calling
    /// the account unusable.
    #[test]
    fn a_denied_prompt_on_the_tokens_is_unreachable_not_auth() {
        let _leaks = crate::leak_check::watch(&["fresh-access"]);
        let flaky = Arc::new(crate::key_state::test_support::Flaky::default());
        super::super::bridge::drive(flaky.set(
            TOKENS_KEY,
            tokens("fresh-access", 3600, now_unix()).to_secret_json(),
        ));
        flaky.deny(true);
        let secrets = crate::delu_settings::Secrets::over(flaky.clone());
        let b = Bearer::with_token_url(secrets.clone(), "http://127.0.0.1:1/never");
        assert_eq!(bearer_over(&b).unwrap_err(), LlmError::KeyUnreachable);
        assert!(
            secrets.keys().take_changes().is_empty(),
            "a denial changes nothing the record says"
        );
        flaky.deny(false);
        assert_eq!(bearer_over(&b).unwrap().expose(), "fresh-access");
        assert!(
            secrets.keys().take_hold_changed(),
            "the retry was answered and ended the hold"
        );
    }

    /// Beta 2 wrote no sign-in record. ChatGPT in use counts as signed in at load; the first
    /// request reads the tokens and writes who it is, or finds none and moves to the signed-out
    /// state. The AI is never silently off.
    #[test]
    fn the_first_request_discovers_a_beta_2_sign_in_or_its_absence() {
        let _leaks = crate::leak_check::watch(&["fresh-access"]);
        use crate::delu_settings::{Provider, ReaderPrefs};
        let beta_2_file = || {
            let mut reader = ReaderPrefs::default();
            reader.pick_provider(Provider::ChatGpt);
            crate::key_state::at_load(&mut reader);
            reader
        };
        // The tokens are in the store: the record gets the real account.
        let (secrets, _store) = secrets_holding(&tokens("fresh-access", 3600, now_unix()));
        let mut reader = beta_2_file();
        assert_eq!(
            reader.chatgpt_account(),
            Some(crate::key_state::UNVERIFIED_ACCOUNT)
        );
        let b = Bearer::with_token_url(secrets.clone(), "http://127.0.0.1:1/never");
        assert_eq!(bearer_over(&b).unwrap().expose(), "fresh-access");
        for c in secrets.keys().take_changes() {
            c.apply(&mut reader);
        }
        assert_eq!(reader.chatgpt_account(), Some("ada@example.test"));
        assert_eq!(reader.provider, Provider::ChatGpt, "still in use");
        // No tokens at all: signed out, with nothing in use and Sign in on offer.
        let secrets = crate::delu_settings::Secrets::memory();
        let mut reader = beta_2_file();
        let b = Bearer::with_token_url(secrets.clone(), "http://127.0.0.1:1/never");
        assert_eq!(bearer_over(&b).unwrap_err(), LlmError::Auth);
        for c in secrets.keys().take_changes() {
            c.apply(&mut reader);
        }
        assert_eq!(reader.chatgpt_account(), None);
        assert_eq!(reader.provider, Provider::NotConnected);
    }
}
