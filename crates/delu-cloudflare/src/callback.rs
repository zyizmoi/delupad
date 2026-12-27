//! Where the browser comes back to: `http://localhost:<port>/callback`, on this computer's
//! loopback addresses only (`localhost` may be either of the two). Dropping the [`Callback`]
//! closes it.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use delu_ports::CallbackParams;
use tokio::time::Instant;

const PATH: &str = "/callback";
const MAX_REQUEST: usize = 16 * 1024;
/// The whole request, however slowly it trickles in: the set-up's thread reads it, and
/// looks at cancel only afterwards.
const READ_FOR: Duration = Duration::from_secs(2);

pub(crate) struct Callback {
    listeners: Vec<TcpListener>,
    port: u16,
}

impl Callback {
    /// Listens on the first of `ports` that is free.
    ///
    /// # Errors
    /// The last port's error; `AddrInUse` when all are taken.
    pub(crate) fn bind(ports: &[u16]) -> io::Result<Self> {
        let mut failed = io::Error::from(io::ErrorKind::InvalidInput);
        for &port in ports {
            match Self::bind_port(port) {
                Ok(callback) => return Ok(callback),
                Err(e) => failed = e,
            }
        }
        Err(failed)
    }

    /// Fails when either loopback address has the port in use: whoever holds one of them
    /// could be given the browser.
    fn bind_port(port: u16) -> io::Result<Self> {
        let first = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
        let port = first.local_addr()?.port();
        let mut listeners = vec![first];
        match TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))) {
            Ok(second) => listeners.push(second),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => return Err(e),
            // A computer without IPv6.
            Err(_) => {}
        }
        for listener in &listeners {
            listener.set_nonblocking(true)?;
        }
        Ok(Self { listeners, port })
    }

    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://localhost:{}{PATH}", self.port)
    }

    /// Takes whatever has connected. Returns the query of the one request that carries
    /// `state`, after its page has been sent; anything else is answered and forgotten.
    pub(crate) fn poll(&self, state: &str) -> Option<CallbackParams> {
        self.listeners.iter().find_map(|listener| {
            let (mut stream, _) = listener.accept().ok()?;
            self.answer(&mut stream, state)
        })
    }

    fn answer(&self, stream: &mut TcpStream, state: &str) -> Option<CallbackParams> {
        let request = read(stream);
        let host = format!("localhost:{}", self.port);
        let ours = request.lines().any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.eq_ignore_ascii_case("host") && value.trim() == host
            })
        });
        let Some(params) = delu_native::parse_get_request(&request, PATH).filter(|_| ours) else {
            respond(stream, "404 Not Found", "", "There is nothing here.");
            return None;
        };
        if !same(params.get("state").unwrap_or_default(), state) {
            respond(
                stream,
                "400 Bad Request",
                "",
                "This link is not from the sign-in Delupad is waiting for. Nothing was done.",
            );
            return None;
        }
        let (heading, words) = if params.get("code").is_some() {
            (
                "Delupad is connected",
                "You can close this page and go back to Delupad.",
            )
        } else {
            (
                "Setup cancelled",
                "Nothing was changed. You can close this page.",
            )
        };
        respond(stream, "200 OK", heading, words);
        Some(params)
    }
}

/// Compares in a time that does not depend on where the two differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && std::hint::black_box(
            a.bytes()
                .zip(b.bytes())
                .fold(0, |diff, (x, y)| diff | (x ^ y)),
        ) == 0
}

fn read(stream: &mut TcpStream) -> String {
    // An accepted socket inherits "do not block" on some systems.
    let _ = stream.set_nonblocking(false);
    let until = Instant::now() + READ_FOR;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < MAX_REQUEST && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        // A zero time limit is an error, and ends the read too.
        if stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn respond(stream: &mut TcpStream, status: &str, heading: &str, words: &str) {
    let heading = match heading {
        "" => String::new(),
        heading => format!("<h1 style=\"font-size:22px\">{heading}</h1>"),
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Delupad</title><main style=\"font:16px/1.5 system-ui;max-width:28em;margin:20vh auto;padding:0 24px;text-align:center\">{heading}<p>{words}</p></main>"
    );
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
    let _ = stream.flush();
}
