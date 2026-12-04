//! rig-core engine: startup is the first client build; every call builds client and model.
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]
mod common;
use common::{auth, request, rss_kb, time_calls};
use delu_ai::{LlmClient, ProviderKind};
use delu_llm_rig::RigClient;

fn main() {
    let base = std::env::args().nth(1).expect("mock base url");
    let n: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    println!("rss_idle_kb={}", rss_kb());
    let t = std::time::Instant::now();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    println!(
        "startup_ms={:.2} (runtime only; rig has no engine to start)",
        t.elapsed().as_secs_f64() * 1e3
    );
    for (name, kind) in [
        ("anthropic", ProviderKind::Anthropic),
        ("openai", ProviderKind::OpenAi),
    ] {
        let c = RigClient::new(auth(&base, &format!("bench_{name}")));
        time_calls(name, n, || {
            let r = rt
                .block_on(c.complete(request(kind.clone())))
                .expect("call");
            assert!(r.usage.output > 0);
        });
    }
}
