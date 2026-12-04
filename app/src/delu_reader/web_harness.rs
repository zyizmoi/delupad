//! The web end of the AI harness (wasm32 only): calls `deluAiHarness.run` from the bundle that
//! `web/build.sh` writes next to the wasm (`ai-harness.js`, loaded by `index.html`).
//!
//! The bundle is the same Vercel AI SDK module the native build runs in QuickJS; the browser's
//! own `fetch` is passed in, with `web: true` so providers without CORS support are refused.

use delu_ai::{HarnessTransport, LlmError, LlmFuture};
use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Calls the JS harness bundle through wasm-bindgen.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebHarness;

fn global(name: &str) -> Result<JsValue, LlmError> {
    Reflect::get(&js_sys::global(), &JsValue::from_str(name))
        .ok()
        .filter(|v| !v.is_undefined() && !v.is_null())
        .ok_or_else(|| LlmError::Network("the AI harness bundle is not loaded".into()))
}

fn call(request_json: &str) -> Result<Promise, LlmError> {
    let fail = |what: &str| LlmError::Network(format!("AI harness bridge: {what}"));
    let ns = global("deluAiHarness")?;
    let run: Function = Reflect::get(&ns, &JsValue::from_str("run"))
        .map_err(|_| fail("no run()"))?
        .dyn_into()
        .map_err(|_| fail("run is not a function"))?;
    let fetch: Function = global("fetch")?.dyn_into().map_err(|_| fail("no fetch"))?;
    let fetch = fetch.bind0(&js_sys::global());
    let host = Object::new();
    Reflect::set(&host, &"fetch".into(), &fetch).map_err(|_| fail("host"))?;
    Reflect::set(&host, &"web".into(), &JsValue::TRUE).map_err(|_| fail("host"))?;
    run.call2(&ns, &JsValue::from_str(request_json), &host)
        .map_err(|_| fail("run threw"))?
        .dyn_into()
        .map_err(|_| fail("run did not return a promise"))
}

impl HarnessTransport for WebHarness {
    fn run(&self, request_json: String) -> LlmFuture<'_, Result<String, LlmError>> {
        Box::pin(async move {
            let promise = call(&request_json)?;
            let v = JsFuture::from(promise)
                .await
                .map_err(|_| LlmError::Network("AI harness bridge: run rejected".into()))?;
            v.as_string()
                .ok_or_else(|| LlmError::InvalidResponse("harness did not return a string".into()))
        })
    }
}
