//! Shared by the three benchmark binaries: the request, timing and RSS helpers.
#![allow(dead_code, clippy::disallowed_methods, clippy::pedantic, missing_docs)]

use std::time::Instant;

use delu_ai::{
    CacheTtl, CompletionRequest, HarnessAuth, Message, ModelRef, Part, ProviderKind, Role,
    SessionKey,
};

pub fn rss_kb() -> u64 {
    let pid = std::process::id().to_string();
    let o = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&o.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

pub fn request(kind: ProviderKind) -> CompletionRequest {
    let model = if matches!(kind, ProviderKind::Anthropic) {
        "claude-haiku-5-5"
    } else {
        "gpt-6.1-terra"
    };
    let mut r = CompletionRequest::new(
        ModelRef {
            provider: kind,
            model: model.into(),
        },
        "You critique notes. Be brief and exact.",
        vec![Message {
            role: Role::User,
            content: vec![
                Part {
                    text: "<p id=\"b1\">the note, a few hundred words in the real app</p>".into(),
                    cache: Some(CacheTtl::OneHour),
                },
                Part {
                    text: "Return the JSON critique now.".into(),
                    cache: None,
                },
            ],
        }],
    );
    r.system_cache = Some(CacheTtl::OneHour);
    r.max_output_tokens = Some(256);
    r.session_key = Some(SessionKey::new("delu-bench").unwrap());
    r.json_schema = Some(
        serde_json::json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false}),
    );
    r
}

pub fn auth(base: &str, scenario: &str) -> HarnessAuth {
    let mut a = HarnessAuth::api_key("test-key");
    a.base_url = Some(format!("{base}/{scenario}"));
    a
}

/// Runs `f` once cold, then `n` times, and prints the numbers.
pub fn time_calls(label: &str, n: usize, mut f: impl FnMut()) {
    let t = Instant::now();
    f();
    let first = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    for _ in 0..n {
        f();
    }
    let avg = t.elapsed().as_secs_f64() * 1e3 / n as f64;
    println!(
        "{label}: first_ms={first:.2} avg_ms={avg:.3} rss_kb={}",
        rss_kb()
    );
}
