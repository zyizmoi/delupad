//! `delu_ports::HttpClient` over reqwest with the same TLS setup as the provider calls (rustls with
//! ring), for the sign-in flows (code exchange, token refresh). Native only; poll it inside tokio.

use delu_ports::{
    HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture, ProgressReporter,
};

/// Sends [`HttpRequest`]s with reqwest. Must be polled inside a tokio runtime.
#[derive(Debug, Clone)]
pub struct NativeHttp {
    /// None when the client could not be built: sends then fail cleanly instead of
    /// panicking inside a default-client fallback.
    inner: Option<reqwest::Client>,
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
        Self::with_redirects(reqwest::redirect::Policy::none())
    }

    /// A client for downloads: follows up to five redirects, and only to HTTPS addresses (any
    /// host). Prefer [`NativeHttp::following_https_redirects_to`], which also pins the hosts.
    #[must_use]
    pub fn following_https_redirects() -> Self {
        Self::with_redirects(reqwest::redirect::Policy::custom(
            |a| match redirect_verdict(a.previous().len(), a.url(), None) {
                Ok(()) => a.follow(),
                Err(why) => a.error(why),
            },
        ))
    }

    /// A client for downloads from known hosts: follows up to five redirects, only to HTTPS
    /// addresses whose host is one of `hosts` (exact, case-insensitive). The embedding-model
    /// download passes `huggingface.co` and its CDN host, as `docs/architecture/network.md` states.
    #[must_use]
    pub fn following_https_redirects_to(hosts: &'static [&'static str]) -> Self {
        Self::with_redirects(reqwest::redirect::Policy::custom(
            move |a| match redirect_verdict(a.previous().len(), a.url(), Some(hosts)) {
                Ok(()) => a.follow(),
                Err(why) => a.error(why),
            },
        ))
    }

    /// A client that never consults a proxy from the environment or the system, for calls
    /// to a server on this computer: a proxy would take the request (and any key) off the
    /// machine, which is exactly what a loopback address must never do. Cloud calls keep
    /// the default client, which respects the proxy settings. Redirects still none.
    #[must_use]
    pub fn no_proxy() -> Self {
        Self::with_options(reqwest::redirect::Policy::none(), true)
    }

    fn with_redirects(policy: reqwest::redirect::Policy) -> Self {
        Self::with_options(policy, false)
    }

    fn with_options(policy: reqwest::redirect::Policy, no_proxy: bool) -> Self {
        crate::transport::install_crypto();
        // Android: a plain builder selects the platform verifier (feature-unified via rig),
        // which panics when nothing JNI-initialized it; the preconfigured config trusts the
        // bundled roots instead, exactly like the provider transport.
        #[cfg(target_os = "android")]
        let inner = crate::transport::android_client_config()
            .ok()
            .and_then(|cfg| {
                let mut builder = reqwest::Client::builder()
                    .use_preconfigured_tls(cfg)
                    .redirect(policy);
                if no_proxy {
                    builder = builder.no_proxy();
                }
                builder.build().ok()
            });
        #[cfg(not(target_os = "android"))]
        let inner = {
            let mut builder = reqwest::Client::builder().redirect(policy);
            if no_proxy {
                builder = builder.no_proxy();
            }
            builder.build().ok()
        };
        Self { inner }
    }
}

/// Whether a download may follow a redirect to `url` after `hops` earlier ones.
fn redirect_verdict(
    hops: usize,
    url: &reqwest::Url,
    hosts: Option<&[&str]>,
) -> Result<(), &'static str> {
    if hops >= 5 {
        return Err("too many redirects");
    }
    if url.scheme() != "https" {
        return Err("redirect to a non-HTTPS address");
    }
    if let Some(hosts) = hosts {
        let host = url.host_str().unwrap_or("");
        if !hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            return Err("redirect to a host outside the allowlist");
        }
    }
    Ok(())
}

fn build_request(
    inner: &reqwest::Client,
    request: HttpRequest,
) -> Result<reqwest::RequestBuilder, PortError> {
    let method = match request.method {
        HttpMethod::Get => reqwest::Method::GET,
        HttpMethod::Post => reqwest::Method::POST,
        HttpMethod::Put => reqwest::Method::PUT,
        HttpMethod::Patch => reqwest::Method::PATCH,
        HttpMethod::Delete => reqwest::Method::DELETE,
        _ => return Err(PortError::Unsupported("http method".into())),
    };
    let mut b = inner.request(method, &request.url);
    for (k, v) in &request.headers {
        b = b.header(k, v);
    }
    if let Some(ms) = request.timeout_ms {
        b = b.timeout(std::time::Duration::from_millis(ms));
    }
    Ok(b.body(request.body))
}

impl HttpClient for NativeHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let Some(inner) = inner else {
                return Err(PortError::Io("the HTTP client could not be built".into()));
            };
            let res = build_request(&inner, request)?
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

    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let Some(inner) = inner else {
                return Err(PortError::Io("the HTTP client could not be built".into()));
            };
            let mut res = build_request(&inner, request)?
                .send()
                .await
                .map_err(|e| PortError::Io(e.without_url().to_string()))?;
            let status = res.status().as_u16();
            let headers = res
                .headers()
                .iter()
                .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string())))
                .collect();
            let total = res.content_length();
            let mut received: u64 = 0;
            let mut body: Vec<u8> = Vec::new();
            while let Some(chunk) = res
                .chunk()
                .await
                .map_err(|e| PortError::Io(e.without_url().to_string()))?
            {
                received = received.saturating_add(chunk.len() as u64);
                body.extend_from_slice(&chunk);
                progress(received, total);
            }
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clients_build() {
        assert!(NativeHttp::new().inner.is_some(), "plain client builds");
        assert!(
            NativeHttp::following_https_redirects().inner.is_some(),
            "redirect-following client builds"
        );
        assert!(
            NativeHttp::following_https_redirects_to(&["huggingface.co"])
                .inner
                .is_some(),
            "allowlisted redirect client builds"
        );
    }

    #[test]
    fn redirects_follow_only_https_and_only_listed_hosts() {
        const HF: &[&str] = &["huggingface.co", "us.aws.cdn.hf.co"];
        let url = |s: &str| reqwest::Url::parse(s).unwrap();
        let cdn = url("https://us.aws.cdn.hf.co/repos/x/model.safetensors");
        assert_eq!(redirect_verdict(0, &cdn, Some(HF)), Ok(()));
        assert_eq!(
            redirect_verdict(0, &url("https://US.AWS.CDN.HF.CO/x"), Some(HF)),
            Ok(())
        );
        assert!(redirect_verdict(0, &url("https://evil.example/x"), Some(HF)).is_err());
        assert!(redirect_verdict(0, &url("https://cdn.hf.co.evil.example/x"), Some(HF)).is_err());
        assert!(redirect_verdict(0, &url("http://us.aws.cdn.hf.co/x"), Some(HF)).is_err());
        assert!(redirect_verdict(5, &cdn, Some(HF)).is_err());
        // Without a list, any https host (the old behaviour).
        assert_eq!(
            redirect_verdict(0, &url("https://evil.example/x"), None),
            Ok(())
        );
    }

    #[test]
    fn send_with_progress_streams_chunks() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (reports, res) = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0_u8; 1024];
                let mut req: Vec<u8> = Vec::new();
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut buf).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                sock.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 11\r\nconnection: close\r\n\r\nhello",
                )
                .await
                .unwrap();
                sock.flush().await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                sock.write_all(b" world").await.unwrap();
                sock.flush().await.unwrap();
            });
            let reports = Arc::new(Mutex::new(Vec::new()));
            let seen = reports.clone();
            let res = NativeHttp::new()
                .send_with_progress(
                    HttpRequest::new(HttpMethod::Get, format!("http://127.0.0.1:{port}/x")),
                    Arc::new(move |received, total| {
                        seen.lock().unwrap().push((received, total));
                    }),
                )
                .await
                .unwrap();
            (reports, res)
        });
        assert_eq!(res.status, 200);
        assert_eq!(res.body, b"hello world");
        let reports = reports.lock().unwrap();
        assert!(reports.len() >= 2, "streamed in parts: {reports:?}");
        assert_eq!(reports.last(), Some(&(11, Some(11))));
        assert!(
            reports.windows(2).all(|w| w[0].0 < w[1].0),
            "increasing: {reports:?}"
        );
    }
}
