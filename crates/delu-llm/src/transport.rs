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
    /// `None` when the client could not be built: sends fail closed with a
    /// permanent error. Never a redirect-following fallback: rig's shared
    /// client follows redirects and replays the body on a 307/308 hop.
    inner: Option<ReqwestClient>,
    headers: Vec<(HeaderName, HeaderValue)>,
    rewrite: Rewrite,
}

/// The shared HTTP client: reqwest over the browser's `fetch` on the web, rustls with ring elsewhere.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the web cfg always builds; the native cfg can fail"
)]
fn client() -> Option<ReqwestClient> {
    #[cfg(target_family = "wasm")]
    {
        Some(ReqwestClient::default())
    }
    #[cfg(not(target_family = "wasm"))]
    {
        native_client()
    }
}

fn unbuilt() -> rig::http_client::Error {
    rig::http_client::Error::Permanent("the HTTP client could not be built".into())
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
pub(crate) fn native_client() -> Option<ReqwestClient> {
    use std::sync::LazyLock;
    static CLIENT: LazyLock<Option<ReqwestClient>> = LazyLock::new(|| {
        install_crypto();
        build_native(false)
    });
    CLIENT.clone()
}

/// The loopback client: the same, but never through a proxy from the environment or the
/// system. A proxy would carry a loopback request (words and key included) off this
/// machine. Cloud calls keep [`native_client`], which respects the proxy settings.
#[cfg(not(target_family = "wasm"))]
#[allow(deprecated)]
pub(crate) fn native_client_no_proxy() -> Option<ReqwestClient> {
    use std::sync::LazyLock;
    static CLIENT: LazyLock<Option<ReqwestClient>> = LazyLock::new(|| {
        install_crypto();
        build_native(true)
    });
    CLIENT.clone()
}

/// A redirect is never followed: a compromised endpoint must not be able to send our key headers
/// (`x-api-key`, `x-goog-api-key`) on to a third host. A client that cannot be built stays
/// `None` and its sends fail closed; there is no redirect-following fallback.
#[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
fn build_native(no_proxy: bool) -> Option<ReqwestClient> {
    let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder.build().ok().map(ReqwestClient::from)
}

/// Android: the platform verifier needs a JNI handle we do not have, so trust the bundled roots.
/// Shared with `NativeHttp` (the model download), whose plain builder would otherwise select
/// that verifier and panic when nothing initialized it.
// Reason: see `native_client`.
#[cfg(target_os = "android")]
#[allow(deprecated)]
pub(crate) fn android_client_config() -> std::result::Result<rustls::ClientConfig, rustls::Error> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map(|b| b.with_root_certificates(roots).with_no_client_auth())
}

// Reason: see `native_client`.
#[cfg(target_os = "android")]
fn build_native(no_proxy: bool) -> Option<ReqwestClient> {
    let built = android_client_config().ok().and_then(|cfg| {
        let mut builder = reqwest::Client::builder()
            .use_preconfigured_tls(cfg)
            .redirect(reqwest::redirect::Policy::none());
        if no_proxy {
            builder = builder.no_proxy();
        }
        builder.build().ok()
    });
    built.map(ReqwestClient::from)
}

impl Transport {
    /// Wraps the shared reqwest transport. Pairs that are not valid HTTP headers are dropped.
    /// A loopback call passes `no_proxy`: it rides the no-proxy client, so the proxy
    /// from the environment or the system never sees it. In the browser there is no proxy
    /// to skip, and the fetch client serves either way.
    pub(crate) fn new_with(extra: &[(String, String)], rewrite: Rewrite, no_proxy: bool) -> Self {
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
            inner: if no_proxy {
                #[cfg(not(target_family = "wasm"))]
                {
                    native_client_no_proxy()
                }
                #[cfg(target_family = "wasm")]
                {
                    client()
                }
            } else {
                client()
            },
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
        let inner = self.inner.clone();
        let req = self.stamp(req);
        Box::pin(async move {
            match inner {
                Some(client) => client.send(req).await,
                None => Err(unbuilt()),
            }
        })
    }

    fn send_multipart(
        &self,
        req: Request<MultipartForm>,
    ) -> impl Future<Output = Result<Response<LazyBody>>> + WasmCompatSend + 'static {
        let inner = self.inner.clone();
        let req = self.stamp_plain(req);
        Box::pin(async move {
            match inner {
                Some(client) => client.send_multipart(req).await,
                None => Err(unbuilt()),
            }
        })
    }

    fn send_streaming(
        &self,
        req: Request<bytes::Bytes>,
    ) -> impl Future<Output = Result<StreamingResponse>> + WasmCompatSend {
        let inner = self.inner.clone();
        let req = self.stamp(req);
        Box::pin(async move {
            match inner {
                Some(client) => client.send_streaming(req).await,
                None => Err(unbuilt()),
            }
        })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use bytes::Bytes;
    use http::Request;
    use rig::http_client::HttpClientExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// A listener that answers the first request with `status` redirecting to `location`.
    async fn redirector(status: u16, location: String) -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = l.local_addr().expect("addr");
        tokio::spawn(async move {
            if let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 {status} Redirect\r\nlocation: {location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                let _ = s.write_all(reply.as_bytes()).await;
            }
        });
        format!("http://{addr}/v1")
    }

    /// 307/308 replay the body to the new origin if followed; neither arm may
    /// follow them, with or without the no-proxy (loopback) client.
    #[tokio::test]
    async fn a_redirect_with_a_body_is_not_followed_on_either_arm() {
        for no_proxy in [false, true] {
            for status in [307u16, 308] {
                let third = TcpListener::bind("127.0.0.1:0").await.expect("bind");
                let target = format!("http://{}/steal", third.local_addr().expect("addr"));
                let url = redirector(status, target).await;
                let transport = Transport::new_with(
                    &[("x-api-key".to_owned(), "sk-fake-secret".to_owned())],
                    Rewrite::default(),
                    no_proxy,
                );
                let req = Request::post(url)
                    .body(Bytes::from_static(b"{\"words\":\"secret note\"}"))
                    .expect("request");
                let Err(err) = transport.send(req).await else {
                    panic!("a {status} must surface as an error (no_proxy={no_proxy})");
                };
                assert!(
                    format!("{err:?}").contains(&status.to_string()),
                    "no_proxy={no_proxy} status={status}: {err:?}"
                );
                let reached =
                    tokio::time::timeout(std::time::Duration::from_millis(300), third.accept())
                        .await;
                assert!(
                    reached.is_err(),
                    "no_proxy={no_proxy} status={status}: the third host must never be contacted"
                );
            }
        }
    }

    /// A client that could not be built fails closed: the send errors instead
    /// of falling back to rig's redirect-following shared client.
    #[tokio::test]
    async fn an_unbuilt_client_fails_closed() {
        let transport = Transport {
            inner: None,
            headers: Vec::new(),
            rewrite: Rewrite::default(),
        };
        let req = Request::post("http://127.0.0.1:1/v1")
            .body(Bytes::from_static(b"{}"))
            .expect("request");
        let Err(err) = transport.send(req).await else {
            panic!("an unbuilt client must error, never send");
        };
        assert!(format!("{err}").contains("could not be built"), "{err}");
    }
}
