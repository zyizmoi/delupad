//! Native functions injected into the JS context: fetch transport, sleep, randomness, log.

use std::sync::Arc;
use std::time::Duration;

use delu_ports::{HttpClient, HttpMethod, HttpRequest};
use rquickjs::function::Async;
use rquickjs::{ArrayBuffer, Ctx, Exception, Function, Result};

pub(crate) type SharedHttp = Arc<dyn HttpClient + Send + Sync>;

fn method(name: &str) -> Option<HttpMethod> {
    Some(match name {
        "GET" => HttpMethod::Get,
        "POST" => HttpMethod::Post,
        "PUT" => HttpMethod::Put,
        "PATCH" => HttpMethod::Patch,
        "DELETE" => HttpMethod::Delete,
        _ => return None,
    })
}

/// Installs `__hostFetch`, `__hostSleep`, `__hostRandom` and `__hostLog` on the global object.
pub(crate) fn install(ctx: &Ctx<'_>, http: SharedHttp) -> Result<()> {
    let globals = ctx.globals();

    globals.set(
        "__hostFetch",
        Function::new(
            ctx.clone(),
            Async(
                move |verb: String, url: String, headers_json: String, body: Option<String>| {
                    let http = Arc::clone(&http);
                    // Bodies cross the boundary as binary strings (one char per byte).
                    #[allow(clippy::cast_possible_truncation)]
                    let body: Vec<u8> = body
                        .map(|s| s.chars().map(|c| c as u32 as u8).collect())
                        .unwrap_or_default();
                    async move { fetch(http.as_ref(), &verb, url, &headers_json, body).await }
                },
            ),
        ),
    )?;

    globals.set(
        "__hostSleep",
        Function::new(
            ctx.clone(),
            Async(|ms: f64| async move {
                // Saturating float-to-int casts are intended: negative and NaN become 0.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let ms = ms.max(0.0) as u64;
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }),
        ),
    )?;

    globals.set("__hostRandom", Function::new(ctx.clone(), random))?;

    globals.set(
        "__hostLog",
        Function::new(ctx.clone(), |_level: String, _msg: String| {
            // Harness logging is dropped: it may contain prompts, which are the user's text.
        }),
    )?;
    Ok(())
}

fn random(ctx: Ctx<'_>, n: usize) -> Result<ArrayBuffer<'_>> {
    if n > 65_536 {
        return Err(Exception::throw_message(
            &ctx,
            "getRandomValues: quota exceeded",
        ));
    }
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf)
        .map_err(|_| Exception::throw_message(&ctx, "randomness unavailable"))?;
    ArrayBuffer::new(ctx, buf)
}

/// Returns JSON `[status, headers_json, body_as_binary_string]`; status 0 means transport failure.
async fn fetch(
    http: &(dyn HttpClient + Send + Sync),
    verb: &str,
    url: String,
    headers_json: &str,
    body: Vec<u8>,
) -> String {
    let fail = || "[0,\"[]\",\"\"]".to_string();
    let Some(method) = method(verb) else {
        return fail();
    };
    let Ok(headers) = serde_json::from_str::<Vec<(String, String)>>(headers_json) else {
        return fail();
    };
    let mut req = HttpRequest::new(method, url).body(body);
    req.headers = headers;
    let Ok(res) = http.send(req).await else {
        return fail();
    };
    let headers = serde_json::to_string(&res.headers).unwrap_or_else(|_| "[]".into());
    let bin: String = res.body.iter().map(|&b| char::from(b)).collect();
    serde_json::to_string(&(res.status, headers, bin)).unwrap_or_else(|_| fail())
}
