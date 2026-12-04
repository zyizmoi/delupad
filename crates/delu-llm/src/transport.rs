//! The transport rig sends through: reqwest (fetch in the browser), plus our headers and the
//! raw-request hook ([`Rewrite`]).

use std::future::Future;

use http::{HeaderName, HeaderValue, Request, Response};
use rig::http_client::{HttpClientExt, LazyBody, MultipartForm, Result, StreamingResponse};
use rig::wasm_compat::WasmCompatSend;
use rig_core as rig;
use rig_reqwest::ReqwestClient;

use crate::wire::Rewrite;

/// rig has no per-provider "extra headers" setting and no hook on the finished request, so both
/// live in a transport wrapper: extra headers (OpenCode Go's user agent, a proxy's key, the
/// browser opt-in for Anthropic) and the body rewrite for cache breakpoints.
#[derive(Clone, Debug)]
pub(crate) struct Transport {
    inner: ReqwestClient,
    headers: Vec<(HeaderName, HeaderValue)>,
    rewrite: Rewrite,
}

/// The shared HTTP client: reqwest over the browser's `fetch` on the web, rustls with ring elsewhere.
fn client() -> ReqwestClient {
    #[cfg(target_family = "wasm")]
    {
        ReqwestClient::default()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        native_client()
    }
}

/// Names ring as rustls's process-wide provider (once). Some other crate of the app may have enabled
/// rustls's other provider; naming ours leaves no ambiguity. An error only means one is installed.
// Reason: see `native_client`.
#[cfg(not(target_family = "wasm"))]
#[allow(deprecated)]
pub(crate) fn install_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// One process-wide client, so every call shares a connection pool.
// Reason: rustls deprecates its ring provider only for lacking post-quantum key exchange, which
// aws-lc-rs would add at the price of a C build on every platform; ring is the choice here.
#[cfg(not(target_family = "wasm"))]
#[allow(deprecated)]
fn native_client() -> ReqwestClient {
    use std::sync::OnceLock;
    static CLIENT: OnceLock<ReqwestClient> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            install_crypto();
            build_native()
        })
        .clone()
}

#[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
fn build_native() -> ReqwestClient {
    ReqwestClient::default()
}

/// Android: the platform verifier needs a JNI handle we do not have, so trust the bundled roots.
// Reason: see `native_client`.
#[cfg(target_os = "android")]
#[allow(deprecated)]
fn build_native() -> ReqwestClient {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map(|b| b.with_root_certificates(roots).with_no_client_auth());
    let built = config.ok().and_then(|cfg| {
        reqwest::Client::builder()
            .use_preconfigured_tls(cfg)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()
    });
    built.map_or_else(ReqwestClient::default, ReqwestClient::from)
}

impl Transport {
    /// Wraps the shared reqwest transport. Pairs that are not valid HTTP headers are dropped.
    pub(crate) fn new(extra: &[(String, String)], rewrite: Rewrite) -> Self {
        let headers = extra
            .iter()
            .filter_map(|(k, v)| {
                Some((
                    HeaderName::from_bytes(k.as_bytes()).ok()?,
                    HeaderValue::from_str(v).ok()?,
                ))
            })
            .collect();
        Self {
            inner: client(),
            headers,
            rewrite,
        }
    }

    fn stamp(&self, mut req: Request<bytes::Bytes>) -> Request<bytes::Bytes> {
        for (k, v) in &self.headers {
            req.headers_mut().insert(k.clone(), v.clone());
        }
        if !self.rewrite.is_noop()
            && let Some(body) = self.rewrite.apply(req.body())
        {
            // The length is recomputed by the transport for the new body.
            req.headers_mut().remove(http::header::CONTENT_LENGTH);
            *req.body_mut() = body;
        }
        req
    }

    fn stamp_plain<B>(&self, mut req: Request<B>) -> Request<B> {
        for (k, v) in &self.headers {
            req.headers_mut().insert(k.clone(), v.clone());
        }
        req
    }
}

impl HttpClientExt for Transport {
    fn send(
        &self,
        req: Request<bytes::Bytes>,
    ) -> impl Future<Output = Result<Response<LazyBody>>> + WasmCompatSend + 'static {
        self.inner.send(self.stamp(req))
    }

    fn send_multipart(
        &self,
        req: Request<MultipartForm>,
    ) -> impl Future<Output = Result<Response<LazyBody>>> + WasmCompatSend + 'static {
        self.inner.send_multipart(self.stamp_plain(req))
    }

    fn send_streaming(
        &self,
        req: Request<bytes::Bytes>,
    ) -> impl Future<Output = Result<StreamingResponse>> + WasmCompatSend {
        self.inner.send_streaming(self.stamp(req))
    }
}
