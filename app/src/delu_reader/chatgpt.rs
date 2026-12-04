//! "Sign in with ChatGPT" on desktop: the PKCE flow of `delu_native::chatgpt_auth` over a loopback
//! redirect, with the tokens kept in the secret store.
//!
//! The browser is opened by the caller (`start` only builds the URL), so tests can stand in a fake
//! browser and a fake authorize/token server. Nothing here talks to the real service by itself.

#![cfg(not(target_family = "wasm"))]

use std::time::{SystemTime, UNIX_EPOCH};

use delu_js_host::ReqwestClient;
use delu_native::LoopbackRedirect;
use delu_native::chatgpt_auth::{self as auth, OAuthTokens, PendingSignIn, Pkce, SignInConfig};
use delu_ports::{HttpClient, OAuthRedirect, SecretStore};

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
pub(crate) fn start(port: u16) -> Result<Started, String> {
    let redirect = LoopbackRedirect::bind(port)
        .map_err(|e| format!("Could not listen for the sign-in: {e}"))?;
    let id = || uuid::Uuid::new_v4();
    let mut pkce = [0u8; 32];
    pkce[..16].copy_from_slice(id().as_bytes());
    pkce[16..].copy_from_slice(id().as_bytes());
    let cfg = SignInConfig::new(auth::new_host_id(*id().as_bytes()));
    let pending = auth::begin_sign_in(
        &cfg,
        redirect.redirect_uri(),
        Pkce::from_random(pkce),
        &id().simple().to_string(),
        &id().simple().to_string(),
    );
    Ok(Started { pending, redirect })
}

/// The account name to show: the email claim of the access token.
pub(crate) fn account_of(tokens: &OAuthTokens) -> String {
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

/// Waits for the redirect, exchanges the code at `token_url`, stores the tokens and returns the
/// account name.
pub(crate) async fn finish<H, S>(
    started: &Started,
    http: &H,
    store: &S,
    token_url: &str,
) -> Result<String, String>
where
    H: HttpClient + ?Sized,
    S: SecretStore + ?Sized,
{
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
    let tokens = auth::parse_token_response(
        &resp,
        now_unix(),
        &client_id,
        started.pending.ext_agent_host_id(),
        None,
    )
    .map_err(|e| e.to_string())?;
    store
        .set(TOKENS_KEY, tokens.to_secret_json())
        .await
        .map_err(|e| format!("Could not save the sign-in: {e}"))?;
    Ok(account_of(&tokens))
}

/// `finish` on a private runtime with reqwest, for a background thread.
pub(crate) fn sign_in_blocking<S: SecretStore + ?Sized>(
    started: &Started,
    store: &S,
    token_url: &str,
) -> Result<String, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(finish(started, &ReqwestClient::new(), store, token_url))
}

/// The signed-in account, if tokens are stored.
pub(crate) fn account<S: SecretStore + ?Sized>(store: &S) -> Option<String> {
    let secret = super::bridge::drive(store.get(TOKENS_KEY))
        .and_then(Result::ok)
        .flatten()?;
    OAuthTokens::from_secret_json(&secret)
        .ok()
        .map(|t| account_of(&t))
}

/// Forgets the tokens.
pub(crate) fn sign_out<S: SecretStore + ?Sized>(store: &S) {
    let _ = super::bridge::drive(store.delete(TOKENS_KEY));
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
            if b[i] == b'%' && i + 2 < b.len() + 0 {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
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

    impl Fake {
        fn start(email: &'static str, token_status: u16) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&seen);
            std::thread::spawn(move || {
                let mut challenge = String::new();
                for stream in listener.incoming() {
                    let Ok(mut s) = stream else { break };
                    let (head, body) = read_http(&mut s);
                    let line = head.lines().next().unwrap_or("").to_owned();
                    let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let resp = if target.starts_with("/authorize") {
                        challenge = query(&target, "code_challenge").unwrap_or_default();
                        let redirect =
                            pct_decode(&query(&target, "redirect_uri").unwrap_or_default());
                        let state = query(&target, "state").unwrap_or_default();
                        log.lock().unwrap().push(format!(
                            "authorize {}",
                            query(&target, "code_challenge_method").unwrap_or_default()
                        ));
                        format!(
                            "HTTP/1.1 302 Found\r\nlocation: {redirect}?code=c0de&state={state}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        )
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
                            let json = format!(
                                r#"{{"access_token":"{}","refresh_token":"r-1","expires_in":3600,"scope":"openid chatgpt.tokens.use.direct"}}"#,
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
        let started = start(0).unwrap();
        let url = started.pending.authorize_url.clone();
        let browser = std::thread::scope(|sc| {
            let h = sc.spawn(|| fake_browser(fake, &url));
            let r = sign_in_blocking(&started, store, &format!("{}/token", fake.origin));
            h.join().unwrap();
            r
        });
        browser
    }

    #[test]
    fn signing_in_stores_the_tokens_and_shows_the_account() {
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
    fn signing_out_forgets_the_tokens() {
        let fake = Fake::start("ada@example.test", 200);
        let store = MemorySecretStore::new();
        run(&fake, &store).unwrap();
        sign_out(&store);
        assert_eq!(account(&store), None);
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
    fn a_redirect_with_the_wrong_state_is_refused() {
        let started = start(0).unwrap();
        let uri = started.redirect.redirect_uri().to_owned();
        let addr = uri
            .trim_start_matches("http://")
            .split('/')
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
            let _ = read_http(&mut s);
        });
        let e = sign_in_blocking(
            &started,
            &MemorySecretStore::new(),
            "http://127.0.0.1:1/token",
        )
        .unwrap_err();
        h.join().unwrap();
        assert!(e.contains("did not match"), "{e}");
    }
}
