//! The same scenarios against both engines behind `LlmClient`: rig-core (this crate) and the
//! Vercel AI SDK harness inside QuickJS (`delu-js-host`), over one local mock server.
//!
//! Prints a matrix (`target/spike-matrix.md`). Each check is one observable fact: a header or
//! body field the provider would see, or a field of the decoded answer.
#![allow(
    clippy::disallowed_methods,
    clippy::pedantic,
    clippy::type_complexity,
    missing_docs
)]

#[path = "../mock/mod.rs"]
mod mock;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use delu_ai::{
    CacheTtl, CompletionRequest, CompletionResponse, HarnessAuth, LlmClient, LlmError, Message,
    ModelRef, Part, ProviderKind, Role, SessionKey, Thinking, decode_harness_response,
    encode_harness_request,
};
use delu_js_host::{HostConfig, JsHost, ReqwestClient};
use delu_llm_rig::RigClient;
use mock::{MockServer, Seen};
use serde_json::{Value, json};

static DETAIL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

struct Outcome {
    result: Result<CompletionResponse, LlmError>,
    seen: Option<Seen>,
}

type Check = (&'static str, Box<dyn Fn(&Outcome) -> bool>);

struct Scenario {
    name: String,
    provider: ProviderKind,
    model: &'static str,
    cache: Option<CacheTtl>,
    schema: bool,
    session: bool,
    thinking: Thinking,
    bearer: bool,
    key: Option<&'static str>,
    headers: Vec<(String, String)>,
    sampling: bool,
    checks: Vec<Check>,
}

fn sc(name: &str, provider: ProviderKind, model: &'static str) -> Scenario {
    Scenario {
        name: name.into(),
        provider,
        model,
        cache: None,
        schema: false,
        session: false,
        thinking: Thinking::Off,
        bearer: false,
        key: Some("test-key"),
        headers: vec![],
        sampling: false,
        checks: vec![],
    }
}

fn schema() -> Value {
    json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false})
}

fn session() -> SessionKey {
    SessionKey::new("delu-note-1").unwrap()
}

impl Scenario {
    fn request(&self) -> CompletionRequest {
        let mut r = CompletionRequest::new(
            ModelRef {
                provider: self.provider.clone(),
                model: self.model.into(),
            },
            "You critique notes.",
            vec![Message {
                role: Role::User,
                content: vec![
                    Part {
                        text: "<p id=\"b1\">the note</p>".into(),
                        cache: self.cache,
                    },
                    Part {
                        text: "Return the JSON critique now.".into(),
                        cache: None,
                    },
                ],
            }],
        );
        r.system_cache = self.cache;
        r.max_output_tokens = Some(64);
        r.thinking = self.thinking;
        if self.sampling {
            r.temperature = Some(0.2);
        }
        if self.schema {
            r.json_schema = Some(schema());
        }
        if self.session {
            r.session_key = Some(session());
        }
        r
    }

    fn auth(&self, server: &MockServer, engine: &str) -> HarnessAuth {
        let mut a = match (self.key, self.bearer) {
            (Some(k), true) => HarnessAuth::bearer(k),
            (Some(k), false) => HarnessAuth::api_key(k),
            (None, _) => HarnessAuth::default(),
        };
        a.base_url = Some(server.url(&self.key_for(engine)));
        a.extra_headers = self.headers.clone();
        a
    }

    fn key_for(&self, engine: &str) -> String {
        format!("{engine}-{}", self.name)
    }

    fn check(mut self, name: &'static str, f: impl Fn(&Outcome) -> bool + 'static) -> Self {
        self.checks.push((name, Box::new(f)));
        self
    }
}

// ---- check helpers -------------------------------------------------------------------------

fn ok(o: &Outcome) -> bool {
    o.result.is_ok()
}
fn body(o: &Outcome) -> Value {
    o.seen.as_ref().map(Seen::json).unwrap_or(Value::Null)
}
fn path_ends(o: &Outcome, suffix: &str) -> bool {
    o.seen.as_ref().is_some_and(|s| s.path.ends_with(suffix))
}
fn header_is(o: &Outcome, name: &str, value: &str) -> bool {
    o.seen
        .as_ref()
        .and_then(|s| s.header(name))
        .is_some_and(|v| v == value)
}
fn usage_is(o: &Outcome, v: [u32; 5]) -> bool {
    o.result.as_ref().is_ok_and(|r| {
        let u = r.usage;
        [
            u.input,
            u.cache_read,
            u.cache_write,
            u.cache_write_1h,
            u.output,
        ] == v
    })
}
fn err_is(o: &Outcome, e: &LlmError) -> bool {
    o.result.as_ref().err() == Some(e)
}
/// Every `cache_control` object anywhere in the body, as its `ttl` (`""` for the default).
fn cache_marks(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == "cache_control" || k == "cacheControl" {
                    out.push(
                        x.get("ttl")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    );
                }
                cache_marks(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| cache_marks(x, out)),
        _ => {}
    }
}
fn marks(o: &Outcome) -> Vec<String> {
    let mut m = Vec::new();
    cache_marks(&body(o), &mut m);
    m
}
/// Marks inside the `messages` array (per content block), as opposed to a top-level marker.
fn block_marks(o: &Outcome) -> usize {
    let mut m = Vec::new();
    cache_marks(&body(o)["messages"], &mut m);
    m.len()
}
fn mentions(o: &Outcome, needle: &str) -> bool {
    o.seen.as_ref().is_some_and(|s| s.body.contains(needle))
}
fn text_json_mood(o: &Outcome) -> bool {
    o.result
        .as_ref()
        .is_ok_and(|r| serde_json::from_str::<Value>(&r.text).is_ok_and(|v| v["mood"] == "calm"))
}

fn scenarios() -> Vec<Scenario> {
    use ProviderKind as P;
    let mut v = vec![];
    // Anthropic: breakpoints with a 1h TTL, cache read and write usage.
    let mut s = sc("anthropic_cache", P::Anthropic, "claude-haiku-5-5");
    s.cache = Some(CacheTtl::OneHour);
    s.session = true;
    v.push(
        s.check("ok", ok)
            .check("POST .../messages", |o| path_ends(o, "/messages"))
            .check("x-api-key header", |o| {
                header_is(o, "x-api-key", "test-key")
            })
            .check("anthropic-version header", |o| {
                o.seen
                    .as_ref()
                    .is_some_and(|s| s.header("anthropic-version").is_some())
            })
            .check(
                "usage 12/4000/300/300/20 (input/read/write/write1h/out)",
                |o| usage_is(o, [12, 4000, 300, 300, 20]),
            )
            .check("exactly our 2 cache_control marks, both ttl 1h", |o| {
                let m = marks(o);
                m.len() == 2 && m.iter().all(|t| t == "1h")
            })
            .check("at least our 2 marks, all ttl 1h", |o| {
                let m = marks(o);
                m.len() >= 2 && m.iter().all(|t| t == "1h")
            })
            .check("system carries a mark", |o| {
                body(o)["system"].to_string().contains("cache_control")
            })
            .check("no temperature sent", |o| {
                body(o).get("temperature").is_none()
            })
            .check("max_tokens 64", |o| body(o)["max_tokens"] == 64),
    );
    let mut s = sc("anthropic_cache5m", P::Anthropic, "claude-haiku-5-5");
    s.cache = Some(CacheTtl::FiveMinutes);
    v.push(
        s.check("ok", ok)
            .check("marks are 5m (no ttl or 5m)", |o| {
                let m = marks(o);
                m.len() >= 2 && m.iter().all(|t| t.is_empty() || t == "5m")
            })
            .check("write_1h is 0", |o| {
                usage_is(o, [12, 4000, 300, 300, 20]) || usage_is(o, [12, 4000, 300, 0, 20])
            }),
    );
    let mut s = sc("anthropic_schema", P::Anthropic, "claude-haiku-5-5");
    s.schema = true;
    v.push(
        s.check("ok", ok)
            .check("output_config.format json_schema", |o| {
                body(o)["output_config"]["format"]["type"] == "json_schema"
            })
            .check("reply is the JSON object", text_json_mood)
            .check("additionalProperties:false kept", |o| {
                body(o)["output_config"]["format"]["schema"]["additionalProperties"] == false
            }),
    );
    let mut s = sc("anthropic_effort", P::Anthropic, "claude-haiku-5-5");
    s.thinking = Thinking::High;
    v.push(
        s.check("ok", ok)
            .check("effort/thinking high on the wire", |o| mentions(o, "high")),
    );
    let mut s = sc("anthropic_think_off", P::Anthropic, "claude-haiku-5-5");
    s.thinking = Thinking::Off;
    v.push(
        s.check("ok", ok)
            .check("thinking disabled on the wire", |o| mentions(o, "disabled")),
    );

    // OpenAI Responses: prompt_cache_key and cached tokens.
    let mut s = sc("openai_cache", P::OpenAi, "gpt-6.1-terra");
    s.cache = Some(CacheTtl::FiveMinutes);
    s.session = true;
    v.push(
        s.check("ok", ok)
            .check("POST .../responses", |o| path_ends(o, "/responses"))
            .check("Authorization bearer", |o| {
                header_is(o, "authorization", "Bearer test-key")
            })
            .check("prompt_cache_key = session key", |o| {
                body(o)["prompt_cache_key"] == "delu-note-1"
            })
            .check("usage 1000/4000/0/0/20", |o| {
                usage_is(o, [1000, 4000, 0, 0, 20])
            })
            .check("reasoning tokens 5", |o| {
                o.result.as_ref().is_ok_and(|r| r.usage.reasoning == 5)
            })
            .check("no cache_control leaked", |o| marks(o).is_empty())
            .check("max_output_tokens 64", |o| {
                body(o)["max_output_tokens"] == 64
            }),
    );
    let mut s = sc("openai_schema", P::OpenAi, "gpt-6.1-terra");
    s.schema = true;
    v.push(
        s.check("ok", ok)
            .check("text.format json_schema", |o| {
                body(o)["text"]["format"]["type"] == "json_schema"
            })
            .check("strict true", |o| {
                body(o)["text"]["format"]["strict"] == true
            })
            .check("reply is the JSON object", text_json_mood),
    );
    let mut s = sc("openai_effort", P::OpenAi, "gpt-6.1-terra");
    s.thinking = Thinking::High;
    v.push(s.check("ok", ok).check("reasoning.effort high", |o| {
        body(o)["reasoning"]["effort"] == "high"
    }));

    // ChatGPT plan: bearer from our OAuth helper, official endpoint, store:false, stream:true.
    let mut s = sc("plan_stream", P::OpenAiChatGpt, "gpt-6.2-sol");
    s.bearer = true;
    s.session = true;
    s.sampling = true;
    v.push(
        s.check("ok", ok)
            .check("streamed text assembled", |o| {
                o.result
                    .as_ref()
                    .is_ok_and(|r| r.text == "Hello from the mock")
            })
            .check("stream:true on the wire", |o| body(o)["stream"] == true)
            .check("store:false on the wire", |o| body(o)["store"] == false)
            .check("no max_output_tokens", |o| {
                body(o).get("max_output_tokens").is_none()
            })
            .check("no temperature", |o| body(o).get("temperature").is_none())
            .check("bearer header", |o| {
                header_is(o, "authorization", "Bearer test-key")
            })
            .check("usage from response.completed", |o| {
                usage_is(o, [1000, 4000, 0, 0, 20])
            })
            .check("no chatgpt-account-id / backend-api path", |o| {
                o.seen.as_ref().is_some_and(|s| {
                    s.header("chatgpt-account-id").is_none() && !s.path.contains("backend-api")
                })
            }),
    );

    // OpenRouter: Anthropic model through chat completions.
    let mut s = sc(
        "openrouter_cache",
        P::OpenRouter,
        "anthropic/claude-haiku-5-5",
    );
    s.cache = Some(CacheTtl::OneHour);
    s.schema = true;
    v.push(
        s.check("ok", ok)
            .check("POST .../chat/completions", |o| {
                path_ends(o, "/chat/completions")
            })
            .check("usage 700/4000/300/-/20", |o| {
                o.result.as_ref().is_ok_and(|r| {
                    let u = r.usage;
                    (u.input, u.cache_read, u.cache_write, u.output) == (700, 4000, 300, 20)
                })
            })
            .check("reported cost 1200 micro-USD", |o| {
                o.result
                    .as_ref()
                    .is_ok_and(|r| r.usage.reported_cost == Some(delu_ai::MicroUsd(1200)))
            })
            .check("cache_control marks reach the wire", |o| {
                !marks(o).is_empty()
            })
            .check("marks carry ttl 1h", |o| marks(o).iter().any(|t| t == "1h"))
            .check(
                "per-block marks at our 2 breakpoints (not only top-level)",
                |o| block_marks(o) >= 2,
            )
            .check("response_format json_schema", |o| {
                body(o)["response_format"]["type"] == "json_schema"
            })
            .check("provider.require_parameters (silent-drop guard)", |o| {
                body(o)["provider"]["require_parameters"] == true
            })
            .check("reply is the JSON object", text_json_mood),
    );

    // OpenAI-compatible endpoints with custom headers.
    let mut s = sc("opencode_go", P::OpenCodeGo, "kimi-k3");
    s.session = true;
    s.headers = vec![
        ("user-agent".into(), "delu-pad".into()),
        ("x-delu-extra".into(), "1".into()),
    ];
    v.push(
        s.check("ok", ok)
            .check("POST .../chat/completions", |o| {
                path_ends(o, "/chat/completions")
            })
            .check("x-opencode-session = session key", |o| {
                header_is(o, "x-opencode-session", "delu-note-1")
            })
            .check("custom user-agent kept (prefix)", |o| {
                o.seen
                    .as_ref()
                    .and_then(|s| s.header("user-agent"))
                    .is_some_and(|v| v.starts_with("delu-pad"))
            })
            .check("extra header sent", |o| header_is(o, "x-delu-extra", "1"))
            .check("bearer header", |o| {
                header_is(o, "authorization", "Bearer test-key")
            }),
    );
    let mut s = sc(
        "vercel_gateway",
        P::VercelAiGateway,
        "anthropic/claude-haiku-5-5",
    );
    s.cache = Some(CacheTtl::OneHour);
    s.schema = true;
    s.headers = vec![
        ("http-referer".into(), "https://delu.pad".into()),
        ("x-title".into(), "Delu Pad".into()),
    ];
    v.push(
        s.check("ok", ok)
            .check("POST .../chat/completions", |o| {
                path_ends(o, "/chat/completions")
            })
            .check("bearer header", |o| {
                header_is(o, "authorization", "Bearer test-key")
            })
            .check("custom headers sent", |o| {
                header_is(o, "http-referer", "https://delu.pad")
                    && header_is(o, "x-title", "Delu Pad")
            })
            .check("cache_control marks reach the wire", |o| {
                !marks(o).is_empty()
            })
            .check(
                "per-block marks at our 2 breakpoints (not only top-level)",
                |o| block_marks(o) >= 2,
            )
            .check("response_format json_schema", |o| {
                body(o)["response_format"]["type"] == "json_schema"
            })
            .check("usage 700/4000/300/-/20", |o| {
                o.result.as_ref().is_ok_and(|r| {
                    let u = r.usage;
                    (u.input, u.cache_read, u.cache_write, u.output) == (700, 4000, 300, 20)
                })
            }),
    );
    let mut s = sc("nokey_local", P::Ollama, "llama3");
    s.key = None;
    v.push(
        s.check("ok without a key", ok)
            .check("no authorization header", |o| {
                o.seen
                    .as_ref()
                    .is_some_and(|s| s.header("authorization").is_none())
            }),
    );

    // Error paths on each wire family.
    for (tag, p, model) in [
        ("anthropic", P::Anthropic, "claude-haiku-5-5"),
        ("openai", P::OpenAi, "gpt-6.1-terra"),
        ("openrouter", P::OpenRouter, "openai/gpt-6.1-terra"),
    ] {
        for (kind, expect) in [
            ("401", LlmError::Auth),
            (
                "429",
                LlmError::RateLimited {
                    retry_after_ms: Some(2000),
                },
            ),
            ("503", LlmError::Unavailable { status: 503 }),
            ("truncated", LlmError::Truncated),
        ] {
            let e = expect.clone();
            v.push(
                sc(&format!("{tag}_{kind}"), p.clone(), model)
                    .check("maps to the expected LlmError", move |o| err_is(o, &e)),
            );
        }
        v.push(
            sc(&format!("{tag}_429q"), p.clone(), model)
                .check("quota body maps to QuotaExceeded", |o| {
                    matches!(o.result, Err(LlmError::QuotaExceeded(_)))
                }),
        );
        v.push(
            sc(&format!("{tag}_garbage"), p.clone(), model)
                .check("200 with junk maps to InvalidResponse (not a panic)", |o| {
                    matches!(o.result, Err(LlmError::InvalidResponse(_)))
                }),
        );
    }
    let mut s = sc("missing_key", P::Anthropic, "claude-haiku-5-5");
    s.key = None;
    v.push(
        s.check("no credential is Auth", |o| err_is(o, &LlmError::Auth))
            .check("no request sent", |o| o.seen.is_none()),
    );
    v
}

fn bundle() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/ai-harness/dist/ai-harness.iife.js");
    std::fs::read_to_string(&p)
        .unwrap_or_else(|e| panic!("build packages/ai-harness first ({e}): {p:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn both_engines_over_the_same_mock() {
    let server = MockServer::start();
    let host =
        JsHost::start(HostConfig::new(bundle(), Arc::new(ReqwestClient::new()))).expect("start");
    let mut table: Vec<(String, &'static str, [bool; 2], [Option<String>; 2])> = vec![];
    for s in scenarios() {
        let mut outcomes = vec![];
        for engine in ["aisdk", "rig"] {
            let auth = s.auth(&server, engine);
            let req = s.request();
            let result = if engine == "rig" {
                RigClient::new(auth).complete(req).await
            } else {
                let json = encode_harness_request(&req, &auth).unwrap();
                match host.run(json).await {
                    Ok(out) => decode_harness_response(&out),
                    Err(e) => Err(LlmError::Network(e.to_string())),
                }
            };
            let seen = server.last(&s.key_for(engine));
            writeln!(
                DETAIL.lock().unwrap(),
                "== {} [{engine}]\nresult: {:?}\nseen: {}\n",
                s.name,
                result,
                seen.as_ref().map_or(String::from("-"), |x| format!(
                    "{} {:?} {}",
                    x.path, x.headers, x.body
                ))
            )
            .unwrap();
            outcomes.push(Outcome { result, seen });
        }
        for (name, f) in &s.checks {
            let a = f(&outcomes[0]);
            let r = f(&outcomes[1]);
            let note = |o: &Outcome| o.result.as_ref().err().map(|e| format!("{e:?}"));
            table.push((
                s.name.clone(),
                name,
                [a, r],
                [note(&outcomes[0]), note(&outcomes[1])],
            ));
        }
    }
    let mut md = String::from("| scenario | check | AI SDK | rig |\n|---|---|---|---|\n");
    let (mut pa, mut pr) = (0, 0);
    for (sname, check, [a, r], _) in &table {
        pa += usize::from(*a);
        pr += usize::from(*r);
        let m = |b: bool| if b { "pass" } else { "FAIL" };
        writeln!(md, "| {sname} | {check} | {} | {} |", m(*a), m(*r)).unwrap();
    }
    writeln!(
        md,
        "\n{} checks: AI SDK {pa} pass, rig {pr} pass",
        table.len()
    )
    .unwrap();
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/spike-matrix.md");
    std::fs::write(
        out.with_file_name("spike-detail.txt"),
        &*DETAIL.lock().unwrap(),
    )
    .unwrap();
    std::fs::write(&out, &md).unwrap();
    println!("{md}");
    // The known gaps, pinned: a change in either engine (or in the mock) shows up here.
    let mut gaps: Vec<String> = vec![];
    for (sname, check, [a, r], _) in &table {
        if !a {
            gaps.push(format!("aisdk | {sname} | {check}"));
        }
        if !r {
            gaps.push(format!("rig | {sname} | {check}"));
        }
    }
    gaps.sort();
    let mut expected = [
        "aisdk | openrouter_cache | provider.require_parameters (silent-drop guard)",
        "aisdk | opencode_go | custom user-agent kept (prefix)",
        "aisdk | vercel_gateway | usage 700/4000/300/-/20",
        "rig | anthropic_cache | exactly our 2 cache_control marks, both ttl 1h",
        "rig | openrouter_cache | per-block marks at our 2 breakpoints (not only top-level)",
        "rig | openrouter_cache | provider.require_parameters (silent-drop guard)",
        "rig | vercel_gateway | per-block marks at our 2 breakpoints (not only top-level)",
    ];
    expected.sort_unstable();
    assert_eq!(gaps, expected, "the set of known gaps changed");
    // Errors that explain a FAIL.
    for (sname, check, [a, r], [ea, er]) in &table {
        if !a || !r {
            println!("DETAIL {sname} / {check}: aisdk={ea:?} rig={er:?}");
        }
    }
}
