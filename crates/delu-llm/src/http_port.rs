//! `delu_ports::HttpClient` over reqwest with the same TLS setup as the provider calls (rustls with
//! ring), for the sign-in flows (code exchange, token refresh). Native only; poll it inside tokio.

use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture};

/// Sends [`HttpRequest`]s with reqwest. Must be polled inside a tokio runtime.
#[derive(Debug, Clone)]
pub struct NativeHttp {
    inner: reqwest::Client,
}

impl Default for NativeHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeHttp {
    /// A client with default settings (no redirects are followed: the sign-in endpoints answer directly).
    #[must_use]
    pub fn new() -> Self {
        crate::transport::install_crypto();
        let inner = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self { inner }
    }
}

impl HttpClient for NativeHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            let method = match request.method {
                HttpMethod::Get => reqwest::Method::GET,
                HttpMethod::Post => reqwest::Method::POST,
                HttpMethod::Put => reqwest::Method::PUT,
                HttpMethod::Patch => reqwest::Method::PATCH,
                HttpMethod::Delete => reqwest::Method::DELETE,
                _ => return Err(PortError::Unsupported("http method".into())),
            };
            let mut b = self.inner.request(method, &request.url);
            for (k, v) in &request.headers {
                b = b.header(k, v);
            }
            let res = b
                .body(request.body)
                .send()
                .await
                .map_err(|e| PortError::Io(e.without_url().to_string()))?;
            let status = res.status().as_u16();
            let headers = res
                .headers()
                .iter()
                .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string())))
                .collect();
            let body = res
                .bytes()
                .await
                .map_err(|e| PortError::Io(e.without_url().to_string()))?
                .to_vec();
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        })
    }
}
