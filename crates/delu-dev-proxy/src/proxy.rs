//! Routes, key injection and forwarding.

use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use delu_ports::SecretValue;
use ureq::http::{HeaderName, HeaderValue, Method, Request as UpstreamRequest};
use zeroize::Zeroizing;

use crate::guard::Guard;
use crate::wire::{self, ReadError, Request};

/// How a provider wants its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuthStyle {
    /// `Authorization: Bearer <key>`.
    Bearer,
    /// `x-api-key: <key>` (Anthropic).
    XApiKey,
    /// `x-goog-api-key: <key>` and the bearer form (Google accepts either).
    Google,
}

/// One provider the proxy forwards to: requests to `/<name>/...` go to `<upstream>/...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The first path segment, also the dev key's name (`scripts/dev-keys.sh set <name>`).
    pub name: &'static str,
    /// The provider's base URL, without a trailing slash.
    pub upstream: String,
    /// How the key is sent.
    pub style: AuthStyle,
}

/// The providers of `scripts/dev-keys.sh`, with the base URLs delu-llm talks to.
///
/// A client points its base URL at `http://127.0.0.1:8830/<name>` plus what it would append to the
/// provider's own base: `/anthropic/v1`, `/openai/v1`, `/openrouter/v1`, `/vercel-ai-gateway/v1`.
///
/// ```
/// let routes = delu_dev_proxy::default_routes();
/// let anthropic = routes.iter().find(|r| r.name == "anthropic").unwrap();
/// assert_eq!(anthropic.upstream, "https://api.anthropic.com");
/// ```
#[must_use]
pub fn default_routes() -> Vec<Route> {
    let r = |name, upstream: &str, style| Route {
        name,
        upstream: upstream.to_owned(),
        style,
    };
    vec![
        r("anthropic", "https://api.anthropic.com", AuthStyle::XApiKey),
        r("openai", "https://api.openai.com", AuthStyle::Bearer),
        r("openrouter", "https://openrouter.ai/api", AuthStyle::Bearer),
        // The account root: the chat models are at `/openai/v1`, the decision models (Jev) at
        // `/systemone/v1/systemone`, the model list at `/v1/models`.
        r(
            "opencode-go",
            "https://opencode.ai/inference/go",
            AuthStyle::Bearer,
        ),
        r(
            "vercel-ai-gateway",
            "https://ai-gateway.vercel.sh",
            AuthStyle::Bearer,
        ),
        r(
            "google",
            "https://generativelanguage.googleapis.com",
            AuthStyle::Google,
        ),
        r("deepseek", "https://api.deepseek.com", AuthStyle::Bearer),
    ]
}

/// Where keys come from. In the binary this is the dev keychain, read on every request so a key
/// added or rotated while the proxy runs is used at once.
pub trait KeySource: Send + Sync {
    /// The key called `name`, if there is one.
    fn key(&self, name: &str) -> Option<SecretValue>;
}

/// The dev keychain (`scripts/dev-keys.sh`). Debug builds only.
#[cfg(debug_assertions)]
#[derive(Debug, Default)]
pub struct KeychainKeys(pub delu_native::DevKeys);

#[cfg(debug_assertions)]
impl KeySource for KeychainKeys {
    fn key(&self, name: &str) -> Option<SecretValue> {
        self.0.get(name).ok().flatten()
    }
}

/// Request headers that are never forwarded: the page's own credentials and identity, and the
/// hop-by-hop headers that belong to this connection only.
const DROP_REQUEST: [&str; 22] = [
    "host",
    "origin",
    "referer",
    "cookie",
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "api-key",
    "x-goog-api-key",
    "connection",
    "keep-alive",
    "transfer-encoding",
    "content-length",
    "te",
    "trailer",
    "upgrade",
    "expect",
    "accept-encoding",
    "forwarded",
    "via",
    "x-forwarded-for",
    "x-real-ip",
];

/// Response headers that are not passed back to the page.
const DROP_RESPONSE: [&str; 12] = [
    "connection",
    "keep-alive",
    "transfer-encoding",
    "content-length",
    "te",
    "trailer",
    "upgrade",
    "set-cookie",
    "alt-svc",
    "strict-transport-security",
    "proxy-authenticate",
    "proxy-authorization",
];

/// The request headers to forward: everything but [`DROP_REQUEST`], the `sec-*` browser headers and
/// `access-control-*`.
pub(crate) fn forwarded_headers(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .filter(|(n, _)| {
            let n = n.to_ascii_lowercase();
            !DROP_REQUEST.contains(&n.as_str())
                && !n.starts_with("sec-")
                && !n.starts_with("access-control-")
        })
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect()
}

/// What to do with a request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Answer with an error. `origin` is set when the page may read it (CORS).
    Reject {
        status: u16,
        message: String,
        origin: Option<String>,
    },
    /// Answer a CORS preflight.
    Preflight {
        origin: Option<String>,
        headers: Option<String>,
        private_network: bool,
    },
    /// Forward to route `route`, path `rest` (with its query).
    Forward {
        route: usize,
        rest: String,
        origin: Option<String>,
    },
}

/// The proxy: its routes, its key source and its guard.
pub struct Proxy {
    routes: Vec<Route>,
    keys: Arc<dyn KeySource>,
    guard: Guard,
    agent: ureq::Agent,
    log: Box<dyn Fn(&str) + Send + Sync>,
    /// Host mode only: accept peers in this first-three-octets prefix
    /// (the bound address's /24, where the VM lives). `None` accepts any
    /// peer, as on loopback.
    peer_prefix: Option<[u8; 3]>,
    /// The most requests forwarded upstream for this proxy's lifetime (a live run's spend cap,
    /// enforced on the host that holds the key). `None` forwards without a limit.
    call_cap: Option<usize>,
    /// Requests forwarded upstream so far (counted only under a cap).
    calls: AtomicUsize,
}

/// Host-mode peer rule: with a prefix, only an IPv4 peer in that /24 may
/// connect. Without one (loopback), every peer may.
fn peer_ok(prefix: Option<[u8; 3]>, peer: Option<std::net::IpAddr>) -> bool {
    match (prefix, peer) {
        (None, _) => true,
        (Some(p), Some(std::net::IpAddr::V4(ip))) => ip.octets()[..3] == p,
        (Some(_), _) => false,
    }
}

impl Proxy {
    /// A proxy for `routes`. `log` gets one line per request: the method, the path without its
    /// query and the status. Never a header, a body or a key.
    pub fn new(
        routes: Vec<Route>,
        keys: Arc<dyn KeySource>,
        guard: Guard,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        let config = ureq::Agent::config_builder()
            // A 4xx or 5xx from the provider is an answer for the page, not a failure of ours.
            .http_status_as_error(false)
            // A redirect would carry the key to another host.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_mins(15)))
            .build();
        Self {
            routes,
            keys,
            guard,
            agent: ureq::Agent::new_with_config(config),
            log: Box::new(log),
            peer_prefix: None,
            call_cap: None,
            calls: AtomicUsize::new(0),
        }
    }

    /// Forwards at most `max` requests upstream; every later one is refused with 429 before
    /// the key is read. A live test run passes its spend cap here, so a guest that misbehaves
    /// or under-reports its own usage cannot overspend on the host's key.
    #[must_use]
    pub fn with_call_cap(mut self, max: usize) -> Self {
        self.call_cap = Some(max);
        self
    }

    /// Takes one call from the cap; false once it is spent.
    fn take_call(&self) -> bool {
        let Some(cap) = self.call_cap else {
            return true;
        };
        self.calls
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < cap).then_some(n + 1)
            })
            .is_ok()
    }

    /// Host mode: accept connections only from peers in `prefix` (the
    /// first three octets of the bound address). Pair with
    /// [`crate::bind_host`] and a [`Guard`] from `Guard::with_host`.
    #[must_use]
    pub fn with_peer_prefix(mut self, prefix: [u8; 3]) -> Self {
        self.peer_prefix = Some(prefix);
        self
    }

    /// The route names, for the banner.
    pub fn route_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.routes.iter().map(|r| r.name)
    }

    pub(crate) fn decide(&self, req: &Request) -> Decision {
        let reject = |status, message: &str, origin: Option<&str>| Decision::Reject {
            status,
            message: message.to_owned(),
            origin: origin.map(str::to_owned),
        };
        if !self.guard.host_ok(req.header("host")) {
            return reject(403, "unexpected Host header", None);
        }
        let origin = match req.header("origin") {
            Some(o) if self.guard.origin_ok(o) => Some(o),
            Some(_) => return reject(403, "this origin may not use the dev proxy", None),
            None if req
                .header("sec-fetch-site")
                .is_some_and(|s| s.eq_ignore_ascii_case("cross-site")) =>
            {
                return reject(403, "cross-site requests may not use the dev proxy", None);
            }
            None => None,
        };
        if req.method == "OPTIONS" {
            return Decision::Preflight {
                origin: origin.map(str::to_owned),
                headers: req
                    .header("access-control-request-headers")
                    .map(str::to_owned),
                private_network: req
                    .header("access-control-request-private-network")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true")),
            };
        }
        if req.method != "GET" && req.method != "POST" {
            return reject(405, "GET and POST only", origin);
        }
        let path = req.path();
        let Some(tail) = path.strip_prefix('/') else {
            return reject(400, "bad path", origin);
        };
        let (name, rest_path) = tail.split_once('/').map_or((tail, ""), |(n, r)| (n, r));
        let name = if name == "vercel-gateway" {
            "vercel-ai-gateway"
        } else {
            name
        };
        let Some(route) = self.routes.iter().position(|r| r.name == name) else {
            let known: Vec<&str> = self.route_names().collect();
            return reject(
                404,
                &format!("no such provider; use /{}/...", known.join("/..., /")),
                origin,
            );
        };
        if rest_path.is_empty() || !safe_path(rest_path) {
            return reject(400, "bad path", origin);
        }
        if !endpoint_allowed(&req.method, rest_path) {
            return reject(404, ENDPOINTS_ONLY, origin);
        }
        let query = req.target.find('?').map_or("", |i| &req.target[i..]);
        Decision::Forward {
            route,
            rest: format!("/{rest_path}{query}"),
            origin: origin.map(str::to_owned),
        }
    }

    /// Serves one connection: reads the request, answers it, closes. Never panics on bad input.
    pub fn handle(&self, mut stream: TcpStream) {
        if !peer_ok(self.peer_prefix, stream.peer_addr().ok().map(|a| a.ip())) {
            (self.log)("rejected a peer outside the allowed network");
            return;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(120)));
        let req = match wire::read_request(&mut stream) {
            Ok(r) => r,
            Err(ReadError::Gone) => return,
            Err(ReadError::Reject(status, message)) => {
                (self.log)(&format!("rejected a malformed request ({status})"));
                let _ = reply(&mut stream, status, message, None);
                return;
            }
        };
        let line = format!("{} {}", req.method, req.path());
        match self.decide(&req) {
            Decision::Reject {
                status,
                message,
                origin,
            } => {
                (self.log)(&format!("{line} -> {status} ({message})"));
                let _ = reply(&mut stream, status, &message, origin.as_deref());
            }
            Decision::Preflight {
                origin,
                headers,
                private_network,
            } => {
                (self.log)(&format!("{line} -> 204"));
                let mut h = cors(origin.as_deref());
                if origin.is_some() {
                    h.push((
                        "Access-Control-Allow-Methods".into(),
                        "GET, POST, OPTIONS".into(),
                    ));
                    h.push((
                        "Access-Control-Allow-Headers".into(),
                        headers.unwrap_or_else(|| "content-type".into()),
                    ));
                    h.push(("Access-Control-Max-Age".into(), "600".into()));
                    if private_network {
                        h.push(("Access-Control-Allow-Private-Network".into(), "true".into()));
                    }
                }
                let _ = wire::write_simple(&mut stream, 204, &h, b"");
            }
            Decision::Forward {
                route,
                rest,
                origin,
            } => {
                let status = self.forward(&mut stream, &req, route, &rest, origin.as_deref());
                (self.log)(&format!("{line} -> {status}"));
            }
        }
    }

    /// Sends the request upstream with the key added and streams the answer back. Returns the
    /// status given to the page.
    fn forward(
        &self,
        stream: &mut TcpStream,
        req: &Request,
        route: usize,
        rest: &str,
        origin: Option<&str>,
    ) -> u16 {
        let Some(route) = self.routes.get(route) else {
            let _ = reply(stream, 404, "no such provider", origin);
            return 404;
        };
        if !self.take_call() {
            let msg = format!(
                "the dev proxy's call cap ({}) is spent; restart it for another run",
                self.call_cap.unwrap_or(0)
            );
            let _ = reply(stream, 429, &msg, origin);
            return 429;
        }
        let Some(key) = self.keys.key(route.name) else {
            let msg = format!(
                "no dev key for '{0}'. Add one with: scripts/dev-keys.sh set {0}",
                route.name
            );
            let _ = reply(stream, 401, &msg, origin);
            return 401;
        };
        let upstream = match self.send(req, route, rest, &key) {
            Ok(r) => r,
            Err(why) => {
                let _ = reply(stream, 502, &format!("{}: {why}", route.name), origin);
                return 502;
            }
        };
        let status = upstream.status().as_u16();
        let mut headers: Vec<(String, String)> = upstream
            .headers()
            .iter()
            .filter(|(n, _)| {
                let n = n.as_str();
                !DROP_RESPONSE.contains(&n) && !n.starts_with("access-control-")
            })
            .filter_map(|(n, v)| Some((n.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        headers.extend(cors(origin));
        if wire::write_stream_head(stream, status, &headers).is_err() {
            return status;
        }
        let mut body = upstream.into_body().into_reader();
        let mut buf = [0u8; 8192];
        loop {
            match body.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if wire::write_chunk(stream, &buf[..n]).is_err() {
                        return status;
                    }
                }
            }
        }
        let _ = wire::write_end(stream);
        status
    }

    fn send(
        &self,
        req: &Request,
        route: &Route,
        rest: &str,
        key: &SecretValue,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        let method = Method::from_bytes(req.method.as_bytes()).map_err(|_| "bad method")?;
        let mut builder = UpstreamRequest::builder()
            .method(method)
            .uri(format!("{}{rest}", route.upstream))
            // The body is passed as it is, so ask for it as it is.
            .header("accept-encoding", "identity");
        for (n, v) in forwarded_headers(&req.headers) {
            if let (Ok(n), Ok(v)) = (
                HeaderName::from_bytes(n.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                builder = builder.header(n, v);
            }
        }
        for (n, v) in auth_headers(route.style, key)? {
            builder = builder.header(n, v);
        }
        let request = builder
            .body(req.body.clone())
            .map_err(|_| "could not build the request")?;
        self.agent
            .run(request)
            // ureq's error text can name the URL; say only what kind of failure it was.
            .map_err(|e| match e {
                ureq::Error::Timeout(_) => "the provider timed out".to_owned(),
                ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
                    "could not reach the provider".to_owned()
                }
                _ => "the request failed".to_owned(),
            })
    }
}

/// The header or headers that carry `key`, marked sensitive so they never show in a `Debug`.
fn auth_headers(
    style: AuthStyle,
    key: &SecretValue,
) -> Result<Vec<(&'static str, HeaderValue)>, String> {
    let value = |text: Zeroizing<String>| {
        let mut v =
            HeaderValue::from_str(&text).map_err(|_| "the dev key is not usable as a header")?;
        v.set_sensitive(true);
        Ok::<_, String>(v)
    };
    let bearer = || value(Zeroizing::new(format!("Bearer {}", key.expose())));
    let plain = || value(Zeroizing::new(key.expose().to_owned()));
    Ok(match style {
        AuthStyle::Bearer => vec![("authorization", bearer()?)],
        AuthStyle::XApiKey => vec![("x-api-key", plain()?)],
        AuthStyle::Google => vec![("x-goog-api-key", plain()?), ("authorization", bearer()?)],
    })
}

/// The endpoints the app calls, by method and by the path under the route. The proxy adds a real
/// key, so everything else a provider exposes at that host stays out of a page's reach: a new
/// endpoint the app needs is one line and one test, and a 404 says so.
const ENDPOINTS: &[(&str, &str)] = &[
    ("POST", "v1/messages"),
    ("POST", "v1/chat/completions"),
    ("POST", "v1/responses"),
    ("GET", "v1/models"),
    ("POST", "v1beta/openai/chat/completions"),
    ("GET", "v1beta/openai/models"),
    ("POST", "openai/v1/chat/completions"),
    ("POST", "openai/v1/responses"),
    ("POST", "systemone/v1/systemone"),
];

/// The message a request outside the table gets.
const ENDPOINTS_ONLY: &str = "the dev proxy forwards only the app's endpoints";

/// Whether `method path` is exactly one of the app's endpoints (no trailing slash, no suffix).
fn endpoint_allowed(method: &str, path: &str) -> bool {
    ENDPOINTS.contains(&(method, path))
}

/// A path that stays under the route's base: no `..` or encoded dots and slashes, no backslashes,
/// no control characters.
fn safe_path(p: &str) -> bool {
    let lower = p.to_ascii_lowercase();
    !p.split('/').any(|s| s == "..")
        && !lower.contains("%2e")
        && !lower.contains("%2f")
        && !lower.contains("%5c")
        && !p.contains('\\')
        && !p.chars().any(char::is_control)
}

/// The CORS headers for a page allowed to read the answer.
fn cors(origin: Option<&str>) -> Vec<(String, String)> {
    origin.map_or_else(Vec::new, |o| {
        vec![
            ("Access-Control-Allow-Origin".into(), o.to_owned()),
            ("Vary".into(), "Origin".into()),
            ("Access-Control-Expose-Headers".into(), "*".into()),
        ]
    })
}

/// A short JSON error the page can read.
fn reply(
    stream: &mut TcpStream,
    status: u16,
    message: &str,
    origin: Option<&str>,
) -> std::io::Result<()> {
    let body = format!("{{\"error\":{{\"message\":{}}}}}", json_string(message));
    let mut h = cors(origin);
    h.push(("Content-Type".into(), "application/json".into()));
    wire::write_simple(stream, status, &h, body.as_bytes())
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn host_mode_peers_are_the_bound_address_24_only() {
        use std::net::{IpAddr, Ipv4Addr};
        let p = Some([192, 168, 64]);
        assert!(peer_ok(
            p,
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 64, 37)))
        ));
        assert!(peer_ok(p, Some(IpAddr::V4(Ipv4Addr::new(192, 168, 64, 1)))));
        assert!(!peer_ok(
            p,
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 65, 1)))
        ));
        assert!(!peer_ok(p, Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)))));
        assert!(!peer_ok(p, Some(IpAddr::V4(Ipv4Addr::LOCALHOST))));
        assert!(!peer_ok(p, None));
        // Loopback mode keeps accepting every peer.
        assert!(peer_ok(None, Some(IpAddr::V4(Ipv4Addr::LOCALHOST))));
        assert!(peer_ok(None, None));
    }

    #[test]
    fn the_pages_credentials_and_browser_headers_are_not_forwarded() {
        let headers = h(&[
            ("Content-Type", "application/json"),
            ("anthropic-version", "2023-06-01"),
            ("Authorization", "Bearer from-the-page"),
            ("X-Api-Key", "from-the-page"),
            ("x-goog-api-key", "from-the-page"),
            ("Cookie", "a=b"),
            ("Origin", "http://localhost:8080"),
            ("Referer", "http://localhost:8080/"),
            ("Sec-Fetch-Mode", "cors"),
            ("Access-Control-Request-Headers", "x"),
            ("Accept-Encoding", "gzip"),
            ("Content-Length", "5"),
            ("X-Forwarded-For", "1.2.3.4"),
            // OpenCode Go (and Zen) route by this header; the proxy must
            // forward it untouched or upstream answers 400 MissingSessionID.
            ("x-opencode-session", "delu-note-1"),
        ]);
        let kept: Vec<&str> = forwarded_headers(&headers)
            .iter()
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(
            kept,
            ["Content-Type", "anthropic-version", "x-opencode-session"]
        );
    }

    #[test]
    fn paths_cannot_leave_the_route() {
        for ok in ["v1/messages", "v1/models/gemini:generate", "v1/a%20b"] {
            assert!(safe_path(ok), "{ok}");
        }
        for bad in ["../x", "v1/../x", "v1/%2e%2E/x", "v1%2fx", "a\\b", "a\nb"] {
            assert!(!safe_path(bad), "{bad}");
        }
    }

    #[test]
    fn only_the_apps_endpoints_are_forwarded() {
        for (method, path) in ENDPOINTS {
            assert!(endpoint_allowed(method, path), "{method} {path}");
        }
        for (method, path) in [
            ("POST", "v1/messages/"),
            ("POST", "v1/complete"),
            ("POST", "v1/messages/count_tokens"),
            ("POST", "v1beta/models/gemini:generateContent"),
            ("GET", "v1/messages"),
            ("POST", "v1/models"),
            ("GET", "v1/chat/completions"),
            ("GET", "systemone/v1/systemone"),
            ("POST", "openai/v1/responses/"),
            ("GET", "openai/v1/responses"),
            ("POST", "openai/v1/unknown"),
        ] {
            assert!(!endpoint_allowed(method, path), "{method} {path}");
        }
    }

    #[test]
    fn the_call_cap_refuses_past_its_limit() {
        struct NoKeys;
        impl KeySource for NoKeys {
            fn key(&self, _: &str) -> Option<SecretValue> {
                None
            }
        }
        let proxy = Proxy::new(Vec::new(), Arc::new(NoKeys), Guard::new(8830, None), |_| {})
            .with_call_cap(2);
        assert!(proxy.take_call());
        assert!(proxy.take_call());
        assert!(!proxy.take_call());
        assert!(!proxy.take_call());
        let open = Proxy::new(Vec::new(), Arc::new(NoKeys), Guard::new(8830, None), |_| {});
        assert!((0..100).all(|_| open.take_call()));
    }

    #[test]
    fn errors_are_valid_json() {
        assert_eq!(json_string("a \"b\" \\ c"), "\"a \\\"b\\\" \\\\ c\"");
        assert_eq!(json_string("x\ny"), "\"x y\"");
    }

    #[test]
    fn the_auth_headers_carry_the_key_marked_sensitive() {
        let key = SecretValue::new("sk-test");
        let a = auth_headers(AuthStyle::XApiKey, &key).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].0, "x-api-key");
        assert!(a[0].1.is_sensitive());
        assert_eq!(a[0].1.to_str().unwrap(), "sk-test");
        let b = auth_headers(AuthStyle::Bearer, &key).unwrap();
        assert_eq!(b[0].1.to_str().unwrap(), "Bearer sk-test");
        assert_eq!(auth_headers(AuthStyle::Google, &key).unwrap().len(), 2);
        assert!(format!("{:?}", b[0].1).contains("Sensitive"));
        assert!(auth_headers(AuthStyle::Bearer, &SecretValue::new("bad\nkey")).is_err());
    }
}
