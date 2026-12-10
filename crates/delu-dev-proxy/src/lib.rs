//! Development only: a localhost proxy for the web build.
//!
//! A browser cannot read the OS keychain, and the key must never reach the page. So in a debug web
//! build the provider list gains "<Provider> via dev proxy", which calls this proxy on
//! `127.0.0.1:8830` instead of the provider. The proxy forwards `/anthropic/...`, `/openai/...`,
//! `/openrouter/...` and the other routes ([`default_routes`]) to the real API, adds the key
//! from the dev keychain (`scripts/keys.sh`, read through delu-native's `DevKeys`) and adds CORS
//! headers. The page sends a placeholder key, which the proxy discards.
//!
//! Safety, in short: it binds to loopback only, unless `--host` opts into one RFC 1918 local
//! address for a VM on the NAT network (peer /24 only, every `Origin` refused; see
//! [`bind_host`]); it answers only requests whose `Host` is its own
//! address and whose `Origin` (when there is one) is a page on localhost ([`Guard`]); it never
//! forwards the page's own credentials; it never follows a redirect; it logs a method, a path and
//! a status, never a header, a body or a key. A release build has no dev keys to read, so the
//! binary refuses to start there.
//!
//! ```text
//! scripts/dev-proxy                 # listens on 127.0.0.1:8830
//! ```
#![cfg(not(target_arch = "wasm32"))]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod guard;
mod proxy;
mod wire;

use std::io;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub use guard::Guard;
#[cfg(debug_assertions)]
pub use proxy::KeychainKeys;
pub use proxy::{AuthStyle, KeySource, Proxy, Route, default_routes};

/// The port the proxy listens on unless told otherwise. The web build's "via dev proxy" providers use it.
pub const DEFAULT_PORT: u16 = 8830;

/// Most connections served at once; more are dropped at once.
const MAX_CONNECTIONS: usize = 64;

/// Serves `listener` forever, one thread per connection. The listener should be bound to
/// loopback; [`bind`] does that.
///
/// # Errors
/// Only if accepting connections fails for good.
pub fn serve(listener: &TcpListener, proxy: &Arc<Proxy>) -> io::Result<()> {
    let active = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        if active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            continue;
        }
        active.fetch_add(1, Ordering::Relaxed);
        let (proxy, active) = (Arc::clone(proxy), Arc::clone(&active));
        let spawned = std::thread::Builder::new().name("dev-proxy".into()).spawn({
            let active = Arc::clone(&active);
            move || {
                proxy.handle(stream);
                active.fetch_sub(1, Ordering::Relaxed);
            }
        });
        if spawned.is_err() {
            active.fetch_sub(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// Binds `127.0.0.1:port`. Never any other address: the proxy adds a real key to what it forwards.
///
/// # Errors
/// If the port is taken.
pub fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
}

/// Binds `ip:port` for host mode (`--host`): `ip` must be an RFC 1918
/// private address (the NAT gateway a VM reaches); the unspecified and
/// every public address are refused. Binding also fails when `ip` is not
/// a local interface address, so a typo cannot widen the listener.
///
/// # Errors
/// If `ip` is not private, or the port is taken, or `ip` is not local.
pub fn bind_host(ip: std::net::Ipv4Addr, port: u16) -> io::Result<TcpListener> {
    if !ip.is_private() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--host must be an RFC 1918 private address (e.g. 192.168.64.1)",
        ));
    }
    TcpListener::bind((ip, port))
}
