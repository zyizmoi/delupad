//! A transport wrapper that adds fixed headers to every request (custom endpoints, gateways).

use rig::http_client::{HttpClientExt, LazyBody, MultipartForm, Result, StreamingResponse};
use rig::wasm_compat::WasmCompatSend;
use rig_core as rig;
use rig_reqwest::ReqwestClient;
use std::future::Future;

use http::{HeaderName, HeaderValue, Request, Response};

/// rig has no per-provider "extra headers" setting, so extra headers (OpenCode Go's user agent,
/// Vercel AI Gateway attribution headers, a proxy's key) go in a transport wrapper.
#[derive(Clone, Debug)]
pub struct HeaderHttp {
    inner: ReqwestClient,
    headers: Vec<(HeaderName, HeaderValue)>,
}

impl HeaderHttp {
    /// Wraps the shared reqwest transport. Pairs that are not valid HTTP headers are dropped.
    #[must_use]
    pub fn new(extra: &[(String, String)]) -> Self {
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
            inner: ReqwestClient::default(),
            headers,
        }
    }

    fn stamp<B>(&self, mut req: Request<B>) -> Request<B> {
        for (k, v) in &self.headers {
            req.headers_mut().insert(k.clone(), v.clone());
        }
        req
    }
}

impl HttpClientExt for HeaderHttp {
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
        self.inner.send_multipart(self.stamp(req))
    }

    fn send_streaming(
        &self,
        req: Request<bytes::Bytes>,
    ) -> impl Future<Output = Result<StreamingResponse>> + WasmCompatSend {
        self.inner.send_streaming(self.stamp(req))
    }
}
