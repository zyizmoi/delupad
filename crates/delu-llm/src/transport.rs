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
            inner: ReqwestClient::default(),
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
