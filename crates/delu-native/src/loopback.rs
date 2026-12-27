//! A loopback HTTP listener for OAuth redirects ([`OAuthRedirect`] over `std::net`).
//!
//! Bind it first, then open the browser. It answers exactly one valid redirect with a small
//! "you can close this tab" page; requests for other paths get a 404 and are ignored. It only
//! listens on `127.0.0.1`.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use delu_ports::{CallbackParams, OAuthRedirect, PortError, PortFuture};
use futures::channel::oneshot;

use crate::chatgpt_auth::REDIRECT_PATH;

/// How often the listener looks for a connection while it waits. Sign-in takes seconds at
/// best, so a slow tick costs nothing the person notices and wakes the CPU four times less.
const POLL: Duration = Duration::from_millis(100);
const MAX_REQUEST: usize = 16 * 1024;

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Delupad</title><body style=\"font-family:system-ui;margin:3rem\"><h2>Signed in</h2><p>You can close this tab and return to Delupad.</p></body>";

/// A bound loopback listener.
///
/// ```
/// use delu_native::LoopbackRedirect;
/// use delu_ports::OAuthRedirect;
/// let l = LoopbackRedirect::bind(0)?; // 0 picks a free port
/// assert!(l.redirect_uri().starts_with("http://127.0.0.1:"));
/// assert!(l.redirect_uri().ends_with("/auth/callback"));
/// # Ok::<(), std::io::Error>(())
/// ```
#[derive(Debug)]
pub struct LoopbackRedirect {
    listener: TcpListener,
    uri: String,
    /// The OAuth `state` this sign-in sent. A callback carrying another one (a web page poking
    /// the port) is answered with an error and the listener keeps waiting.
    expected_state: Option<String>,
}

impl LoopbackRedirect {
    /// Binds `127.0.0.1:port` (0 for any free port).
    ///
    /// # Errors
    /// The I/O error when the port is taken.
    pub fn bind(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            uri: format!("http://127.0.0.1:{port}{REDIRECT_PATH}"),
            expected_state: None,
        })
    }

    /// Accepts only a callback whose `state` is `state` (the one this sign-in sent); any other
    /// request to the redirect path is refused and the listener keeps waiting, so a stray
    /// request cannot end the sign-in.
    #[must_use]
    pub fn expecting_state(mut self, state: impl Into<String>) -> Self {
        self.expected_state = Some(state.into());
        self
    }
}

/// Splits `GET /auth/callback?code=x HTTP/1.1` into decoded query pairs, or `None` when the
/// request is not a GET for the redirect path.
///
/// ```
/// use delu_native::parse_redirect_request;
/// let p = parse_redirect_request("GET /auth/callback?code=a%20b&state=s HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
/// assert_eq!(p.get("code"), Some("a b"));
/// assert!(parse_redirect_request("GET /other?code=a HTTP/1.1\r\n\r\n").is_none());
/// assert!(parse_redirect_request("POST /auth/callback HTTP/1.1\r\n\r\n").is_none());
/// ```
pub fn parse_redirect_request(request: &str) -> Option<CallbackParams> {
    parse_get_request(request, REDIRECT_PATH)
}

/// The decoded query pairs of a `GET` for `path`, or `None` for any other request.
///
/// ```
/// use delu_native::parse_get_request;
/// let p = parse_get_request("GET /callback?code=a HTTP/1.1\r\n\r\n", "/callback").unwrap();
/// assert_eq!(p.get("code"), Some("a"));
/// ```
pub fn parse_get_request(request: &str, path: &str) -> Option<CallbackParams> {
    let line = request.lines().next()?;
    let mut it = line.split_whitespace();
    if it.next()? != "GET" {
        return None;
    }
    let target = it.next()?;
    let (asked, query) = target.split_once('?').unwrap_or((target, ""));
    if asked != path {
        return None;
    }
    let pairs = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (pct_decode(k), pct_decode(v))
        })
        .collect();
    Some(CallbackParams::new(pairs))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        match c {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = s
                    .get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(v) = hex {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < MAX_REQUEST && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\ncache-control: no-store\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(msg.as_bytes());
    let _ = stream.flush();
}

fn serve(
    listener: &TcpListener,
    timeout_ms: u64,
    expected_state: Option<&str>,
) -> Result<CallbackParams, PortError> {
    let tick = u64::try_from(POLL.as_millis()).unwrap_or(100).max(1);
    let ticks = timeout_ms / tick + 1;
    for _ in 0..ticks {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let req = read_request(&mut stream);
                match parse_redirect_request(&req) {
                    Some(params)
                        if expected_state.is_some_and(|s| params.get("state") != Some(s)) =>
                    {
                        respond(&mut stream, "400 Bad Request", "not this sign-in");
                    }
                    Some(params) => {
                        respond(&mut stream, "200 OK", DONE_PAGE);
                        return Ok(params);
                    }
                    None => respond(&mut stream, "404 Not Found", "not found"),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(e) => return Err(PortError::Io(format!("loopback listener: {e}"))),
        }
    }
    Err(PortError::Io(
        "timed out waiting for the browser to return".into(),
    ))
}

impl OAuthRedirect for LoopbackRedirect {
    fn redirect_uri(&self) -> &str {
        &self.uri
    }

    fn wait_for_callback(
        &self,
        timeout_ms: u64,
    ) -> PortFuture<'_, Result<CallbackParams, PortError>> {
        let listener = match self.listener.try_clone() {
            Ok(l) => l,
            Err(e) => return Box::pin(std::future::ready(Err(PortError::Io(e.to_string())))),
        };
        let (tx, rx) = oneshot::channel();
        let expected = self.expected_state.clone();
        let spawned = thread::Builder::new()
            .name("delu-oauth-loopback".into())
            .spawn(move || {
                let _ = tx.send(serve(&listener, timeout_ms, expected.as_deref()));
            });
        Box::pin(async move {
            spawned.map_err(|e| PortError::Io(format!("cannot start the listener thread: {e}")))?;
            rx.await
                .map_err(|_| PortError::Io("the listener stopped".into()))?
        })
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    fn spawn_client<T: Send + 'static>(
        f: impl FnOnce() -> T + Send + 'static,
    ) -> thread::JoinHandle<T> {
        thread::Builder::new().spawn(f).unwrap()
    }

    fn get(uri: &str, path_and_query: &str) -> String {
        let port: u16 = uri
            .rsplit(':')
            .next()
            .and_then(|r| r.split('/').next())
            .unwrap()
            .parse()
            .unwrap();
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(
            s,
            "GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn a_callback_with_another_state_is_refused_and_the_wait_goes_on() {
        let l = LoopbackRedirect::bind(0).unwrap().expecting_state("mine");
        let uri = l.redirect_uri().to_owned();
        let wait = l.wait_for_callback(5_000);
        let client = spawn_client(move || {
            let stray = get(&uri, "/auth/callback?state=x");
            let real = get(&uri, "/auth/callback?code=c&state=mine");
            (stray, real)
        });
        let params = block_on(wait).unwrap();
        assert_eq!(params.get("code"), Some("c"));
        let (stray, real) = client.join().unwrap();
        assert!(stray.starts_with("HTTP/1.1 400"), "{stray}");
        assert!(real.starts_with("HTTP/1.1 200 OK"));
    }

    #[test]
    fn receives_the_redirect_and_answers_with_a_page() {
        let l = LoopbackRedirect::bind(0).unwrap();
        let uri = l.redirect_uri().to_owned();
        let wait = l.wait_for_callback(5_000);
        let client =
            spawn_client(move || get(&uri, "/auth/callback?code=c%2F1&state=s+t&client_id=abc"));
        let params = block_on(wait).unwrap();
        assert_eq!(params.get("code"), Some("c/1"));
        assert_eq!(params.get("state"), Some("s t"));
        assert_eq!(params.get("client_id"), Some("abc"));
        let page = client.join().unwrap();
        assert!(page.starts_with("HTTP/1.1 200 OK") && page.contains("close this tab"));
    }

    #[test]
    fn ignores_other_paths_until_the_real_redirect() {
        let l = LoopbackRedirect::bind(0).unwrap();
        let uri = l.redirect_uri().to_owned();
        let wait = l.wait_for_callback(5_000);
        let client = spawn_client(move || {
            (
                get(&uri, "/favicon.ico"),
                get(&uri, "/auth/callback?code=ok"),
            )
        });
        let params = block_on(wait).unwrap();
        assert_eq!(params.get("code"), Some("ok"));
        let (first, _) = client.join().unwrap();
        assert!(first.starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn times_out_and_reports_denials_as_params() {
        let l = LoopbackRedirect::bind(0).unwrap();
        let err = block_on(l.wait_for_callback(60)).unwrap_err();
        assert!(matches!(err, PortError::Io(m) if m.contains("timed out")));
        let uri = l.redirect_uri().to_owned();
        let wait = l.wait_for_callback(5_000);
        let c = spawn_client(move || get(&uri, "/auth/callback?error=access_denied&state=s"));
        let p = block_on(wait).unwrap();
        c.join().unwrap();
        assert_eq!(p.get("error"), Some("access_denied"));
    }

    #[test]
    fn a_port_in_use_is_an_error_and_binding_is_loopback_only() {
        let a = LoopbackRedirect::bind(0).unwrap();
        let port: u16 = a
            .redirect_uri()
            .rsplit(':')
            .next()
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(LoopbackRedirect::bind(port).is_err());
        assert!(a.listener.local_addr().unwrap().ip().is_loopback());
    }

    #[test]
    fn request_parsing_and_decoding_edge_cases() {
        let p = parse_redirect_request("GET /auth/callback HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(p.pairs().len(), 0);
        let p = parse_redirect_request("GET /auth/callback?a&b=&=c&&d=%zz%4 HTTP/1.1").unwrap();
        assert_eq!(p.get("a"), Some(""));
        assert_eq!(p.get("d"), Some("%zz%4"));
        assert!(parse_redirect_request("").is_none());
        assert!(parse_redirect_request("GET").is_none());
        assert_eq!(pct_decode("%E2%82%AC"), "\u{20ac}");
        assert_eq!(pct_decode("%"), "%");
    }
}
