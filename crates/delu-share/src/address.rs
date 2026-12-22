//! The server's address, as a person types it.
//!
//! Changes are signed for the server's own address, so the typed text is kept as it is
//! (without a trailing slash) and must be what the server calls itself (`DELU_SYNC_ORIGIN`).

use core::fmt;

/// A server address notes may be sent to: `https`, or plain `http` on this computer only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress(String);

/// Why a typed address was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BadAddress {
    /// Not `https://name` with nothing after the name and port.
    #[error("that is not a server address")]
    Form,
    /// Plain `http` to another computer.
    #[error("another computer needs https")]
    Plain,
}

impl ServerAddress {
    /// Reads a typed address.
    ///
    /// ```
    /// use delu_share::{BadAddress, ServerAddress};
    ///
    /// let server = ServerAddress::parse(" https://notes.example/ ")?;
    /// assert_eq!(server.as_str(), "https://notes.example");
    /// assert!(ServerAddress::parse("http://127.0.0.1:8846").is_ok());
    /// assert_eq!(ServerAddress::parse("http://notes.example"), Err(BadAddress::Plain));
    /// assert_eq!(ServerAddress::parse("https://notes.example/s"), Err(BadAddress::Form));
    /// # Ok::<(), BadAddress>(())
    /// ```
    ///
    /// # Errors
    /// [`BadAddress`] for anything else.
    pub fn parse(typed: &str) -> Result<Self, BadAddress> {
        let typed = typed.trim().trim_end_matches('/');
        let (scheme, authority) = typed.split_once("://").ok_or(BadAddress::Form)?;
        if authority.is_empty()
            || authority.contains(|c: char| {
                matches!(c, '/' | '\\' | '?' | '#' | '@') || c.is_whitespace() || c.is_control()
            })
        {
            return Err(BadAddress::Form);
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (host, rest) = v6.split_once(']').ok_or(BadAddress::Form)?;
                let port = match rest {
                    "" => None,
                    rest => Some(rest.strip_prefix(':').ok_or(BadAddress::Form)?),
                };
                (host, port)
            }
            None => match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        if host.is_empty() || port.is_some_and(|p| p.parse::<u16>().is_err()) {
            return Err(BadAddress::Form);
        }
        match scheme {
            "https" => {}
            "http" => {
                let here = host == "localhost"
                    || host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback());
                if !here {
                    return Err(BadAddress::Plain);
                }
            }
            _ => return Err(BadAddress::Form),
        }
        Ok(Self(typed.to_owned()))
    }

    /// The address, without a trailing slash.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn only_https_or_this_computer() {
        for good in [
            "https://notes.example",
            "https://notes.example:8443",
            "http://localhost:8846",
            "http://127.0.0.1",
            "http://[::1]:80",
        ] {
            assert_eq!(ServerAddress::parse(good).unwrap().as_str(), good, "{good}");
        }
        for plain in [
            "http://notes.example",
            "http://192.168.1.4:80",
            "http://127.0.0.1.example",
        ] {
            assert_eq!(
                ServerAddress::parse(plain),
                Err(BadAddress::Plain),
                "{plain}"
            );
        }
        for bad in [
            "",
            "notes.example",
            "ftp://notes.example",
            "https://",
            "https://a b",
            "https://user@notes.example",
            "https://notes.example/path",
            "https://notes.example?x",
            "https://notes.example#x",
            "http://localhost:99999",
            "http://localhost\\@evil.example",
        ] {
            assert_eq!(ServerAddress::parse(bad), Err(BadAddress::Form), "{bad}");
        }
    }

    proptest! {
        #[test]
        fn plain_http_is_taken_for_this_computer_only(typed in "http://[a-z0-9.:\\[\\]@/]{0,24}") {
            if let Ok(server) = ServerAddress::parse(&typed) {
                let authority = server.as_str().trim_start_matches("http://");
                prop_assert!(
                    authority.starts_with("localhost")
                        || authority.starts_with("127.")
                        || authority.starts_with('['),
                    "{}", server
                );
            }
        }
    }
}
