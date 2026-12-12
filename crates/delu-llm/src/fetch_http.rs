//! `delu_ports::HttpClient` over the same transport the provider calls use (reqwest: rustls on
//! desktop, the browser's `fetch` on the web). It is what the decision gate (Jev) calls through.
//! Natively a request's `timeout_ms` bounds the whole exchange (as [`crate::NativeHttp`] does); the
//! browser has no timer in this layer, so on the web the caller bounds the wait. Errors never carry
//! the request URL.

use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture};
use rig::http_client::HttpClientExt;
use rig_core as rig;
use rig_reqwest::ReqwestClient;

/// Sends [`HttpRequest`]s on the shared reqwest client. Cheap to clone.
#[derive(Clone, Debug)]
pub struct FetchHttp {
    inner: ReqwestClient,
}

impl FetchHttp {
    /// The shared client: the same one the provider calls use, including the Android TLS setup.
    /// Reqwest's own default builds rustls with `rustls-platform-verifier`, whose Android global
    /// needs a JNI context nobody passes; a decision-model request then panicked
    /// ("Expect rustls-platform-verifier to be initialized") on the foreground thread.
    #[cfg(not(target_family = "wasm"))]
    fn client() -> ReqwestClient {
        crate::transport::native_client()
    }

    /// On the web the transport is the browser's `fetch`, so the plain default is right.
    #[cfg(target_family = "wasm")]
    fn client() -> ReqwestClient {
        ReqwestClient::default()
    }
}

impl Default for FetchHttp {
    fn default() -> Self {
        // Through `client()` rather than a struct literal so the wasm build, where the native
        // branch is configured out, is not a derivable `Default` (clippy `derivable_impls`).
        Self {
            inner: Self::client(),
        }
    }
}

impl FetchHttp {
    /// The shared client.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// A transport error with every `http://` or `https://` address in its message replaced, so a
/// URL (its path or query) never reaches a log or the user.
fn io_without_url(e: impl std::fmt::Display) -> PortError {
    PortError::Io(strip_urls(&e.to_string()))
}

fn strip_urls(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    loop {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme))
            .min();
        let Some(start) = next else {
            out.push_str(rest);
            return out;
        };
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        out.push_str("<url>");
        let end = from
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | '>'))
            .unwrap_or(from.len());
        rest = from.get(end..).unwrap_or("");
    }
}

impl HttpClient for FetchHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        #[cfg(not(target_family = "wasm"))]
        if let Some(ms) = request.timeout_ms {
            return Box::pin(async move {
                tokio::time::timeout(std::time::Duration::from_millis(ms), self.exchange(request))
                    .await
                    .unwrap_or_else(|_| Err(PortError::Io("the request timed out".into())))
            });
        }
        Box::pin(self.exchange(request))
    }
}

impl FetchHttp {
    async fn exchange(&self, request: HttpRequest) -> Result<HttpResponse, PortError> {
        let method = match request.method {
            HttpMethod::Get => http::Method::GET,
            HttpMethod::Post => http::Method::POST,
            HttpMethod::Put => http::Method::PUT,
            HttpMethod::Patch => http::Method::PATCH,
            HttpMethod::Delete => http::Method::DELETE,
            _ => return Err(PortError::Unsupported("http method".into())),
        };
        let mut b = http::Request::builder().method(method).uri(&request.url);
        for (k, v) in &request.headers {
            b = b.header(k, v);
        }
        let req = b
            .body(bytes::Bytes::from(request.body))
            .map_err(io_without_url)?;
        let res = self.inner.send(req).await.map_err(io_without_url)?;
        let (parts, body) = res.into_parts();
        let body = body.await.map_err(io_without_url)?;
        let headers = parts
            .headers
            .iter()
            .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
            .collect();
        Ok(HttpResponse {
            status: parts.status.as_u16(),
            headers,
            body: body.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_lose_every_url() {
        assert_eq!(
            strip_urls("error sending request for url (https://api.example.com/v1/x?key=s3cret)"),
            "error sending request for url (<url>)"
        );
        assert_eq!(
            strip_urls("http://a.b/c and https://d.e/f?g=h failed"),
            "<url> and <url> failed"
        );
        assert_eq!(strip_urls("no address here"), "no address here");
        assert_eq!(strip_urls("ends with https://x.y/z"), "ends with <url>");
    }

    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_stalled_endpoint_is_cut_off_at_timeout_ms() {
        use delu_ports::HttpRequest;
        // A server that accepts and never answers.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let hold = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        let http = FetchHttp::new();
        let request = HttpRequest::new(
            delu_ports::HttpMethod::Get,
            format!("http://{addr}/decide?secret=1"),
        )
        .timeout_ms(200);
        let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), http.send(request))
            .await
            .expect("FetchHttp must apply timeout_ms itself");
        hold.abort();
        let err = outcome.expect_err("a stalled endpoint fails");
        assert!(!err.to_string().contains("secret"), "{err}");
    }
}
