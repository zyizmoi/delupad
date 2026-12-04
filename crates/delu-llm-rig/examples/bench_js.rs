//! AI SDK engine: QuickJS host with the real harness bundle (read at runtime).
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]
mod common;
use std::sync::Arc;

use common::{auth, request, rss_kb, time_calls};
use delu_ai::{LlmClient, ProviderKind};
use delu_js_host::{HostConfig, JsHost, JsLlmClient, ReqwestClient};
use futures::executor::block_on;

fn main() {
    let base = std::env::args().nth(1).expect("mock base url");
    let bundle = std::env::args().nth(2).expect("bundle path");
    let n: usize = std::env::args()
        .nth(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    println!("rss_idle_kb={}", rss_kb());
    let js = std::fs::read_to_string(bundle).expect("bundle");
    let t = std::time::Instant::now();
    let host = JsHost::start(HostConfig::new(js, Arc::new(ReqwestClient::new()))).expect("start");
    println!("startup_ms={:.2}", t.elapsed().as_secs_f64() * 1e3);
    println!("rss_after_start_kb={}", rss_kb());
    // One shared host, as in the app; the client only carries the credential.
    let host = Arc::new(host);
    for (name, kind) in [
        ("anthropic", ProviderKind::Anthropic),
        ("openai", ProviderKind::OpenAi),
    ] {
        let a = auth(&base, &format!("bench_{name}"));
        let h = delu_ai::encode_harness_request(&request(kind.clone()), &a).unwrap();
        let _ = &h;
        let host = Arc::clone(&host);
        time_calls(name, n, move || {
            let json = delu_ai::encode_harness_request(&request(kind.clone()), &a).unwrap();
            let out = block_on(host.run(json)).expect("run");
            let r = delu_ai::decode_harness_response(&out).expect("ok");
            assert!(r.usage.output > 0);
        });
    }
    let _ = JsLlmClient::new;
    let _: Option<&dyn LlmClient> = None;
}
