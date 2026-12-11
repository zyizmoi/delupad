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
    /// Give up after this many milliseconds, if set. Adapters map it to the platform's timeout.
    pub timeout_ms: Option<u64>,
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
            timeout_ms: None,
        }
    }

    /// Sets a timeout in milliseconds.
    #[must_use]
    pub fn timeout_ms(mut self, ms: u64) -> Self {
        self.timeout_ms = Some(ms);
        self
    }

    /// The first header called `name` (case-insensitive).
    #[must_use]
    pub fn header_value(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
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

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

pub(crate) fn is_credential(name: &str) -> bool {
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
            .field("timeout_ms", &self.timeout_ms)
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

    /// The first header called `name` (case-insensitive).
    ///
    /// ```
    /// use delu_ports::HttpResponse;
    /// let r = HttpResponse { status: 429, headers: vec![("Retry-After".into(), "3".into())], body: vec![] };
    /// assert_eq!(r.header("retry-after"), Some("3"));
    /// assert_eq!(r.header("x-missing"), None);
    /// ```
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    /// The body as text, replacing invalid UTF-8.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Reports a response body's arrival: bytes received so far, and the total when
/// the server sent a `Content-Length`. Called from wherever the adapter reads
/// the body (a background thread natively); it must be cheap and thread-safe.
pub type ProgressReporter = std::sync::Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;
/// Sends HTTP requests: `reqwest` on native, `fetch` in the browser.
pub trait HttpClient {
    /// Sends one request and returns the full response. A non-2xx status is a normal
    /// response, not an error; only transport failures are [`PortError`]s.
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>>;

    /// Sends one request, reporting the body download's progress as it streams
    /// in. The buffered default reports once, with the whole body: adapters that
    /// can stream (reqwest chunks, a browser `ReadableStream`) override it so a
    /// long download can show a real percent. The response is the same either way.
    #[cfg(not(target_arch = "wasm32"))]
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>>
    where
        Self: Sync,
    {
        Box::pin(async move {
            let response = self.send(request).await?;
            let len = response.body.len() as u64;
            progress(len, Some(len));
            Ok(response)
        })
    }

    /// Sends one request, reporting the body download's progress as it streams
    /// in (the buffered default reports once, with the whole body).
    #[cfg(target_arch = "wasm32")]
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            let response = self.send(request).await?;
            let len = response.body.len() as u64;
            progress(len, Some(len));
            Ok(response)
        })
    }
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
    fn header_lookup_ignores_case_and_timeout_builds() {
        let r = HttpRequest::new(HttpMethod::Post, "https://x.test")
            .header("X-Api-Key", "k")
            .timeout_ms(500);
        assert_eq!(r.header_value("x-api-key"), Some("k"));
        assert_eq!(r.header_value("nope"), None);
        assert_eq!(r.timeout_ms, Some(500));
        let resp = HttpResponse {
            status: 200,
            headers: vec![],
            body: "h\u{e9}".as_bytes().to_vec(),
        };
        assert_eq!(resp.text(), "h\u{e9}");
        let bad = HttpResponse {
            status: 200,
            headers: vec![],
            body: vec![0xff, b'a'],
        };
        assert!(bad.text().ends_with('a'));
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
