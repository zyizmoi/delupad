//! Spike benchmark: startup time, per-call time and RSS. Run in release mode:
//! `cargo run --release -p delu-js-host --example bench -- <harness.js> [calls]`
//! `... --example bench -- serve` runs only the mock server (for comparing other runtimes).
#![allow(clippy::disallowed_methods, clippy::doc_markdown, clippy::pedantic)] // native-only test/bench code: threads and wall clocks are fine here
#![allow(missing_docs)]

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::time::Instant;

use delu_ai::{
    CompletionRequest, HarnessAuth, Message, ModelRef, ProviderKind, Role, encode_harness_request,
};
use delu_js_host::{HostConfig, JsHost, ReqwestClient};
use futures::executor::block_on;

fn rss_kb() -> String {
    let pid = std::process::id().to_string();
    let o = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let server = common::MockServer::start();
    if args.get(1).map(String::as_str) == Some("serve") {
        println!("{}", server.base);
        std::thread::sleep(std::time::Duration::from_secs(600));
        return;
    }
    let harness = std::fs::read_to_string(&args[1]).expect("harness");
    let calls: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(50);
    println!("rss_before_kb={}", rss_kb());
    let t = Instant::now();
    let host =
        JsHost::start(HostConfig::new(harness, Arc::new(ReqwestClient::new()))).expect("start");
    println!("startup_ms={:.1}", t.elapsed().as_secs_f64() * 1e3);
    println!("rss_after_start_kb={}", rss_kb());
    for (name, kind) in [
        ("anthropic", ProviderKind::Anthropic),
        ("openai", ProviderKind::OpenAi),
        ("openrouter", ProviderKind::OpenRouter),
    ] {
        let mut auth = HarnessAuth::api_key("test-key");
        auth.base_url = Some(server.base.clone());
        let mut r = CompletionRequest::new(
            ModelRef {
                provider: kind,
                model: "m".into(),
            },
            "s",
            vec![Message::text(Role::User, "hi")],
        );
        r.max_output_tokens = Some(64);
        let req = encode_harness_request(&r, &auth).expect("encode");
        let t = Instant::now();
        block_on(host.run(req.clone())).expect("first");
        let first = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        for _ in 0..calls {
            block_on(host.run(req.clone())).expect("call");
        }
        let avg = t.elapsed().as_secs_f64() * 1e3 / calls as f64;
        println!(
            "{name}: first_ms={first:.1} avg_ms={avg:.2} rss_kb={}",
            rss_kb()
        );
    }
}
