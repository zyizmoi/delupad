//! Who may talk to the proxy: pages served from this machine only.

/// The checks on a request's `Host` and `Origin` headers.
///
/// The proxy adds a real key to what it forwards, so a web page on another site must not be able to
/// use it (a "simple" cross-site POST needs no preflight), and DNS rebinding must not either. Both
/// are closed here: the `Host` must be this proxy's own loopback address and an `Origin`, when
/// there is one, must be a page on `localhost`, `127.0.0.1` or `[::1]`.
///
/// ```
/// use delu_dev_proxy::Guard;
/// let g = Guard::new(8830, None);
/// assert!(g.host_ok(Some("127.0.0.1:8830")));
/// assert!(!g.host_ok(Some("evil.example:8830")));
/// assert!(g.origin_ok("http://localhost:8080"));
/// assert!(!g.origin_ok("https://evil.example"));
/// assert!(!Guard::new(8830, Some(vec![8080])).origin_ok("http://localhost:9999"));
/// ```
#[derive(Clone, Debug)]
pub struct Guard {
    port: u16,
    ports: Option<Vec<u16>>,
    /// Host mode (`--host`): bound to this non-loopback local address for a
    /// VM on the NAT network. Its requests carry no `Origin` (a native app);
    /// any `Origin` is refused. `None` is the loopback default.
    host: Option<std::net::Ipv4Addr>,
}

impl Guard {
    /// A guard for a proxy listening on `port`. With `allowed_ports`, only pages served from those
    /// localhost ports may call it; with `None`, a page on any localhost port may.
    #[must_use]
    pub fn new(port: u16, allowed_ports: Option<Vec<u16>>) -> Self {
        Self {
            port,
            ports: allowed_ports,
            host: None,
        }
    }

    /// A guard for host mode: listening on `host` (an RFC 1918 local
    /// address, e.g. the NAT gateway a local VM reaches). Requests must
    /// carry no `Origin` at all; the listener and the peer check in
    /// [`crate::Proxy`] do the rest of the restricting.
    #[must_use]
    pub fn with_host(port: u16, host: std::net::Ipv4Addr) -> Self {
        Self {
            port,
            ports: None,
            host: Some(host),
        }
    }

    /// True when `host` (the `Host` header) is this proxy's own address:
    /// a loopback name, or (host mode) the exact bound address. A guest
    /// forwarder keeps the app's loopback `Host` while the connection
    /// arrives on the NAT address; the peer check restricts who may
    /// connect at all.
    #[must_use]
    pub fn host_ok(&self, host: Option<&str>) -> bool {
        host.and_then(split_authority).is_some_and(|(name, port)| {
            port == Some(self.port)
                && (is_loopback_name(name) || self.host.is_some_and(|h| name == h.to_string()))
        })
    }

    /// True when `origin` is a page on this machine (and on an allowed port, if ports were given).
    /// Host mode refuses every `Origin`: its only client is a native app,
    /// which sends none.
    #[must_use]
    pub fn origin_ok(&self, origin: &str) -> bool {
        if self.host.is_some() {
            return false;
        }
        let (default_port, rest) = if let Some(r) = origin.strip_prefix("http://") {
            (80, r)
        } else if let Some(r) = origin.strip_prefix("https://") {
            (443, r)
        } else {
            return false;
        };
        let Some((name, port)) = split_authority(rest) else {
            return false;
        };
        let port = port.unwrap_or(default_port);
        is_loopback_name(name) && self.ports.as_ref().is_none_or(|p| p.contains(&port))
    }
}

fn is_loopback_name(name: &str) -> bool {
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

/// Splits `host[:port]` (no path, no userinfo). `None` for anything else, so an origin such as
/// `http://localhost@evil.example` or `http://localhost.evil.example` never passes.
fn split_authority(s: &str) -> Option<(&str, Option<u16>)> {
    if s.is_empty() || s.contains(['/', '@', '?', '#', '\\', ' ']) {
        return None;
    }
    // `[::1]:8830`: the colons inside the brackets are not the port separator.
    let (name, port) = match s.rfind(':') {
        Some(i) if !s[i..].contains(']') => (&s[..i], Some(&s[i + 1..])),
        _ => (s, None),
    };
    let port = match port {
        None => None,
        Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            Some(p.parse::<u16>().ok()?)
        }
        Some(_) => return None,
    };
    Some((name, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_proxys_own_loopback_address_is_a_valid_host() {
        let g = Guard::new(8830, None);
        for ok in ["127.0.0.1:8830", "localhost:8830", "[::1]:8830"] {
            assert!(g.host_ok(Some(ok)), "{ok}");
        }
        for bad in [
            "127.0.0.1",
            "127.0.0.1:1",
            "evil.example:8830",
            "localhost.evil.example:8830",
            "127.0.0.1:8830@evil.example",
            "0.0.0.0:8830",
            "",
        ] {
            assert!(!g.host_ok(Some(bad)), "{bad}");
        }
        assert!(!g.host_ok(None));
    }

    #[test]
    fn origins_are_pages_on_this_machine() {
        let g = Guard::new(8830, None);
        for ok in [
            "http://localhost:8080",
            "http://127.0.0.1:3000",
            "http://[::1]:5173",
            "https://localhost:8443",
            "http://localhost",
        ] {
            assert!(g.origin_ok(ok), "{ok}");
        }
        for bad in [
            "null",
            "",
            "https://evil.example",
            "http://localhost.evil.example",
            "http://localhost@evil.example",
            "http://evil.example/localhost",
            "http://localhost:8080/",
            "http://localhost:notaport",
            "http://localhost:99999",
            "file://localhost",
            "http://127.0.0.1.evil.example:80",
        ] {
            assert!(!g.origin_ok(bad), "{bad}");
        }
    }

    #[test]
    fn the_port_allowlist_narrows_the_origins() {
        let g = Guard::new(8830, Some(vec![8080, 3000]));
        assert!(g.origin_ok("http://localhost:8080"));
        assert!(g.origin_ok("http://127.0.0.1:3000"));
        assert!(!g.origin_ok("http://localhost:9090"));
        assert!(!g.origin_ok("http://localhost"));
    }

    #[test]
    fn host_mode_accepts_only_its_own_address_and_loopback_names() {
        let g = Guard::with_host(8830, "192.168.64.1".parse().unwrap());
        // The bound NAT address, and the loopback Host a forwarded guest
        // request still carries.
        assert!(g.host_ok(Some("192.168.64.1:8830")));
        assert!(g.host_ok(Some("127.0.0.1:8830")));
        // Any other address, public or private, is not this proxy.
        for bad in [
            "192.168.64.2:8830",
            "10.0.0.1:8830",
            "203.0.113.9:8830",
            "192.168.64.1:1",
            "192.168.64.1",
        ] {
            assert!(!g.host_ok(Some(bad)), "{bad}");
        }
    }

    #[test]
    fn host_mode_refuses_every_origin() {
        let g = Guard::with_host(8830, "192.168.64.1".parse().unwrap());
        for bad in [
            "http://localhost:8791",
            "http://127.0.0.1:8080",
            "https://localhost",
        ] {
            assert!(!g.origin_ok(bad), "{bad}");
        }
    }
}
