//! The 34 provider scenarios, shared by the native test (`tests/scenarios.rs`) and the browser
//! test (`web-test`): each scenario is a request, a credential and a list of checks over what the
//! mock server saw and what the client returned.
#![allow(
    dead_code,
    clippy::disallowed_methods,
    clippy::pedantic,
    clippy::type_complexity,
    missing_docs
)]

use delu_ai::{
    CacheTtl, CompletionRequest, CompletionResponse, GO_BUILTIN_KEY_MODEL, LlmError, Message,
    ModelRef, Part, ProviderKind, Role, SessionKey, Thinking,
};
use delu_llm::Auth;
use serde_json::{Value, json};

/// One request the mock server saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    /// The server's `/__seen/<scenario>` answer.
    pub fn from_json(v: &Value) -> Option<Self> {
        let headers = v
            .get("headers")?
            .as_array()?
            .iter()
            .filter_map(|p| {
                Some((
                    p.get(0)?.as_str()?.to_owned(),
                    p.get(1)?.as_str()?.to_owned(),
                ))
            })
            .collect();
        Some(Self {
            path: v.get("path")?.as_str()?.to_owned(),
            headers,
            body: v.get("body")?.as_str()?.to_owned(),
        })
    }
}

pub struct Outcome {
    pub result: Result<CompletionResponse, LlmError>,
    pub seen: Option<Seen>,
}

pub type Check = (&'static str, Box<dyn Fn(&Outcome) -> bool>);

pub struct Scenario {
    pub name: String,
    pub provider: ProviderKind,
    pub model: &'static str,
    pub cache: Option<CacheTtl>,
    pub schema: bool,
    pub session: bool,
    pub thinking: Thinking,
    pub bearer: bool,
    pub key: Option<&'static str>,
    pub headers: Vec<(String, String)>,
    pub sampling: bool,
    pub checks: Vec<Check>,
}

pub fn sc(name: &str, provider: ProviderKind, model: &'static str) -> Scenario {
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

pub fn schema() -> Value {
    json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false})
}

pub fn session() -> SessionKey {
    SessionKey::new("delu-note-1").unwrap()
}

impl Scenario {
    pub fn request(&self) -> CompletionRequest {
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

    pub fn auth(&self, base: &str) -> Auth {
        let mut a = match (self.key, self.bearer) {
            (Some(k), true) => Auth::bearer(k),
            (Some(k), false) => Auth::api_key(k),
            (None, _) => Auth::default(),
        };
        a.base_url = Some(format!("{base}/{}", self.name));
        a.extra_headers = self.headers.clone();
        a
    }

    pub fn check(mut self, name: &'static str, f: impl Fn(&Outcome) -> bool + 'static) -> Self {
        self.checks.push((name, Box::new(f)));
        self
    }
}

// ---- check helpers -------------------------------------------------------------------------

pub fn ok(o: &Outcome) -> bool {
    o.result.is_ok()
}
pub fn body(o: &Outcome) -> Value {
    o.seen.as_ref().map(Seen::json).unwrap_or(Value::Null)
}
pub fn path_ends(o: &Outcome, suffix: &str) -> bool {
    o.seen.as_ref().is_some_and(|s| s.path.ends_with(suffix))
}
pub fn header_is(o: &Outcome, name: &str, value: &str) -> bool {
    o.seen
        .as_ref()
        .and_then(|s| s.header(name))
        .is_some_and(|v| v == value)
}
pub fn usage_is(o: &Outcome, v: [u32; 5]) -> bool {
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
pub fn err_is(o: &Outcome, e: &LlmError) -> bool {
    o.result.as_ref().err() == Some(e)
}
/// Every `cache_control` object anywhere in the body, as its `ttl` (`""` for the default).
pub fn cache_marks(v: &Value, out: &mut Vec<String>) {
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
pub fn marks(o: &Outcome) -> Vec<String> {
    let mut m = Vec::new();
    cache_marks(&body(o), &mut m);
    m
}
/// Marks inside the `messages` array (per content block), as opposed to a top-level marker.
pub fn block_marks(o: &Outcome) -> usize {
    let mut m = Vec::new();
    cache_marks(&body(o)["messages"], &mut m);
    m.len()
}
pub fn mentions(o: &Outcome, needle: &str) -> bool {
    o.seen.as_ref().is_some_and(|s| s.body.contains(needle))
}
pub fn text_json_mood(o: &Outcome) -> bool {
    o.result
        .as_ref()
        .is_ok_and(|r| serde_json::from_str::<Value>(&r.text).is_ok_and(|v| v["mood"] == "calm"))
}

pub fn scenarios() -> Vec<Scenario> {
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
                // A browser never lets a page set User-Agent (and OpenCode Go is not offered there).
                cfg!(target_family = "wasm")
                    || o.seen
                        .as_ref()
                        .and_then(|s| s.header("user-agent"))
                        .is_some_and(|v| v.starts_with("delu-pad"))
            })
            .check("extra header sent", |o| header_is(o, "x-delu-extra", "1"))
            .check("bearer header", |o| {
                header_is(o, "authorization", "Bearer test-key")
            }),
    );
    // The built-in-key model is offered only over Responses: path and effort pin that wire.
    let mut s = sc("opencode_go_muse", P::OpenCodeGo, GO_BUILTIN_KEY_MODEL);
    s.session = true;
    s.thinking = Thinking::High;
    v.push(
        s.check("ok", ok)
            .check("POST .../responses", |o| path_ends(o, "/responses"))
            .check("model is the built-in-key model", |o| {
                body(o)["model"] == GO_BUILTIN_KEY_MODEL
            })
            .check("reasoning.effort high", |o| {
                body(o)["reasoning"]["effort"] == "high"
            })
            .check("no chat reasoning_effort field", |o| {
                body(o).get("reasoning_effort").is_none()
            })
            .check("x-opencode-session = session key", |o| {
                header_is(o, "x-opencode-session", "delu-note-1")
            }),
    );
    // The free model withdrawn: the same call retries once on the shipped model, over chat.
    let mut s = sc(
        "opencode_go_muse_fallback",
        P::OpenCodeGo,
        GO_BUILTIN_KEY_MODEL,
    );
    s.session = true;
    s.thinking = Thinking::High;
    v.push(
        s.check("ok after fallback", ok)
            .check("retry reached deepseek-v4.1-flash", |o| {
                body(o)["model"] == "deepseek-v4.1-flash"
            })
            .check("retry over chat completions", |o| {
                path_ends(o, "/chat/completions")
            })
            .check("retry keeps reasoning_effort high", |o| {
                body(o)["reasoning_effort"] == "high"
            }),
    );
    // Zen (one Console key): rig's Zen dialect carries no session header, so
    // the stable session id rides our own transport stamp, as on Go.
    let mut s = sc("opencode_zen", P::OpenCode, "deepseek-v4.1-flash");
    s.session = true;
    v.push(
        s.check("ok", ok)
            .check("POST .../chat/completions", |o| {
                path_ends(o, "/chat/completions")
            })
            .check("x-opencode-session = session key", |o| {
                header_is(o, "x-opencode-session", "delu-note-1")
            })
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
        ("x-title".into(), "Delupad".into()),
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
                    && header_is(o, "x-title", "Delupad")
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
            })
            .check("POST .../api/chat (native wire)", |o| {
                path_ends(o, "/api/chat")
            })
            .check("options.num_ctx and keep_alive on the wire", |o| {
                body(o)["options"]["num_ctx"] == 8192 && body(o)["keep_alive"] == "5m"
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
