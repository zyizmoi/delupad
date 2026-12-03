//! The [`HttpClient`] port: outgoing requests (AI providers).

use std::fmt;

use crate::{PortError, PortFuture};

/// HTTP method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HttpMethod {
    /// GET.
    Get,
    /// POST.
    Post,
    /// PUT.
    Put,
    /// PATCH.
    Patch,
    /// DELETE.
    Delete,
}

/// An outgoing request. `Debug` hides the values of credential headers.
///
/// ```
/// use delu_ports::{HttpMethod, HttpRequest};
/// let r = HttpRequest::new(HttpMethod::Post, "https://example.com/v1")
///     .header("x-api-key", "secret")
///     .body(b"{}".to_vec());
/// assert!(!format!("{r:?}").contains("secret"));
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// Method.
    pub method: HttpMethod,
    /// Absolute URL.
    pub url: String,
    /// Header name and value pairs.
    pub headers: Vec<(String, String)>,
    /// Request body.
    pub body: Vec<u8>,
}

impl HttpRequest {
    /// A request with no headers and no body.
    #[must_use]
    pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Adds a header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Sets the body.
    #[must_use]
    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }
}

fn is_credential(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("authorization") || n.contains("api-key") || n.contains("token")
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| (k.as_str(), if is_credential(k) { "<redacted>" } else { v }))
            .collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// A response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Status code.
    pub status: u16,
    /// Header name and value pairs.
    pub headers: Vec<(String, String)>,
    /// Response body.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// True for 2xx statuses.
    #[must_use]
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Sends HTTP requests: `reqwest` on native, `fetch` in the browser.
pub trait HttpClient {
    /// Sends one request and returns the full response. A non-2xx status is a normal
    /// response, not an error; only transport failures are [`PortError`]s.
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_credentials_only() {
        let r = HttpRequest::new(HttpMethod::Get, "https://x.test")
            .header("Authorization", "Bearer abc")
            .header("content-type", "application/json");
        let d = format!("{r:?}");
        assert!(!d.contains("abc"));
        assert!(d.contains("application/json"));
    }

    #[test]
    fn success_range() {
        let ok = |status| {
            HttpResponse {
                status,
                headers: vec![],
                body: vec![],
            }
            .is_success()
        };
        assert!(ok(200) && ok(204) && !ok(199) && !ok(404) && !ok(500));
    }
}
