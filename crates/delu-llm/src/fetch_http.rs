//! `delu_ports::HttpClient` over the same transport the provider calls use (reqwest: rustls on
//! desktop, the browser's `fetch` on the web). It is what the decision gate (Jev) calls through.
//! No timeout of its own: the browser has no timer in this layer, so the caller bounds the wait.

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

impl HttpClient for FetchHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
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
                .map_err(|e| PortError::Io(e.to_string()))?;
            let res = self
                .inner
                .send(req)
                .await
                .map_err(|e| PortError::Io(e.to_string()))?;
            let (parts, body) = res.into_parts();
            let body = body.await.map_err(|e| PortError::Io(e.to_string()))?;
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
        })
    }
}
