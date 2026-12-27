//! `delu_ports::HttpClient` over the same transport the provider calls use (reqwest: rustls on
//! desktop, the browser's `fetch` on the web). It is what the decision gate (Jev) calls through.
//! Natively the exchange runs on the crate's network runtime, so any executor (the GPUI
//! foreground included) can poll it: reqwest and the timer need that reactor. A request's
//! `timeout_ms` bounds the whole exchange, as [`crate::NativeHttp`] does. The browser has no
//! timer in this layer, so on the web the caller bounds the wait. Errors never carry the URL.

use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture};
use rig::http_client::HttpClientExt;
use rig_core as rig;
use rig_reqwest::ReqwestClient;

/// Sends [`HttpRequest`]s on the shared reqwest client. Cheap to clone.
#[derive(Clone, Debug)]
pub struct FetchHttp {
    /// `None` when the client could not be built: sends fail closed. See
    /// `crate::transport::Transport`.
    inner: Option<ReqwestClient>,
}

impl FetchHttp {
    /// The shared client: the same one the provider calls use, including the Android TLS setup.
    /// Reqwest's own default builds rustls with `rustls-platform-verifier`, whose Android global
    /// needs a JNI context nobody passes; a decision-model request then panicked
    /// ("Expect rustls-platform-verifier to be initialized") on the foreground thread.
    #[cfg(not(target_family = "wasm"))]
    fn client() -> Option<ReqwestClient> {
        crate::transport::native_client()
    }

    /// On the web the transport is the browser's `fetch`, so the plain default is right.
    #[cfg(target_family = "wasm")]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "mirrors the native cfg's fallible client()"
    )]
    fn client() -> Option<ReqwestClient> {
        Some(ReqwestClient::default())
    }

    /// The no-proxy shared client, for calls to a server on this computer: the proxy
    /// from the environment or the system never sees a loopback request. On the web
    /// there is no proxy to skip, and the fetch client serves either way.
    #[cfg(not(target_family = "wasm"))]
    fn client_no_proxy() -> Option<ReqwestClient> {
        crate::transport::native_client_no_proxy()
    }

    #[cfg(target_family = "wasm")]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "mirrors the native cfg's fallible client_no_proxy()"
    )]
    fn client_no_proxy() -> Option<ReqwestClient> {
        Some(ReqwestClient::default())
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

    /// The no-proxy shared client (see `client_no_proxy`): same executor safety as
    /// [`FetchHttp::new`], for loopback calls only.
    #[must_use]
    pub fn no_proxy() -> Self {
        Self {
            inner: Self::client_no_proxy(),
        }
    }
}

/// Waits `time` on the shared network runtime, so that any executor can poll the wait, as it
/// polls a send. Native only: the browser has no timer in this layer.
///
/// ```
/// let wait = delu_llm::pause(std::time::Duration::from_millis(1));
/// futures::executor::block_on(wait);
/// ```
#[cfg(not(target_family = "wasm"))]
pub async fn pause(time: std::time::Duration) {
    // The only error is a runtime that could not be built, and then there is no wait.
    let _ = crate::offload(async move { tokio::time::sleep(time).await }).await;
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
        // Native: run on the shared network runtime (as RigClient does), so any executor can
        // poll this future. Reqwest and the timer need that reactor; polling them on the GPUI
        // foreground executor panicked ("there is no reactor running") on a network error.
        #[cfg(not(target_family = "wasm"))]
        {
            let client = self.inner.clone();
            let timeout_ms = request.timeout_ms;
            Box::pin(async move {
                let fut = async move {
                    let exchange = Self::exchange(client, request);
                    match timeout_ms {
                        Some(ms) => {
                            tokio::time::timeout(std::time::Duration::from_millis(ms), exchange)
                                .await
                                .unwrap_or_else(|_| {
                                    Err(PortError::Io("the request timed out".into()))
                                })
                        }
                        None => exchange.await,
                    }
                };
                crate::offload(fut)
                    .await
                    .map_err(|e| PortError::Io(e.to_string()))?
            })
        }
        #[cfg(target_family = "wasm")]
        {
            Box::pin(Self::exchange(self.inner.clone(), request))
        }
    }
}

impl FetchHttp {
    async fn exchange(
        client: Option<ReqwestClient>,
        request: HttpRequest,
    ) -> Result<HttpResponse, PortError> {
        let Some(client) = client else {
            return Err(PortError::Io("the HTTP client could not be built".into()));
        };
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
        let res = match client.send(req).await {
            Ok(res) => res,
            Err(e) => {
                // rig-reqwest turns a non-success reply into an error carrying its
                // status, headers and body. The ports contract (and NativeHttp)
                // deliver that reply as the response, so callers classify it
                // themselves: the key check reads a readable 401/403 as a refused
                // key, where a transport error read as unchecked/no-network.
                if let Some(status) = e.non_success_status() {
                    let headers: Vec<(String, String)> =
                        e.non_success_headers().map_or_default(|hs| {
                            hs.iter()
                                .filter_map(|(k, v)| {
                                    Some((k.to_string(), v.to_str().ok()?.to_owned()))
                                })
                                .collect()
                        });
                    return Ok(HttpResponse {
                        status: status.as_u16(),
                        headers,
                        body: e.non_success_body().unwrap_or_default().as_bytes().to_vec(),
                    });
                }
                return Err(io_without_url(e));
            }
        };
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
    /// Runs `fut` on a plain executor with no tokio runtime entered, the way the GPUI
    /// foreground executor polls futures. A panic comes back as the error so the
    /// failure names it instead of aborting the test binary.
    #[cfg(not(target_family = "wasm"))]
    #[allow(
        clippy::disallowed_methods,
        reason = "test-only: a plain thread is the non-tokio executor under test"
    )]
    fn run_on_plain_executor<F>(fut: F) -> Result<F::Output, String>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                futures::executor::block_on(fut)
            }));
            let msg = out.map_err(|p| {
                if let Some(s) = p.downcast_ref::<&str>() {
                    (*s).to_owned()
                } else if let Some(s) = p.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "panicked".to_owned()
                }
            });
            let _ = tx.send(msg);
        });
        rx.recv_timeout(std::time::Duration::from_secs(15))
            .map_err(|_| "fetch never finished on a plain executor".to_owned())?
    }

    /// A listening address that never answers: the kernel completes the handshake and
    /// buffers the request, so the client stalls until its own timeout cuts it off.
    /// The returned listener must stay alive for the call.
    #[cfg(not(target_family = "wasm"))]
    fn stalled_addr() -> (std::net::TcpListener, String) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stalled server");
        let addr = listener.local_addr().expect("stalled server addr");
        (listener, format!("http://{addr}/decide?secret=1"))
    }

    /// An address with nothing listening.
    #[cfg(not(target_family = "wasm"))]
    fn refused_addr() -> String {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .expect("bind then drop")
            .local_addr()
            .expect("refused addr")
            .port();
        format!("http://127.0.0.1:{port}/decide?secret=1")
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_stalled_endpoint_times_out_on_a_non_tokio_executor() {
        let http = FetchHttp::new();
        let (_server, url) = stalled_addr();
        let request = HttpRequest::new(delu_ports::HttpMethod::Get, url).timeout_ms(200);
        let outcome = run_on_plain_executor(async move { http.send(request).await })
            .unwrap_or_else(|e| panic!("FetchHttp panicked or hung off-tokio: {e}"));
        let err = outcome.expect_err("a stalled endpoint fails");
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(!err.to_string().contains("secret"), "{err}");
    }

    /// rig-reqwest reports a non-success reply as an error; FetchHttp hands it
    /// back as the response (the NativeHttp contract), so a readable 401
    /// reaches the key check as a refusal instead of a transport failure.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_refused_status_comes_back_as_a_response() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(
                b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 9\r\ncontent-type: application/json\r\n\r\nbad key!!",
            )
            .await
            .expect("write");
        });
        let http = FetchHttp::new();
        let request = HttpRequest::new(
            delu_ports::HttpMethod::Get,
            format!("http://{addr}/v1/models"),
        );
        let res = http
            .send(request)
            .await
            .expect("a refused reply is a response, not a transport error");
        server.await.expect("server");
        assert_eq!(res.status, 401);
        assert_eq!(res.body, b"bad key!!");
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_refused_endpoint_errors_on_a_non_tokio_executor() {
        let http = FetchHttp::new();
        let request =
            HttpRequest::new(delu_ports::HttpMethod::Get, refused_addr()).timeout_ms(5_000);
        let outcome = run_on_plain_executor(async move { http.send(request).await })
            .unwrap_or_else(|e| panic!("FetchHttp panicked or hung off-tokio: {e}"));
        let err = outcome.expect_err("a refused endpoint fails");
        assert!(!err.to_string().contains("secret"), "{err}");
    }
}
