//! Which endpoints a provider may be pointed at.
//!
//! A key and the user's words travel to the endpoint, so it must be `https`. Plain `http` is
//! allowed only where the traffic stays on the machine or the home network: loopback
//! (`127.0.0.0/8`, `::1`, `localhost`), private LAN addresses (`10/8`, `172.16/12`, `192.168/16`,
//! `fc00::/7`) and `*.local` names. That keeps Ollama and LM Studio working. The address is parsed
//! here, not matched by prefix: `http://127.0.0.1@evil.example` and `http://127.0.0.1.evil.example`
//! are public hosts, and are refused.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// How far an accepted endpoint is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndpointTrust {
    /// `https`: encrypted in transit.
    Secure,
    /// Plain `http` to this machine or the local network. Settings shows a warning next to it.
    LocalPlain,
}

/// Why an endpoint was refused. `Display` is the sentence settings shows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndpointError {
    /// Nothing was typed.
    Empty,
    /// Not a `http://` or `https://` address, or it has stray spaces or control characters.
    NotHttp,
    /// The host is missing or malformed.
    BadHost,
    /// The port is not a number from 0 to 65535.
    BadPort,
    /// A name or password is written in the address. Keys go in the key field.
    Userinfo,
    /// Plain `http` to a host that is not this machine or the local network.
    PlainHttpPublic(String),
    /// The host is not loopback, so the address cannot carry a "nothing leaves this
    /// device" promise. Carries the host as shown.
    NotLoopback(String),
    /// A loopback name resolves somewhere other than this machine (or not at all), so the
    /// address cannot be trusted to stay here. Carries the host as shown.
    ResolvesElsewhere(String),
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter the address of the app."),
            Self::NotHttp => f.write_str("The address must start with https:// (or http:// for an app on this computer or your network), with no spaces."),
            Self::BadHost => f.write_str("The address has no valid host name."),
            Self::BadPort => f.write_str("The number after the colon in the address is not valid."),
            Self::Userinfo => f.write_str("Do not put a name or password in the address; add the key in its own field."),
        Self::PlainHttpPublic(host) => write!(
            f,
            "{host} is not on this computer or your network, so the address must use https:// (plain http would send your key and notes in the clear)."
        ),
        Self::NotLoopback(_host) => f.write_str(
            "That address is on another computer. Delupad only connects to AI on this one.",
        ),
        Self::ResolvesElsewhere(_host) => f.write_str(
            "That address is on another computer. Delupad only connects to AI on this one.",
        ),
        }
    }
}

impl std::error::Error for EndpointError {}

/// Checks an endpoint address (surrounding spaces are ignored).
///
/// # Errors
/// [`EndpointError`] says which rule the address breaks.
///
/// ```
/// use delu_llm::{EndpointTrust, check_endpoint};
/// assert_eq!(check_endpoint("https://api.example.com/v1"), Ok(EndpointTrust::Secure));
/// assert_eq!(check_endpoint("http://localhost:11434/v1"), Ok(EndpointTrust::LocalPlain));
/// assert!(check_endpoint("http://api.example.com/v1").is_err());
/// ```
pub fn check_endpoint(url: &str) -> Result<EndpointTrust, EndpointError> {
    let (secure, host, _) = parse_endpoint(url)?;
    if secure {
        Ok(EndpointTrust::Secure)
    } else if host.is_local() {
        Ok(EndpointTrust::LocalPlain)
    } else {
        Err(EndpointError::PlainHttpPublic(host.shown()))
    }
}

/// Checks an endpoint the way "another server on this computer" needs: the host must be
/// loopback itself (`127.0.0.0/8`, `::1`, or the name `localhost`), never a LAN address or
/// a `*.local` name, which other machines can answer. Both plain `http` and `https` pass
/// when the host is loopback; the scheme question is settled by [`check_endpoint`] callers
/// that also allow remote servers.
///
/// # Errors
/// [`EndpointError::NotLoopback`] when the host is not loopback.
///
/// ```
/// use delu_llm::{EndpointTrust, check_loopback_endpoint};
/// assert_eq!(check_loopback_endpoint("http://127.0.0.1:11434/v1"), Ok(EndpointTrust::LocalPlain));
/// assert!(check_loopback_endpoint("http://192.168.1.20:1234/v1").is_err());
/// assert!(check_loopback_endpoint("http://studio.local:1234/v1").is_err());
/// ```
pub fn check_loopback_endpoint(url: &str) -> Result<EndpointTrust, EndpointError> {
    let (secure, host, _) = parse_endpoint(url)?;
    if !host.is_loopback() {
        return Err(EndpointError::NotLoopback(host.shown()));
    }
    Ok(if secure {
        EndpointTrust::Secure
    } else {
        EndpointTrust::LocalPlain
    })
}

/// The endpoint rule for the kinds that run on this computer, checked at every
/// use (client build and request plan), never trusted from when an address was
/// saved: Ollama and LM Studio must name loopback by construction, plain or
/// encrypted; a custom compatible endpoint must name loopback over plain
/// `http`, while its remote `https` shape (the dev/eval form) stands. Every
/// other kind keeps the [`check_endpoint`] rule for an override. The well-known
/// defaults are the `127.0.0.1` literals, never a name a resolver could move.
///
/// # Errors
/// The [`EndpointError`] for the effective URL.
pub fn check_provider_endpoint(
    provider: &delu_ai::ProviderKind,
    base: Option<&str>,
) -> Result<Option<EndpointTrust>, EndpointError> {
    use delu_ai::ProviderKind;
    let local_url: Option<&str> = match (provider, base) {
        (ProviderKind::Ollama, None) => Some("http://127.0.0.1:11434"),
        (ProviderKind::LmStudio, None) => Some("http://127.0.0.1:1234/v1"),
        (
            ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::OpenAiCompatible { .. },
            Some(b),
        ) => Some(b),
        (ProviderKind::OpenAiCompatible { base_url }, None) => Some(base_url.as_str()),
        _ => None,
    };
    if let Some(url) = local_url {
        let plain = url.trim_start().to_ascii_lowercase().starts_with("http://");
        let strict = match provider {
            ProviderKind::Ollama | ProviderKind::LmStudio => true,
            _ => plain,
        };
        return if strict {
            check_loopback_endpoint(url).map(Some)
        } else {
            check_endpoint(url).map(Some)
        };
    }
    match base {
        Some(b) => check_endpoint(b).map(Some),
        None => Ok(None),
    }
}

/// True when `url` names a loopback host by construction (see [`check_loopback_endpoint`]),
/// without resolving names. The transport uses this to keep proxy settings away from local
/// calls; the settings page additionally checks resolution ([`loopback_resolution`]) before
/// it saves a typed name.
#[must_use]
pub fn is_loopback_candidate(url: &str) -> bool {
    check_loopback_endpoint(url).is_ok()
}

/// Resolves the host of a loopback address and refuses it unless every answer is loopback:
/// a `localhost` entry moved in the hosts file, or a name with a public answer, must not
/// take the "nothing leaves this device" promise with it. Literal loopback addresses need
/// no resolution. On the web build there is no resolution to ask for, and the caller (which
/// hides this feature there) gets the construction check only.
///
/// # Errors
/// [`EndpointError::ResolvesElsewhere`] when resolution fails or leaves this machine.
pub fn loopback_resolution(url: &str) -> Result<(), EndpointError> {
    #[cfg(target_family = "wasm")]
    {
        loopback_resolution_with(url, |_, _| Ok(Vec::new()))
    }
    #[cfg(not(target_family = "wasm"))]
    {
        use std::net::ToSocketAddrs;
        loopback_resolution_with(url, |name, port| {
            (name, port)
                .to_socket_addrs()
                .map(std::iter::Iterator::collect)
        })
    }
}

/// [`loopback_resolution`] with the resolver as a parameter, so the refusal
/// (a name answering off this machine, or not at all) is testable without
/// live DNS. On the web build a name is accepted by construction alone:
/// the loopback literal fast path stays, names keep their spelling.
fn loopback_resolution_with(
    url: &str,
    resolve: impl Fn(&str, u16) -> std::io::Result<Vec<std::net::SocketAddr>>,
) -> Result<(), EndpointError> {
    let (secure, host, port) = parse_endpoint(url)?;
    if !host.is_loopback() {
        return Err(EndpointError::NotLoopback(host.shown()));
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (secure, port, resolve);
        Ok(())
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let name = match &host {
            Host::Name(n) => (*n).to_owned(),
            // A literal was checked above; nothing to resolve.
            _ => return Ok(()),
        };
        let port: u16 = match port {
            Some(p) => p.parse().map_err(|_| EndpointError::BadPort)?,
            None => {
                if secure {
                    443
                } else {
                    80
                }
            }
        };
        let shown = host.shown();
        let addrs =
            resolve(&name, port).map_err(|_| EndpointError::ResolvesElsewhere(shown.clone()))?;
        let mut any = false;
        for addr in addrs {
            any = true;
            if !addr.ip().is_loopback() {
                return Err(EndpointError::ResolvesElsewhere(shown));
            }
        }
        if any {
            Ok(())
        } else {
            Err(EndpointError::ResolvesElsewhere(shown))
        }
    }
}

/// The saved form of a loopback address: checked by construction and by
/// resolution (see [`loopback_resolution`]), then written with the literal
/// the name resolved to, never the name itself. A stored name could resolve
/// elsewhere tomorrow while yesterday's promise still reads on screen;
/// nothing downstream re-resolves a literal, so the guarantee holds by
/// construction at every later use. On the web build (the local row is
/// hidden there) a name keeps its spelling.
///
/// # Errors
/// The [`EndpointError`] [`loopback_resolution`] returns.
pub fn loopback_literal(url: &str) -> Result<String, EndpointError> {
    loopback_resolution(url)?;
    let (secure, host, port) = parse_endpoint(url)?;
    let shown = match &host {
        Host::Name(n) => {
            #[cfg(target_family = "wasm")]
            {
                (*n).to_owned()
            }
            #[cfg(not(target_family = "wasm"))]
            {
                use std::net::ToSocketAddrs;
                let port_num: u16 = match port {
                    Some(p) => p.parse().map_err(|_| EndpointError::BadPort)?,
                    None => {
                        if secure {
                            443
                        } else {
                            80
                        }
                    }
                };
                let addrs: Vec<_> = (*n, port_num)
                    .to_socket_addrs()
                    .map_err(|_| EndpointError::ResolvesElsewhere(host.shown()))?
                    .collect();
                let ip = addrs
                    .iter()
                    .find(|a| a.ip().is_loopback() && a.ip().is_ipv4())
                    .or_else(|| addrs.iter().find(|a| a.ip().is_loopback()))
                    .map(|a| a.ip().to_string())
                    .ok_or_else(|| EndpointError::ResolvesElsewhere(host.shown()))?;
                if ip.contains(':') {
                    format!("[{ip}]")
                } else {
                    ip
                }
            }
        }
        _ => host.shown(),
    };
    let scheme = if secure { "https" } else { "http" };
    let portpart = match port {
        Some(p) => format!(":{p}"),
        None => String::new(),
    };
    let rest = url.trim();
    let after = rest.split("://").nth(1).unwrap_or("");
    let suffix = match after.find('/') {
        Some(i) => &after[i..],
        None => "",
    };
    Ok(format!("{scheme}://{shown}{portpart}{suffix}"))
}

/// The shared parse behind the endpoint checks: scheme, validated host, validated port.
fn parse_endpoint(url: &str) -> Result<(bool, Host<'_>, Option<&str>), EndpointError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(EndpointError::Empty);
    }
    // Whitespace, control characters and backslashes are stripped or rewritten by URL parsers
    // elsewhere (a tab inside the host, `\` as `/`), so they are never accepted.
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return Err(EndpointError::NotHttp);
    }
    let (secure, rest) = split_scheme(url).ok_or(EndpointError::NotHttp)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(EndpointError::Userinfo);
    }
    let (host, port, bracketed) = split_host_port(authority)?;
    if let Some(p) = port
        && (p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err())
    {
        return Err(EndpointError::BadPort);
    }
    Ok((secure, Host::parse(host, bracketed)?, port))
}

/// `(is_https, after "://")`, scheme matched case-insensitively.
fn split_scheme(url: &str) -> Option<(bool, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.eq_ignore_ascii_case("https") {
        Some((true, rest))
    } else if scheme.eq_ignore_ascii_case("http") {
        Some((false, rest))
    } else {
        None
    }
}

/// Splits `host[:port]`, with `[v6]` literals in brackets; the flag says whether there were any.
fn split_host_port(authority: &str) -> Result<(&str, Option<&str>, bool), EndpointError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (inner, after) = rest.split_once(']').ok_or(EndpointError::BadHost)?;
        return match after {
            "" => Ok((inner, None, true)),
            _ => after
                .strip_prefix(':')
                .map(|p| (inner, Some(p), true))
                .ok_or(EndpointError::BadHost),
        };
    }
    match authority.rsplit_once(':') {
        // An IPv6 address without brackets is ambiguous with a port: never accepted.
        Some((h, _)) if h.contains(':') => Err(EndpointError::BadHost),
        Some((h, p)) => Ok((h, Some(p), false)),
        None => Ok((authority, None, false)),
    }
}

enum Host<'a> {
    V4(Ipv4Addr),
    V6(Ipv6Addr),
    Name(&'a str),
}

impl<'a> Host<'a> {
    fn parse(host: &'a str, bracketed: bool) -> Result<Self, EndpointError> {
        if host.is_empty() {
            return Err(EndpointError::BadHost);
        }
        if bracketed {
            // Brackets hold an IPv6 address and nothing else.
            return host
                .parse::<Ipv6Addr>()
                .map(Self::V6)
                .map_err(|_| EndpointError::BadHost);
        }
        if let Ok(v4) = host.parse::<Ipv4Addr>() {
            return Ok(Self::V4(v4));
        }
        let name = host.strip_suffix('.').unwrap_or(host);
        let valid = !name.is_empty()
            && name.len() <= 253
            && name.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            });
        if valid {
            // A dotted quad keeps its dot in the stored name: the shared
            // parser refuses it there, instead of this parse silently
            // re-reading it as the bare address.
            let stored = if host.ends_with('.') && name.parse::<Ipv4Addr>().is_ok() {
                host
            } else {
                name
            };
            Ok(Self::Name(stored))
        } else {
            Err(EndpointError::BadHost)
        }
    }

    /// Loopback itself, strictly, by the one shared parser (`delu_ai`): LAN
    /// addresses and `*.local` names are local for plain http, but another
    /// machine can answer them, so they never carry the nothing-leaves promise.
    fn is_loopback(&self) -> bool {
        match self {
            Self::V4(a) => delu_ai::host_is_loopback(&a.to_string(), false),
            Self::V6(a) => delu_ai::host_is_loopback(&a.to_string(), true),
            Self::Name(n) => delu_ai::host_is_loopback(n, false),
        }
    }

    fn is_local(&self) -> bool {
        match self {
            Self::V4(a) => a.is_loopback() || a.is_private(),
            Self::V6(a) => {
                let first = a.segments()[0];
                // ::1, fc00::/7, and an IPv4 address written inside an IPv6 one.
                a.is_loopback()
                    || first & 0xfe00 == 0xfc00
                    || a.to_ipv4_mapped()
                        .is_some_and(|v4| v4.is_loopback() || v4.is_private())
            }
            Self::Name(n) => {
                let n = n.to_ascii_lowercase();
                // A name that merely starts like an address (`127.0.0.1.evil.example`) is a DNS
                // name and lands here too; it is local only by its last label.
                n == "localhost"
                    || n.rsplit_once('.')
                        .is_some_and(|(_, tld)| tld == "localhost" || tld == "local")
            }
        }
    }

    fn shown(&self) -> String {
        match self {
            Self::V4(a) => a.to_string(),
            Self::V6(a) => format!("[{a}]"),
            Self::Name(n) => (*n).to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(url: &str) -> EndpointTrust {
        check_endpoint(url).unwrap_or_else(|e| panic!("{url}: {e}"))
    }

    fn err(url: &str) -> EndpointError {
        check_endpoint(url).expect_err(url)
    }

    #[test]
    fn https_is_secure_anywhere() {
        for u in [
            "https://api.openai.com/v1",
            "HTTPS://API.EXAMPLE.COM",
            "https://8.8.8.8/v1",
            "https://[2001:db8::1]:8443/v1",
            "https://my-server.example:8443/v1?x=1#f",
            "  https://example.com/v1  ",
            "https://localhost:1234/v1",
        ] {
            assert_eq!(ok(u), EndpointTrust::Secure, "{u}");
        }
    }

    #[test]
    fn plain_http_is_allowed_on_this_machine_and_the_lan() {
        for u in [
            "http://localhost:11434/v1",
            "http://LOCALHOST/v1",
            "http://localhost./v1",
            "http://ollama.localhost:11434",
            "http://127.0.0.1:1234/v1",
            "http://127.255.255.254/v1",
            "http://[::1]:8080/v1",
            "http://10.0.0.5:8000",
            "http://10.255.255.255",
            "http://172.16.0.1",
            "http://172.31.255.254",
            "http://192.168.1.20:1234/v1",
            "http://[fc00::1]/v1",
            "http://[fd12:3456:789a::1]:11434/v1",
            "http://studio.local:1234/v1",
            "http://My-Mac.LOCAL/v1",
            "http://studio.local./v1",
            "http://[::ffff:127.0.0.1]/v1",
            "http://[::ffff:192.168.0.2]/v1",
            "HTTP://127.0.0.1",
        ] {
            assert_eq!(ok(u), EndpointTrust::LocalPlain, "{u}");
        }
    }

    #[test]
    fn plain_http_to_public_hosts_is_refused() {
        for u in [
            "http://api.example.com/v1",
            "http://8.8.8.8/v1",
            "http://172.15.0.1",
            "http://172.32.0.1",
            "http://11.0.0.1",
            "http://192.169.0.1",
            "http://169.254.169.254/latest",
            "http://0.0.0.0:8080",
            "http://[2001:db8::1]/v1",
            "http://[fe80::1]/v1",
            "http://[fbff::1]/v1",
            "http://[fe00::1]/v1",
            "http://[::ffff:8.8.8.8]/v1",
            "http://[::]/v1",
            "http://local/v1",
            "http://locally.example.com",
            "http://notlocalhost",
            "http://localhost.example.com",
            "http://example.local.com",
        ] {
            assert!(matches!(err(u), EndpointError::PlainHttpPublic(_)), "{u}");
        }
    }

    #[test]
    fn dns_names_that_look_like_ips_are_names() {
        for u in [
            "http://127.0.0.1.evil.example/v1",
            "http://10.0.0.1.nip.io/v1",
            "http://192.168.1.1.example.com",
            "http://localhost.evil.example",
            "http://127.1/v1",
            "http://0x7f.0.0.1/v1",
            "http://2130706433/v1",
            "http://017700000001/v1",
            "http://127.0.0.1./v1",
        ] {
            // Not valid dotted quads, so none counts as loopback: refused (the safe side).
            assert!(matches!(err(u), EndpointError::PlainHttpPublic(_)), "{u}");
        }
        // Over https they are only names.
        assert_eq!(
            ok("https://127.0.0.1.evil.example/v1"),
            EndpointTrust::Secure
        );
    }

    #[test]
    fn userinfo_is_refused_and_never_taken_for_the_host() {
        for u in [
            "http://127.0.0.1@evil.example/v1",
            "http://localhost:80@evil.example/v1",
            "http://user:fake@localhost/v1",
            "https://user:fake@example.com/v1",
            "https://@example.com",
            "http://evil.example#@127.0.0.1",
        ] {
            let e = check_endpoint(u);
            assert!(
                matches!(
                    e,
                    Err(EndpointError::Userinfo | EndpointError::PlainHttpPublic(_))
                ),
                "{u}: {e:?}"
            );
        }
        assert_eq!(
            err("http://127.0.0.1@evil.example/v1"),
            EndpointError::Userinfo
        );
        // An @ after the path is not userinfo.
        assert_eq!(ok("http://127.0.0.1/v1/@x"), EndpointTrust::LocalPlain);
        // And the host is what precedes the path, not what follows a fragment.
        assert!(matches!(
            err("http://evil.example#@127.0.0.1"),
            EndpointError::PlainHttpPublic(_)
        ));
    }

    #[test]
    fn the_host_ends_at_the_path_query_or_fragment() {
        assert!(matches!(
            err("http://evil.example/127.0.0.1"),
            EndpointError::PlainHttpPublic(_)
        ));
        assert!(matches!(
            err("http://evil.example?h=localhost"),
            EndpointError::PlainHttpPublic(_)
        ));
        assert!(matches!(
            err("http://evil.example#localhost"),
            EndpointError::PlainHttpPublic(_)
        ));
        assert_eq!(
            ok("http://localhost?x=evil.example"),
            EndpointTrust::LocalPlain
        );
    }

    #[test]
    fn not_http_at_all() {
        for u in [
            "ftp://localhost",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "localhost:11434/v1",
            "//localhost/v1",
            "http:/localhost",
            "http//localhost",
            "httpx://localhost",
            "ws://localhost",
            "http://local host/v1",
            "http://local\thost/v1",
            "http://localhost\n.evil.example",
            "http:\\\\localhost",
            "http://localhost\\@evil.example",
            "http://loc\u{0}alhost",
        ] {
            assert_eq!(err(u), EndpointError::NotHttp, "{u}");
        }
        assert_eq!(err(""), EndpointError::Empty);
        assert_eq!(err("   "), EndpointError::Empty);
        // A bare IPv6 address is ambiguous with a port.
        assert_eq!(err("http://::1/v1"), EndpointError::BadHost);
        assert_eq!(err("http://::/v1"), EndpointError::BadHost);
    }

    #[test]
    fn bad_hosts_and_ports() {
        for u in [
            "http://",
            "http:///v1",
            "http://:8080",
            "https://",
            "http://exa mple",
            "http://a..b",
            "http://-a.com",
            "http://a_b%41.com",
            "http://[::1",
            "http://[::1]x",
            "http://[zz]/v1",
            "http://[::1%25eth0]/v1",
            "http://[]",
            "https://exa%6Dple.com",
        ] {
            assert!(
                matches!(err(u), EndpointError::BadHost | EndpointError::NotHttp),
                "{u}: {:?}",
                err(u)
            );
        }
        for u in [
            "http://localhost:",
            "http://localhost:99999",
            "http://localhost:80a",
            "http://localhost:-1",
            "https://example.com:",
            "http://[::1]:abc",
            "http://[::1]:65536",
        ] {
            assert_eq!(err(u), EndpointError::BadPort, "{u}");
        }
        assert_eq!(ok("http://localhost:65535"), EndpointTrust::LocalPlain);
        assert_eq!(ok("http://localhost:0"), EndpointTrust::LocalPlain);
    }

    #[test]
    fn the_message_names_the_host_and_the_fix() {
        let m = err("http://my-server.example/v1").to_string();
        assert!(
            m.contains("my-server.example") && m.contains("https://"),
            "{m}"
        );
        let m = err("http://[2001:db8::1]/v1").to_string();
        assert!(m.contains("[2001:db8::1]"), "{m}");
    }

    #[test]
    fn strict_loopback_accepts_only_this_machine() {
        for u in [
            "http://127.0.0.1:11434/v1",
            "http://127.0.0.2:8080",
            "http://127.255.255.254/v1",
            "http://[::1]:8080/v1",
            "http://[::ffff:127.0.0.1]:8080/v1",
            "http://localhost:11434/v1",
            "http://LOCALHOST/v1",
            "http://localhost./v1",
            "http://ollama.localhost:11434",
            "https://127.0.0.1:1234/v1",
        ] {
            assert!(
                check_loopback_endpoint(u).is_ok(),
                "{u}: {:?}",
                check_loopback_endpoint(u)
            );
            assert!(is_loopback_candidate(u), "{u}");
        }
        // The LAN and *.local allowance of check_endpoint never carries the
        // nothing-leaves promise: another machine can answer those.
        for u in [
            "http://192.168.1.20:1234/v1",
            "http://10.0.0.5:8000",
            "http://172.16.0.1:8000",
            "http://studio.local:1234/v1",
            "http://[fd12:3456:789a::1]:11434/v1",
            "http://api.example.com/v1",
            "https://api.example.com/v1",
            "http://8.8.8.8/v1",
            "http://127.0.0.1.evil.example/v1",
            "http://localhost.evil.example/v1",
            "http://evil.localhost.evil.example/v1",
        ] {
            assert!(
                matches!(
                    check_loopback_endpoint(u),
                    Err(EndpointError::NotLoopback(_))
                ),
                "{u}: {:?}",
                check_loopback_endpoint(u)
            );
        }
        assert!(matches!(
            check_loopback_endpoint("http://user@127.0.0.1/v1"),
            Err(EndpointError::Userinfo)
        ));
    }

    #[test]
    fn a_typed_name_is_stored_as_the_literal_it_resolved_to() {
        assert_eq!(
            loopback_literal("http://localhost:11434/v1").expect("local"),
            "http://127.0.0.1:11434/v1"
        );
        assert_eq!(
            loopback_literal("http://127.0.0.1:11434/v1").expect("literal"),
            "http://127.0.0.1:11434/v1"
        );
        assert!(loopback_literal("http://192.168.1.20:1234/v1").is_err());
    }

    /// A dotted quad (`127.0.0.1.`) is neither: the strict check refuses it
    /// (it never was a loopback literal), and the plain-http check refuses
    /// it as a public name. The shared parser must not re-read the
    /// dot-stripped spelling as the bare address.
    #[test]
    fn a_dotted_quad_is_refused_on_both_checks() {
        assert!(check_loopback_endpoint("http://127.0.0.1.:8080/v1").is_err());
        assert!(matches!(
            check_endpoint("http://127.0.0.1.:8080/v1"),
            Err(EndpointError::PlainHttpPublic(_))
        ));
        assert!(
            !crate::endpoint::Host::parse("127.0.0.1.", false)
                .expect("valid name")
                .is_loopback()
        );
    }

    /// The refusal a name that resolves off this machine meets, with a fake
    /// resolver (no live DNS in tests): elsewhere or nowhere both refuse,
    /// loopback answers pass.
    #[test]
    fn a_name_resolving_elsewhere_is_refused() {
        let elsewhere = |_: &str, _: u16| Ok(vec!["93.184.216.34:8080".parse().expect("addr")]);
        let err = loopback_resolution_with("http://ollama.localhost:8080/v1", elsewhere)
            .expect_err("a public answer refuses");
        assert!(matches!(err, EndpointError::ResolvesElsewhere(_)), "{err}");
        assert_eq!(
            err.to_string(),
            "That address is on another computer. Delupad only connects to AI on this one."
        );
        let dns_err = |_: &str, _: u16| Err(std::io::Error::other("no such host"));
        assert!(matches!(
            loopback_resolution_with("http://ollama.localhost:8080/v1", dns_err),
            Err(EndpointError::ResolvesElsewhere(_))
        ));
        let nowhere = |_: &str, _: u16| Ok(Vec::new());
        assert!(matches!(
            loopback_resolution_with("http://ollama.localhost:8080/v1", nowhere),
            Err(EndpointError::ResolvesElsewhere(_))
        ));
        let here = |_: &str, _: u16| Ok(vec!["127.0.0.1:8080".parse().expect("addr")]);
        assert!(loopback_resolution_with("http://ollama.localhost:8080/v1", here).is_ok());
        let mixed = |_: &str, _: u16| {
            Ok(vec![
                "127.0.0.1:8080".parse().expect("addr"),
                "192.168.1.20:8080".parse().expect("addr"),
            ])
        };
        assert!(matches!(
            loopback_resolution_with("http://ollama.localhost:8080/v1", mixed),
            Err(EndpointError::ResolvesElsewhere(_))
        ));
    }

    #[test]
    fn loopback_names_must_resolve_here() {
        // Literals need no resolution. A localhost name resolves through the hosts
        // file on every platform Delupad ships on; a name that does not resolve, or
        // resolves away, is refused by loopback_resolution, never taken on trust.
        assert!(loopback_resolution("http://127.0.0.1:11434/v1").is_ok());
        assert!(loopback_resolution("http://localhost:11434/v1").is_ok());
        assert!(matches!(
            loopback_resolution("http://192.168.1.20:1234/v1"),
            Err(EndpointError::NotLoopback(_))
        ));
    }
}
