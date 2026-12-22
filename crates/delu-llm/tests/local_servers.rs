//! Conformance suite for servers on this computer: one fake server per
//! first-class profile (Ollama native, LM Studio, a llama.cpp-style
//! OpenAI-compatible server) and one for "other" (a typed loopback
//! OpenAI-compatible address). Loopback only, ephemeral ports, canned
//! replies shaped like the documented wires; no model is loaded and no
//! address outside `127.0.0.1` is contacted.
//!
//! Each test names its finding (F1-F11) from
//! the local-servers audit. Every wire shape here is quoted from the servers' own source.

#![cfg(not(target_family = "wasm"))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use delu_ai::{
    CompletionRequest, LlmClient, LlmError, Message, ModelRef, ProviderConfig, ProviderKind, Role,
    StreamEvent, Thinking,
};
use delu_llm::{Auth, FetchHttp, LocalServerKind, RigClient, probe_local_server};
use delu_ports::MemorySecretStore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request the fake server received.
#[derive(Clone, Debug)]
struct Seen {
    first_line: String,
    body: String,
}

/// What the fake server answers.
enum Resp {
    /// Status, content type, body, sent at once.
    Json(u16, &'static str, String),
    /// SSE payload (already framed), sent at once.
    Sse(String),
    /// Wait, then send the SSE payload (a model loading).
    DelayedSse(Duration, String),
    /// Wait, then send a status and JSON body.
    DelayedJson(Duration, u16, String),
    /// Headers plus a partial chunk, then the socket drops.
    BrokenSse(String),
    /// Accept and read the request, answer nothing (stall / cancel).
    Hold,
    /// Read until the client socket closes, then set the flag.
    HoldUntilClosed(Arc<AtomicBool>),
    /// A redirect to `Location`.
    Redirect(u16, String),
}

struct Fake {
    root: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Fake {
    /// The first lines and bodies seen, in arrival order.
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen lock").clone()
    }
    fn bodies(&self) -> Vec<String> {
        self.seen
            .lock()
            .expect("seen lock")
            .iter()
            .map(|s| s.body.clone())
            .collect()
    }
    fn stop(self) {
        self.handle.abort();
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one fake-server loop reads as one story: accept, read, record, answer"
)]
async fn start<F>(handler: F) -> Fake
where
    F: Fn(&Seen) -> Resp + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake server");
    let addr = listener.local_addr().expect("fake server addr");
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let recorded = Arc::clone(&seen);
    let handler = Arc::new(handler);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let seen = Arc::clone(&recorded);
            let handler = Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break p + 4;
                            }
                        }
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                let len: usize = head
                    .to_ascii_lowercase()
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let (head_lines, body) = request.split_once("\r\n\r\n").expect("request");
                let seen_req = Seen {
                    first_line: head_lines.lines().next().unwrap_or("").to_owned(),
                    body: body.to_owned(),
                };
                seen.lock().expect("seen lock").push(seen_req.clone());
                match handler(&seen_req) {
                    Resp::Json(code, ctype, payload) => {
                        let resp = format!(
                            "HTTP/1.1 {code} X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                    Resp::Sse(payload) => {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                    Resp::DelayedSse(delay, payload) => {
                        tokio::time::sleep(delay).await;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                    Resp::DelayedJson(delay, code, payload) => {
                        tokio::time::sleep(delay).await;
                        let resp = format!(
                            "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                    Resp::BrokenSse(partial) => {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n{partial}"
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.flush().await;
                    }
                    Resp::Hold => {
                        // Read until the client goes away, then end.
                        let mut sink = [0u8; 1024];
                        loop {
                            match sock.read(&mut sink).await {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {}
                            }
                        }
                    }
                    Resp::HoldUntilClosed(closed) => {
                        let mut sink = [0u8; 1024];
                        loop {
                            match sock.read(&mut sink).await {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {}
                            }
                        }
                        closed.store(true, Ordering::SeqCst);
                    }
                    Resp::Redirect(code, location) => {
                        let resp = format!(
                            "HTTP/1.1 {code} Redirect\r\nlocation: {location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                }
            });
        }
    });
    Fake {
        root: format!("http://{addr}"),
        seen,
        handle,
    }
}

/// One SSE chat chunk in the `OpenAI` shape.
#[allow(
    clippy::needless_pass_by_value,
    reason = "callers build a fresh delta per chunk; the macro then borrows it"
)]
fn sse_chunk(
    delta: serde_json::Value,
    finish: Option<&str>,
    usage: Option<serde_json::Value>,
) -> String {
    let mut chunk = serde_json::json!({
        "id": "x", "object": "chat.completion.chunk", "created": 0, "model": "m",
        "choices": [{
            "index": 0, "delta": delta,
            "finish_reason": finish.map_or(serde_json::Value::Null, |f| serde_json::Value::String(f.to_owned()))
        }]
    });
    if let Some(u) = usage {
        chunk["usage"] = u;
    }
    format!("data: {chunk}\n\n")
}

/// A non-streaming OpenAI-shaped chat reply carrying `content`.
fn openai_reply(content: &str) -> String {
    serde_json::json!({
        "id": "x", "object": "chat.completion", "created": 0, "model": "m",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": content},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
    })
    .to_string()
}

/// A request shaped like the app's: schema, thinking asked low, a cap.
fn shaped(kind: ProviderKind, model: &str) -> CompletionRequest {
    let mut r = CompletionRequest::new(
        ModelRef {
            provider: kind,
            model: model.to_owned(),
        },
        "rules",
        vec![Message::text(Role::User, "hi")],
    );
    r.json_schema = Some(serde_json::json!({"type": "object"}));
    r.thinking = Thinking::Low;
    r.max_output_tokens = Some(256);
    r
}

fn client(
    kind: ProviderKind,
    base: Option<String>,
    model: &str,
) -> Box<dyn LlmClient + Send + Sync> {
    let mut config = ProviderConfig::new(kind, model);
    config.base_url = base;
    delu_llm::client_for(&config, Arc::new(MemorySecretStore::new()), "conformance/1")
        .expect("client builds")
}

async fn probe(
    root: &str,
    hint: LocalServerKind,
    timeout_ms: u64,
) -> Result<delu_llm::DiscoveredLocalServer, LlmError> {
    let http = FetchHttp::no_proxy();
    probe_local_server(&http, root, hint, None, timeout_ms).await
}

// ---------------------------------------------------------------- profiles

#[tokio::test]
async fn ollama_profile_lists_native_and_chats_native() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"name":"llama3.1:8b","size":4661222400,"details":{"parameter_size":"8B"}}]}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("POST /api/show") {
            // Only the presence of "completion" is relied on (quoted);
            // the other capability string here is illustrative.
            Resp::Json(
                200,
                "application/json",
                r#"{"capabilities":["completion","thinking"]}"#.to_owned(),
            )
        } else if req.first_line.starts_with("POST /api/chat") {
            Resp::Json(
                200,
                "application/json",
                r#"{"model":"mm","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":"{}"},"done":true,"done_reason":"stop","prompt_eval_count":11,"eval_count":4}"#
                    .to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::Ollama, 2_000)
        .await
        .expect("Ollama profile found");
    assert_eq!(found.kind, LocalServerKind::Ollama);
    assert_eq!(found.models.len(), 1);
    assert_eq!(found.models[0].id, "llama3.1:8b");
    assert_eq!(found.models[0].size_bytes, Some(4_661_222_400));
    assert_eq!(
        found.models[0].chat,
        Some(true),
        "/api/show capabilities holding completion chat"
    );

    let c = client(ProviderKind::Ollama, Some(fake.root.clone()), "llama3.1:8b");
    let reply = c
        .complete(shaped(ProviderKind::Ollama, "llama3.1:8b"))
        .await
        .expect("native chat answers");
    assert_eq!(reply.text, "{}");
    assert_eq!((reply.usage.input, reply.usage.output), (11, 4));

    let bodies = fake.bodies();
    let chat = bodies.last().expect("chat seen");
    assert!(
        chat.contains("\"num_ctx\""),
        "num_ctx sized per request: {chat}"
    );
    assert!(
        chat.contains("\"keep_alive\":\"5m\""),
        "keep_alive sent: {chat}"
    );
    // H6: Ollama cuts a long prompt without a word unless told not to.
    assert!(
        chat.contains("\"truncate\":false") && chat.contains("\"shift\":false"),
        "never cut the prompt to fit: {chat}"
    );
    assert!(
        chat.contains("\"think\":false"),
        "thinking off natively: {chat}"
    );
    assert!(
        chat.contains("\"format\""),
        "schema as native format: {chat}"
    );
    fake.stop();
}

#[tokio::test]
async fn lmstudio_profile_supplements_context_from_rest_list() {
    let fake = start(|req: &Seen| {
        match req.first_line.as_str() {
            l if l.starts_with("GET /v1/models") => Resp::Json(
                200,
                "application/json",
                r#"{"object":"list","data":[{"id":"qwen2.5-7b-instruct","object":"model"},{"id":"text-embedding-nomic","object":"model"}]}"#
                    .to_owned(),
            ),
            l if l.starts_with("GET /api/v1/models") => Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"type":"llm","publisher":"lmstudio-community","key":"qwen2.5-7b-instruct","display_name":"Qwen2.5 7B Instruct","architecture":"qwen2","size_bytes":4683074250,"params_string":"7B","loaded_instances":[{"id":"qwen2.5-7b-instruct","config":{"context_length":32768,"eval_batch_size":512}}],"max_context_length":131072},{"type":"embedding","publisher":"nomic-ai","key":"text-embedding-nomic","display_name":"Nomic Embed","loaded_instances":[],"max_context_length":2048}]}"#
                    .to_owned(),
            ),
            l if l.starts_with("GET /api/v0/models") => Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"qwen2.5-7b-instruct","type":"llm","state":"loaded","max_context_length":32768},{"id":"text-embedding-nomic","type":"embeddings","state":"not-loaded","max_context_length":2048}]}"#
                    .to_owned(),
            ),
            l if l.contains("chat/completions") => {
                Resp::Json(200, "application/json", openai_reply("{}"))
            }
            _ => Resp::Json(404, "application/json", "{}".to_owned()),
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::LmStudio, 2_000)
        .await
        .expect("LM Studio profile found");
    assert_eq!(found.models.len(), 2);
    let chat_model = found
        .models
        .iter()
        .find(|m| m.id == "qwen2.5-7b-instruct")
        .expect("chat model");
    assert_eq!(
        chat_model.context_length,
        Some(32768),
        "loaded window from the v1 REST list"
    );

    let kind = ProviderKind::LmStudio;
    let c = client(kind.clone(), Some(fake.root.clone()), "qwen2.5-7b-instruct");
    let reply = c
        .complete(shaped(kind, "qwen2.5-7b-instruct"))
        .await
        .expect("LM Studio chat answers");
    assert_eq!(reply.text, "{}");
    let bodies = fake.bodies();
    let chat = bodies.last().expect("chat seen");
    assert!(chat.contains("response_format"), "schema offered: {chat}");
    assert!(
        chat.contains("\"reasoning_effort\":\"none\""),
        "thinking off: {chat}"
    );
    fake.stop();
}

#[tokio::test]
async fn llama_profile_streams_reasoning_separately_from_text() {
    // A llama.cpp-shaped server reached as "another address": /v1/models
    // names one loaded model with its modalities, chat streams
    // `reasoning_content` apart from `content`, usage rides the last chunk.
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(404, "application/json", "{}".to_owned())
        } else if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"object":"list","data":[{"id":"m.gguf","object":"model","owned_by":"llamacpp","architecture":{"input_modalities":["text"],"output_modalities":["text"]},"created":1735142223,"meta":{"vocab_type":2,"n_vocab":128256,"n_ctx_train":131072,"n_embd":4096,"n_params":8030261312,"size":4912898304}}]}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            let payload = format!(
                "{}{}{}data: [DONE]\n\n",
                sse_chunk(serde_json::json!({"role": "assistant", "reasoning_content": "weighing"}), None, None),
                sse_chunk(serde_json::json!({"content": "{\"annotations\":[]}"}), Some("stop"), Some(serde_json::json!({"prompt_tokens": 42, "completion_tokens": 7, "total_tokens": 49}))),
                ""
            );
            Resp::Sse(payload)
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("llama profile found");
    // A typed address is named by what answers there, and keeps that address.
    assert_eq!(found.kind, LocalServerKind::LlamaCpp);
    assert_eq!(found.root, fake.root);
    assert_eq!(found.models[0].id, "m.gguf");
    assert_eq!(
        found.models[0].chat, None,
        "text output alone proves nothing: a reranker has it too"
    );

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m.gguf");
    let mut texts: Vec<String> = Vec::new();
    let mut reasoning_chars = 0usize;
    let reply = c
        .complete_stream(shaped(kind, "m.gguf"), &mut |e: StreamEvent| match e {
            StreamEvent::Text(t) => texts.push(t),
            StreamEvent::Reasoning { chars } => reasoning_chars += chars,
            _ => {}
        })
        .await
        .expect("stream finishes");
    assert_eq!(reply.text, "{\"annotations\":[]}");
    assert_eq!(
        texts.concat(),
        reply.text,
        "reasoning never enters visible text"
    );
    assert!(reasoning_chars > 0, "reasoning reported as its own events");
    assert_eq!((reply.usage.input, reply.usage.output), (42, 7));
    fake.stop();
}

#[tokio::test]
async fn other_profile_schema_ignored_prose_reply_still_parses() {
    // A server that accepts `response_format` and ignores it, answering
    // prose around the JSON: the prompt's own JSON demand carries the
    // read, and the tolerant extraction finds the object.
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"generic-7b","object":"model","created":1735142223,"owned_by":"vllm","root":"generic-7b","max_model_len":32768}]}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(404, "application/json", "{}".to_owned())
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Json(
                200,
                "application/json",
                openai_reply("Here is the critique: {\"annotations\":[]}"),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    // A vLLM-shaped card carries its window: `max_model_len` is read as
    // the window in use (quoted from vLLM's serving code).
    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("generic profile found");
    assert_eq!(found.models[0].context_length, Some(32768));

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "generic-7b");
    let reply = c
        .complete(shaped(kind, "generic-7b"))
        .await
        .expect("ignored-schema reply still answers");
    let value = delu_ai::extract_json(&reply.text).expect("object found in prose");
    assert_eq!(value["annotations"], serde_json::json!([]));
    fake.stop();
}

#[tokio::test]
async fn think_tags_in_content_stay_out_of_the_parsed_reply() {
    // Thinking left inside `content` (reasoning-format none): the JSON
    // after `</think>` parses and no thinking word reaches a field.
    let content = "<think>silently weighing the claim</think>{\"annotations\":[{\"block_id\":\"b1\",\"quote\":\"Everyone agrees\",\"kind\":\"question\",\"severity\":\"minor\",\"confidence\":\"high\",\"title\":\"Who disagrees?\",\"body\":\"Who would change this?\",\"question_for_author\":\"Who disagrees?\",\"sources\":[]}]}";
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Json(200, "application/json", openai_reply(content))
        } else if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"m"}]}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let reply = c.complete(shaped(kind, "m")).await.expect("answers");
    let parsed: delu_ai::CritiqueResponse = serde_json::from_value(
        delu_ai::extract_json_local(&reply.text).expect("json spans the think block"),
    )
    .expect("critique parses");
    assert_eq!(parsed.annotations.len(), 1);
    assert!(!parsed.annotations[0].title.contains("weighing"));
    assert!(!parsed.annotations[0].body.contains("weighing"));
    fake.stop();
}

// ------------------------------------------------------------- fault paths

#[tokio::test]
async fn streamed_schema_refusal_retries_without_and_remembers() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions")
            && req.body.contains("response_format")
        {
            Resp::Json(
                400,
                "application/json",
                r#"{"error":{"message":"response_format is not supported by this server"}}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Sse(format!(
                "{}data: [DONE]\n\n",
                sse_chunk(serde_json::json!({"content": "{}"}), Some("stop"), None)
            ))
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let mut sink = |_e: StreamEvent| {};
    let reply = c
        .complete_stream(shaped(kind.clone(), "m"), &mut sink)
        .await
        .expect("schema-less retry answers");
    assert_eq!(reply.text, "{}");
    let second = c
        .complete_stream(shaped(kind, "m"), &mut sink)
        .await
        .expect("remembered call answers");
    assert_eq!(second.text, "{}");

    let chats: Vec<String> = fake
        .seen()
        .into_iter()
        .map(|s| s.body)
        .filter(|b| b.contains("\"messages\""))
        .collect();
    assert_eq!(chats.len(), 3, "refusal, retry, remembered");
    assert!(chats[0].contains("response_format"), "first offered it");
    assert!(!chats[1].contains("response_format"), "retry without it");
    assert!(!chats[2].contains("response_format"), "remembered");
    fake.stop();
}

/// The `OpenAI` wire of a local server with short limits, so a test can tell the local
/// budget from the cloud one in seconds.
fn hurried(fake: &Fake, cloud_ms: u64, local_ms: u64) -> (RigClient, ProviderKind) {
    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = RigClient::new(Auth::default()).with_timeouts(
        Duration::from_millis(cloud_ms),
        Duration::from_millis(local_ms),
    );
    (c, kind)
}

fn late_answer(delay_ms: u64) -> Resp {
    Resp::DelayedSse(
        Duration::from_millis(delay_ms),
        format!(
            "{}data: [DONE]\n\n",
            sse_chunk(serde_json::json!({"content": "{}"}), Some("stop"), None)
        ),
    )
}

#[tokio::test]
async fn slow_first_chunk_a_loading_model_still_answers() {
    // Cold load before the first chunk: the local first-chunk budget is what applies,
    // not the cloud per-chunk one. The server waits far longer than the cloud limit.
    let fake = start(|_: &Seen| late_answer(900)).await;
    let (c, kind) = hurried(&fake, 200, 20_000);
    let reply = c
        .complete_stream(shaped(kind, "m"), &mut |_e: StreamEvent| {})
        .await
        .expect("loading model answers");
    assert_eq!(reply.text, "{}");
    fake.stop();
}

const LOADING_503: &str =
    r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#;

/// H7: a server that is still loading when the limit runs out is reported as loading,
/// on both paths.
#[tokio::test]
async fn a_model_that_never_finishes_loading_is_said_to_be_loading() {
    let fake = start(|_: &Seen| Resp::Json(503, "application/json", LOADING_503.to_owned())).await;
    let (c, kind) = hurried(&fake, 20_000, 1_200);
    assert_eq!(
        c.complete(shaped(kind.clone(), "m")).await,
        Err(LlmError::ModelLoading)
    );
    assert!(fake.seen().len() >= 2, "it was waited for");
    let mut announced = false;
    let got = c
        .complete_stream(shaped(kind, "m"), &mut |e: StreamEvent| {
            announced |= matches!(e, StreamEvent::Loading);
        })
        .await;
    assert_eq!(got, Err(LlmError::ModelLoading));
    assert!(announced);
    fake.stop();
}

/// The retry after a loading answer gets only what is left of the limit, never a whole
/// new one.
#[tokio::test]
async fn the_loading_wait_never_runs_past_the_limit_by_a_whole_attempt() {
    use std::sync::atomic::AtomicUsize;
    for streamed in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen_calls = Arc::clone(&calls);
        let fake = start(move |_: &Seen| {
            if seen_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Resp::DelayedJson(Duration::from_millis(2_500), 503, LOADING_503.to_owned())
            } else {
                Resp::Hold
            }
        })
        .await;
        let (c, kind) = hurried(&fake, 20_000, 3_000);
        let call = async {
            if streamed {
                c.complete_stream(shaped(kind.clone(), "m"), &mut |_e: StreamEvent| {})
                    .await
            } else {
                c.complete(shaped(kind.clone(), "m")).await
            }
        };
        let got = tokio::time::timeout(Duration::from_millis(4_500), call)
            .await
            .expect("over within the limit, not limit plus another attempt");
        assert_eq!(got, Err(LlmError::ModelLoading), "streamed: {streamed}");
        fake.stop();
    }
}

/// H6: each server's own words for a prompt that does not fit settle as too long, never
/// as a failed read. The Ollama sentence arrives on both paths.
#[tokio::test]
async fn every_quoted_too_long_refusal_is_recognised() {
    let ollama = "the prompt is longer than the context length currently available to the \
                  model; shorten the prompt, adjust the context length in settings, or use a \
                  model with a longer context length";
    let vllm = "This model's maximum context length is 4096 tokens. However, your prompt \
                contains at least 4097 input tokens, which exceeds this limit even without any \
                output tokens. Please reduce the length of the input prompt.";
    let too_long = Err(LlmError::InvalidResponse(delu_ai::PROMPT_TOO_LONG.into()));
    let body = serde_json::json!({ "error": ollama }).to_string();
    let fake = start(move |_: &Seen| Resp::Json(400, "application/json", body.clone())).await;
    let c = client(ProviderKind::Ollama, Some(fake.root.clone()), "m");
    assert_eq!(
        c.complete(shaped(ProviderKind::Ollama, "m")).await,
        too_long
    );
    let streamed = c
        .complete_stream(shaped(ProviderKind::Ollama, "m"), &mut |_e: StreamEvent| {})
        .await;
    assert_eq!(streamed, too_long);
    fake.stop();

    let body =
        serde_json::json!({"error": {"message": vllm, "type": "BadRequestError", "code": 400}})
            .to_string();
    let fake = start(move |_: &Seen| Resp::Json(400, "application/json", body.clone())).await;
    let (c, kind) = hurried(&fake, 20_000, 20_000);
    assert_eq!(c.complete(shaped(kind, "m")).await, too_long);
    fake.stop();
}

/// F11: a server answering 503 "Loading model" (the quoted llama.cpp
/// loading refusal) is waited for within the call's existing limit
/// instead of failing the read at once.
#[tokio::test]
async fn loading_503_is_waited_out_on_the_complete_path() {
    use std::sync::atomic::AtomicUsize;
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_calls = Arc::clone(&calls);
    let fake = start(move |req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions")
            && seen_calls.fetch_add(1, Ordering::SeqCst) == 0
        {
            Resp::Json(
                503,
                "application/json",
                r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Json(200, "application/json", openai_reply("{}"))
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let reply = c
        .complete(shaped(kind, "m"))
        .await
        .expect("loading wait answers");
    assert_eq!(reply.text, "{}");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "one refusal, one answer");
    fake.stop();
}

/// F11: on the streaming path the wait is announced (`StreamEvent::
/// Loading`, for the header) before the retry that answers.
#[tokio::test]
async fn loading_503_is_announced_and_waited_out_on_the_stream_path() {
    use std::sync::atomic::AtomicUsize;
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_calls = Arc::clone(&calls);
    let fake = start(move |req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions")
            && seen_calls.fetch_add(1, Ordering::SeqCst) == 0
        {
            Resp::Json(
                503,
                "application/json",
                r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Sse(format!(
                "{}data: [DONE]\n\n",
                sse_chunk(serde_json::json!({"content": "{}"}), Some("stop"), None)
            ))
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let mut loading_seen = false;
    let reply = c
        .complete_stream(shaped(kind, "m"), &mut |e: StreamEvent| {
            if matches!(e, StreamEvent::Loading) {
                loading_seen = true;
            }
        })
        .await
        .expect("loading wait answers streamed");
    assert_eq!(reply.text, "{}");
    assert!(loading_seen, "the header was told the model is loading");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    fake.stop();
}

#[tokio::test]
async fn error_bodies_map_without_panic_or_retry_storm() {
    // One server keyed by the requested model name, so each call below
    // meets a different documented failure shape.
    let fake = start(|req: &Seen| {
        let model = ["busy", "badkey", "gone", "toolong"]
            .into_iter()
            .find(|m| req.body.contains(&format!("\"model\":\"{m}\"")));
        match model {
            Some("busy") => Resp::Json(
                503,
                "application/json",
                r#"{"error":{"message":"server overloaded"}}"#.to_owned(),
            ),
            Some("badkey") => Resp::Json(
                401,
                "application/json",
                r#"{"error":{"message":"invalid api key"}}"#.to_owned(),
            ),
            Some("gone") => Resp::Json(
                404,
                "application/json",
                r#"{"error":{"message":"model gone is not loaded or installed"}}"#.to_owned(),
            ),
            Some("toolong") => Resp::Json(
                400,
                "application/json",
                r#"{"error":{"message":"the request exceeds the available context size, try reducing the input length"}}"#
                    .to_owned(),
            ),
            _ => Resp::Json(200, "application/json", openai_reply("{}")),
        }
    })
    .await;

    let run = |model: &'static str| {
        let kind = ProviderKind::OpenAiCompatible {
            base_url: format!("{}/v1", fake.root),
        };
        let c = client(kind.clone(), None, model);
        let kind2 = kind.clone();
        async move { c.complete(shaped(kind2, model)).await }
    };
    assert_eq!(
        run("busy").await,
        Err(LlmError::Unavailable { status: 503 }),
        "queue-full busy is unavailable, retryable"
    );
    assert_eq!(run("badkey").await, Err(LlmError::KeyRefused));
    assert_eq!(
        run("gone").await,
        Err(LlmError::ModelGone {
            model: "gone".into(),
            provider: "the provider".into(),
        }),
        "a named missing model is a gone model here too (main's rule), never a panic"
    );
    assert_eq!(
        run("toolong").await,
        Err(LlmError::InvalidResponse(delu_ai::PROMPT_TOO_LONG.into())),
        "a local too-long refusal maps to the shared marker the reader settles on"
    );
    assert_eq!(fake.seen().len(), 4, "one request each: no retry storm");
    fake.stop();
}

#[tokio::test]
async fn usage_missing_is_zero_not_an_error() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Json(
                200,
                "application/json",
                r#"{"id":"x","object":"chat.completion","model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"{}"},"finish_reason":"stop"}]}"#
                    .to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let reply = c
        .complete(shaped(kind, "m"))
        .await
        .expect("answers without usage");
    assert_eq!(reply.usage, delu_ai::Usage::default());
    fake.stop();
}

#[tokio::test]
async fn broken_stream_mid_answer_is_an_error_not_a_partial_reply() {
    // One content chunk, then the socket drops without the finish
    // chunk: the call must fail, never fold the partial text in as a
    // finished reply.
    let partial = {
        let chunk = sse_chunk(
            serde_json::json!({"content": "{\"annotations\":["}),
            None,
            None,
        );
        let framed = format!("{:x}\r\n{}\r\n", chunk.len(), chunk);
        framed
    };
    let fake = start(move |_req: &Seen| Resp::BrokenSse(partial.clone())).await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let outcome = c
        .complete_stream(shaped(kind, "m"), &mut |_e: StreamEvent| {})
        .await;
    assert!(
        outcome.is_err(),
        "a cut stream must not read as complete: {outcome:?}"
    );
    fake.stop();
}

#[tokio::test]
async fn probe_of_a_server_that_never_answers_times_out_short() {
    let fake = start(|_req: &Seen| Resp::Hold).await;
    let outcome = tokio::time::timeout(
        Duration::from_secs(10),
        probe(&fake.root, LocalServerKind::Custom, 300),
    )
    .await
    .expect("probe timeout bounds the wait");
    assert!(outcome.is_err(), "stalled probe fails: {outcome:?}");
    fake.stop();
}

#[tokio::test]
async fn dropping_the_call_closes_the_server_connection() {
    use futures::FutureExt as _;
    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    let fake = start(move |_req: &Seen| Resp::HoldUntilClosed(Arc::clone(&flag))).await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let mut call = Box::pin(c.complete(shaped(kind, "m")));
    // Poll once so the offloaded task starts, let the request reach
    // the server, then stop: dropping the future aborts the task and
    // the socket must close, so the server stops work instead of
    // finishing a reply nobody reads (the next request must not wait
    // behind this one).
    assert!(call.as_mut().now_or_never().is_none(), "call is pending");
    // Bounded polls (500 × 20 ms ≈ 10 s) instead of a wall-clock deadline.
    for _ in 0..500 {
        if !fake.seen().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!fake.seen().is_empty(), "request never reached the server");
    drop(call);
    for _ in 0..500 {
        if closed.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        closed.load(Ordering::SeqCst),
        "server socket stayed open after the call was dropped"
    );
    fake.stop();
}

#[tokio::test]
async fn a_redirect_from_a_local_server_is_never_followed() {
    let third = TcpListener::bind("127.0.0.1:0").await.expect("bind third");
    let third_addr = third.local_addr().expect("third addr");
    let mut third = tokio::spawn(async move {
        let _ = third.accept().await;
    });

    let target = format!("http://{third_addr}/steal");
    let fake = start(move |_req: &Seen| Resp::Redirect(307, target.clone())).await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let outcome = c.complete(shaped(kind, "m")).await;
    assert!(
        outcome.is_err(),
        "redirect surfaces as an error: {outcome:?}"
    );
    let reached = tokio::time::timeout(Duration::from_millis(300), &mut third).await;
    assert!(
        reached.is_err(),
        "the redirect target must never be contacted"
    );
    third.abort();
    fake.stop();
}

#[tokio::test]
async fn address_shapes_all_probe_the_same_server() {
    // Bare root, `/v1`, and `/v1/` spellings of one address must all
    // find the same OpenAI-compatible lists (the settings page already
    // normalizes typed input; the probe itself strips a trailing `/v1`).
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"m"}]}"#.to_owned(),
            )
        } else if req.first_line.starts_with("GET /api/v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"type":"llm","key":"m","loaded_instances":[{"id":"m","config":{"context_length":8192}}],"max_context_length":16384}]}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("GET /api/v0/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"m","type":"llm","state":"loaded","max_context_length":8192}]}"#
                    .to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    for root in [
        fake.root.clone(),
        format!("{}/v1", fake.root),
        format!("{}/v1/", fake.root),
    ] {
        let found = probe(&root, LocalServerKind::LmStudio, 2_000)
            .await
            .unwrap_or_else(|e| panic!("{root} probes: {e}"));
        assert_eq!(found.models[0].id, "m", "{root}");
        assert_eq!(found.models[0].context_length, Some(8192), "{root}");
    }
    fake.stop();
}

/// F7: a bare typed address is tried as it is (Docker Model Runner's
/// Ollama surface lives at its root), and the root that answered is
/// the root reported for saving and calling.
#[tokio::test]
async fn bare_root_answers_on_its_ollama_surface() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"name":"ai/smollm2","size":100}]}"#.to_owned(),
            )
        } else if req.first_line.starts_with("POST /api/chat") {
            Resp::Json(
                200,
                "application/json",
                r#"{"model":"ai/smollm2","message":{"role":"assistant","content":"{}"},"done":true,"done_reason":"stop"}"#
                    .to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("bare root found on its root surface");
    assert_eq!(found.kind, LocalServerKind::Ollama);
    assert_eq!(found.root, fake.root, "the root that answered is reported");
    assert_eq!(found.models[0].id, "ai/smollm2");
    fake.stop();
}

/// F7: an `/engines/v1` surface (Docker Model Runner's `OpenAI` shapes)
/// is found from the bare address too, and the reported root is the
/// engines root that answered, so calls go there.
#[tokio::test]
async fn engines_prefix_is_found_from_the_bare_address() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /engines/v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"ai/smollm2","object":"model"}]}"#.to_owned(),
            )
        } else if req
            .first_line
            .starts_with("POST /engines/v1/chat/completions")
        {
            Resp::Json(200, "application/json", openai_reply("{}"))
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("engines surface found from the bare address");
    assert_eq!(found.kind, LocalServerKind::Custom);
    assert_eq!(
        found.root,
        format!("{}/engines/v1", fake.root),
        "the engines root that answered is reported"
    );

    let kind = ProviderKind::OpenAiCompatible {
        base_url: found.root.clone(),
    };
    let c = client(kind.clone(), None, "ai/smollm2");
    let reply = c
        .complete(shaped(kind, "ai/smollm2"))
        .await
        .expect("engines chat answers");
    assert_eq!(reply.text, "{}");
    assert!(
        fake.seen().iter().any(|s| s
            .first_line
            .starts_with("POST /engines/v1/chat/completions")),
        "called under the engines prefix"
    );
    fake.stop();
}

#[tokio::test]
async fn a_server_that_stops_between_probe_and_call_fails_plainly() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"m"}]}"#.to_owned(),
            )
        } else {
            Resp::Json(200, "application/json", openai_reply("{}"))
        }
    })
    .await;
    let root = fake.root.clone();
    let http = FetchHttp::no_proxy();
    probe_local_server(&http, &root, LocalServerKind::LmStudio, None, 2_000)
        .await
        .expect("found while up");

    fake.stop();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{root}/v1"),
    };
    let c = client(kind.clone(), None, "m");
    let outcome = tokio::time::timeout(Duration::from_secs(15), c.complete(shaped(kind, "m")))
        .await
        .expect("the stopped server fails inside the guard, never hangs");
    assert!(
        outcome.is_err(),
        "call to a stopped server errors: {outcome:?}"
    );
}

// ----------------------------------------------------- findings F1-F6, in order

/// F1: a llama.cpp-style server reports its window at `/props`
/// (`default_generation_settings.n_ctx`, the quoted real field; there
/// is no `default_context_size`). The probe asks without loading
/// anything (`autoload=false`, asserted on the wire: router mode loads
/// the model otherwise) and the fake answers the complete quoted
/// `/props` shape.
#[tokio::test]
async fn llama_profile_reports_context_length_from_props() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /props") {
            Resp::Json(
                200,
                "application/json",
                r#"{"default_generation_settings":{"id":0,"id_task":-1,"n_ctx":8192,"speculative":false,"is_processing":false,"params":{"n_predict":-1}},"total_slots":4,"modalities":{"vision":false},"chat_template_caps":{},"is_sleeping":false}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"m.gguf"}]}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;
    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("found");
    assert_eq!(found.models[0].context_length, Some(8192));
    assert!(
        fake.seen()
            .iter()
            .any(|s| s.first_line.contains("/props") && s.first_line.contains("autoload=false")),
        "props asked without loading: {:?}",
        fake.seen()
    );
    fake.stop();
}

/// F2: the server says what each model is (LM Studio REST `type`, here
/// the v1 list's `llm`/`embedding`); known non-chat models are marked
/// and `retain_chat_models` never offers them, while the full probe answer
/// still lists everything the server holds.
#[tokio::test]
async fn lmstudio_profile_offers_only_chat_models() {
    let fake = start(|req: &Seen| match req.first_line.as_str() {
        l if l.starts_with("GET /v1/models") => Resp::Json(
            200,
            "application/json",
            r#"{"data":[{"id":"chat-7b"},{"id":"text-embedding-nomic"}]}"#.to_owned(),
        ),
        l if l.starts_with("GET /api/v1/models") => Resp::Json(
            200,
            "application/json",
            r#"{"models":[{"type":"llm","key":"chat-7b","loaded_instances":[{"id":"chat-7b","config":{"context_length":8192}}],"max_context_length":32768},{"type":"embedding","key":"text-embedding-nomic","loaded_instances":[],"max_context_length":2048}]}"#
                .to_owned(),
        ),
        _ => Resp::Json(404, "application/json", "{}".to_owned()),
    })
    .await;
    let found = probe(&fake.root, LocalServerKind::LmStudio, 2_000)
        .await
        .expect("found");
    assert_eq!(found.models.len(), 2, "the probe still lists everything");
    assert_eq!(found.models[0].chat, Some(true));
    assert_eq!(found.models[1].chat, Some(false));
    let mut offered = found.models;
    delu_llm::retain_chat_models(&mut offered);
    let ids: Vec<&str> = offered.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        ["chat-7b"],
        "embedding model is not offered as a chat choice"
    );
    fake.stop();
}

/// F4: a schema refusal worded without `response_format`/`json_schema`
/// (here a bare `format` refusal, the Ollama-native field name) takes
/// the schema-less retry for local servers, and the refusal is
/// remembered for this server and model only: a sibling model on the
/// same server is still offered the schema.
#[tokio::test]
async fn schema_refusal_in_other_words_still_retries() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("POST /v1/chat/completions")
            && req.body.contains("response_format")
        {
            Resp::Json(
                400,
                "application/json",
                r#"{"error":{"message":"format is not supported by this server"}}"#.to_owned(),
            )
        } else if req.first_line.starts_with("POST /v1/chat/completions") {
            Resp::Json(200, "application/json", openai_reply("{}"))
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;
    let kind = ProviderKind::OpenAiCompatible {
        base_url: format!("{}/v1", fake.root),
    };
    let c = client(kind.clone(), None, "m");
    let reply = c
        .complete(shaped(kind.clone(), "m"))
        .await
        .expect("schema-less retry answers");
    assert_eq!(reply.text, "{}");
    // Remembered for this model: the next call goes straight without it.
    let again = c
        .complete(shaped(kind.clone(), "m"))
        .await
        .expect("remembered call answers");
    assert_eq!(again.text, "{}");
    // A sibling model on the same server is still offered the schema
    // (and refused, and retried) on its own first call.
    let sibling = c
        .complete(shaped(kind.clone(), "sibling"))
        .await
        .expect("sibling retry answers");
    assert_eq!(sibling.text, "{}");

    let chats: Vec<String> = fake
        .seen()
        .into_iter()
        .map(|s| s.body)
        .filter(|b| b.contains("\"messages\""))
        .collect();
    assert_eq!(
        chats.len(),
        5,
        "refused, retry, remembered, sibling refused, sibling retry"
    );
    assert!(
        chats[0].contains("response_format"),
        "first offered it: {}",
        chats[0]
    );
    assert!(!chats[1].contains("response_format"), "retry without it");
    assert!(
        !chats[2].contains("response_format"),
        "remembered for model m"
    );
    assert!(
        chats[3].contains("response_format"),
        "sibling model offered it again: {}",
        chats[3]
    );
    assert!(
        !chats[4].contains("response_format"),
        "sibling retry without it"
    );
    fake.stop();
}

/// F5: thinking text that itself holds braces used to break the
/// outermost-span extraction (one thinking model could make every read
/// unreadable). Local extraction cuts the span first; the plain
/// extractor is unchanged for cloud replies.
#[test]
fn think_text_with_braces_still_extracts_the_reply() {
    let raw = "<think>consider {a} and {b} here</think>{\"annotations\":[]}";
    let value =
        delu_ai::extract_json_local(raw).expect("reply object extracted past the think block");
    assert_eq!(value["annotations"], serde_json::json!([]));
    // Cloud path unchanged: the braces still defeat the plain extractor.
    assert!(
        delu_ai::extract_json(raw).is_err()
            || delu_ai::extract_json(raw).expect("x")["annotations"].is_null()
    );
}

/// F6: Ollama on a non-default port, typed as another address, is
/// recognised by its native tags shape and reported as Ollama — so it
/// is called on the native wire, the only one that sizes its context
/// (the `/v1` surface would truncate silently at the 4096 default).
#[tokio::test]
async fn custom_address_to_ollama_still_sizes_the_context() {
    let fake = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"name":"m","size":1234}]}"#.to_owned(),
            )
        } else if req.first_line.starts_with("POST /api/show") {
            Resp::Json(200, "application/json", r#"{"capabilities":["completion"]}"#.to_owned())
        } else if req.first_line.starts_with("POST /api/chat") {
            Resp::Json(
                200,
                "application/json",
                r#"{"model":"m","message":{"role":"assistant","content":"{}"},"done":true,"done_reason":"stop","prompt_eval_count":3,"eval_count":1}"#
                    .to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let found = probe(&fake.root, LocalServerKind::Custom, 2_000)
        .await
        .expect("Ollama-shaped custom root found");
    assert_eq!(
        found.kind,
        LocalServerKind::Ollama,
        "native tags shape means Ollama, whatever the port"
    );

    let c = client(ProviderKind::Ollama, Some(fake.root.clone()), "m");
    let reply = c
        .complete(shaped(ProviderKind::Ollama, "m"))
        .await
        .expect("native chat answers");
    assert_eq!(reply.text, "{}");
    let chats: Vec<String> = fake
        .seen()
        .into_iter()
        .filter(|s| s.first_line.starts_with("POST /api/chat"))
        .map(|s| s.body)
        .collect();
    assert_eq!(chats.len(), 1, "called on the native wire");
    assert!(
        chats[0].contains("\"num_ctx\""),
        "context sized: {}",
        chats[0]
    );
    fake.stop();
}

/// A server that only lists its models, with the card shape given.
async fn listing(card: &'static str) -> Fake {
    start(move |req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                format!(r#"{{"object":"list","data":[{card}]}}"#),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await
}

/// H1: the others the branch knows are found the way Ollama and LM Studio are, several
/// at once, each named by what its own list says (quoted shapes), at the address that
/// answered.
#[tokio::test]
async fn every_known_server_is_found_and_named_when_several_run() {
    let cases = [
        (
            listing(r#"{"id":"v","object":"model","created":1,"owned_by":"vllm","max_model_len":4096}"#)
                .await,
            LocalServerKind::Vllm,
        ),
        (
            listing(r#"{"id":"k","object":"model","created":1,"owned_by":"koboldcpp","root":"koboldcpp"}"#)
                .await,
            LocalServerKind::KoboldCpp,
        ),
        (
            listing(r#"{"id":"g","object":"model","created":0,"owned_by":"humanity"}"#).await,
            LocalServerKind::Gpt4All,
        ),
        // text-generation-webui signs "user"; LocalAI signs nothing. Neither names itself.
        (
            listing(r#"{"id":"t","object":"model","created":0,"owned_by":"user"}"#).await,
            LocalServerKind::Custom,
        ),
        (
            listing(r#"{"id":"l","object":"model"}"#).await,
            LocalServerKind::Custom,
        ),
    ];
    // What may hold a busy port and is not a model server: a bare reply, and a
    // refusal (macOS answers port 5000 itself with 403).
    let bare = start(|_: &Seen| {
        Resp::Json(
            200,
            "application/json",
            r#"{"data":[{"id":"x"}]}"#.to_owned(),
        )
    })
    .await;
    let refusing = start(|_: &Seen| Resp::Json(403, "text/plain", String::new())).await;

    let mut roots: Vec<(String, LocalServerKind)> = cases
        .iter()
        .map(|(fake, kind)| (fake.root.clone(), *kind))
        .collect();
    roots.push((bare.root.clone(), LocalServerKind::Custom));
    roots.push((refusing.root.clone(), LocalServerKind::Custom));
    let found = delu_llm::discover_local_servers(&FetchHttp::no_proxy(), &roots, 5_000).await;
    let got: Vec<(&str, LocalServerKind)> =
        found.iter().map(|f| (f.root.as_str(), f.kind)).collect();
    let want: Vec<(&str, LocalServerKind)> = cases
        .iter()
        .map(|(fake, kind)| (fake.root.as_str(), *kind))
        .collect();
    assert_eq!(got, want);
    assert_eq!(found[0].models[0].context_length, Some(4096), "vLLM's card");
    for (fake, _) in cases {
        fake.stop();
    }
    bare.stop();
    refusing.stop();
}

/// Anything can listen on a well-known port: an app is named there only by its own answer.
#[tokio::test]
async fn a_well_known_port_names_its_app_only_by_its_answer() {
    let only_openai = |_: &str| async {
        start(|req: &Seen| {
            if req.first_line.starts_with("GET /v1/models") {
                Resp::Json(
                    200,
                    "application/json",
                    r#"{"object":"list","data":[{"id":"x","object":"model"}]}"#.to_owned(),
                )
            } else {
                Resp::Json(404, "text/plain", String::new())
            }
        })
        .await
    };
    let proxy_on_ollama = only_openai("ollama").await;
    let proxy_on_lm_studio = only_openai("lm studio").await;
    let lm_studio = start(|req: &Seen| {
        let body = if req.first_line.starts_with("GET /v1/models") {
            r#"{"object":"list","data":[{"id":"x","object":"model"}]}"#
        } else if req.first_line.starts_with("GET /api/v0/models") {
            r#"{"object":"list","data":[{"id":"x","type":"llm"}]}"#
        } else {
            return Resp::Json(404, "text/plain", String::new());
        };
        Resp::Json(200, "application/json", body.to_owned())
    })
    .await;
    let roots = vec![
        (proxy_on_ollama.root.clone(), LocalServerKind::Ollama),
        (proxy_on_lm_studio.root.clone(), LocalServerKind::LmStudio),
        (lm_studio.root.clone(), LocalServerKind::LmStudio),
    ];
    let found = delu_llm::discover_local_servers(&FetchHttp::no_proxy(), &roots, 5_000).await;
    let kinds: Vec<LocalServerKind> = found.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            LocalServerKind::Custom,
            LocalServerKind::Custom,
            LocalServerKind::LmStudio
        ]
    );
    proxy_on_ollama.stop();
    proxy_on_lm_studio.stop();
    lm_studio.stop();
}

/// An embedding model whose `/api/show` never answers is still not offered.
#[tokio::test]
async fn an_embedder_that_misses_the_deadline_is_not_offered() {
    let slow = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[
                    {"name":"qwen3:4b","details":{"family":"qwen3"}},
                    {"name":"all-minilm","details":{"family":"bert"}},
                    {"name":"nomic","details":{"family":"nomic-bert"}},
                    {"name":"qwen3-Embedding:0.6b","details":{"family":"qwen3"}}]}"#
                    .to_owned(),
            )
        } else {
            Resp::Hold
        }
    })
    .await;
    let http = FetchHttp::no_proxy();
    let mut found = probe_local_server(&http, &slow.root, LocalServerKind::Ollama, None, 500)
        .await
        .unwrap();
    delu_llm::retain_chat_models(&mut found.models);
    let ids: Vec<&str> = found.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["qwen3:4b"]);
    slow.stop();
}

/// H8: one limit for the whole look, however many models a server lists and however
/// slowly it answers about each, and beside a server that never answers at all.
#[tokio::test]
async fn the_look_has_one_deadline_for_everything() {
    let names: Vec<String> = (0..40).map(|i| format!(r#"{{"name":"m{i}"}}"#)).collect();
    let tags = format!(r#"{{"models":[{}]}}"#, names.join(","));
    let slow = start(move |req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(200, "application/json", tags.clone())
        } else {
            Resp::Hold
        }
    })
    .await;
    let silent = start(|_: &Seen| Resp::Hold).await;
    let roots = vec![
        (slow.root.clone(), LocalServerKind::Ollama),
        (silent.root.clone(), LocalServerKind::LmStudio),
    ];
    let http = FetchHttp::no_proxy();
    let found = tokio::time::timeout(
        Duration::from_millis(2_500),
        delu_llm::discover_local_servers(&http, &roots, 800),
    )
    .await
    .expect("one deadline, not one per request");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].models.len(), 40);
    assert!(
        found[0].models.iter().all(|m| m.chat.is_none()),
        "unanswered stays unknown"
    );
    slow.stop();
    silent.stop();
}

/// F3: discovery returns every server that answers, at injected roots
/// (the well-known ports may be the owner's own servers, untouchable
/// here): Ollama and LM Studio side by side, llama.cpp identified by
/// its own shape, and a stranger on a llama port left alone.
#[tokio::test]
async fn discovery_reports_every_server_that_answers() {
    let ollama = start(|req: &Seen| {
        if req.first_line.starts_with("GET /api/tags") {
            Resp::Json(
                200,
                "application/json",
                r#"{"models":[{"name":"llama3.1:8b","size":4661222400}]}"#.to_owned(),
            )
        } else if req.first_line.starts_with("POST /api/show") {
            Resp::Json(
                200,
                "application/json",
                r#"{"capabilities":["completion"]}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;
    let lm = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models")
            || req.first_line.starts_with("GET /api/v0/models")
        {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"qwen2.5-7b"}]}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;
    let llama = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"object":"list","data":[{"id":"m.gguf","object":"model","owned_by":"llamacpp","architecture":{"input_modalities":["text"],"output_modalities":["text"]},"meta":{"n_ctx_train":131072}}]}"#
                    .to_owned(),
            )
        } else if req.first_line.starts_with("GET /props") {
            Resp::Json(
                200,
                "application/json",
                r#"{"default_generation_settings":{"n_ctx":8192},"total_slots":4}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;
    // A stranger on a llama port: OpenAI-shaped list, no llama.cpp
    // ownership, no /props shape. Discovery must leave it alone.
    let stranger = start(|req: &Seen| {
        if req.first_line.starts_with("GET /v1/models") {
            Resp::Json(
                200,
                "application/json",
                r#"{"data":[{"id":"not-llama"}]}"#.to_owned(),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await;

    let roots = vec![
        (ollama.root.clone(), LocalServerKind::Ollama),
        (lm.root.clone(), LocalServerKind::LmStudio),
        (llama.root.clone(), LocalServerKind::LlamaCpp),
        (stranger.root.clone(), LocalServerKind::LlamaCpp),
    ];
    let http = FetchHttp::no_proxy();
    let found = delu_llm::discover_local_servers(&http, &roots, 2_000).await;
    let kinds: Vec<LocalServerKind> = found.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            LocalServerKind::Ollama,
            LocalServerKind::LmStudio,
            LocalServerKind::LlamaCpp
        ],
        "every answering server, in root order; the stranger is excluded"
    );
    let llama_found = &found[2];
    assert_eq!(llama_found.models[0].id, "m.gguf");
    assert_eq!(llama_found.models[0].context_length, Some(8192));
    assert!(
        llama
            .seen()
            .iter()
            .all(|s| !s.first_line.contains("autoload=true")),
        "identification never autoloads a model"
    );

    ollama.stop();
    lm.stop();
    llama.stop();
    stranger.stop();
}

// ---------------------------------------------------------------- online models

/// An Ollama that serves models running on ollama.com through this computer, as its own
/// list marks them (`remote_host`, `remote_model` in `server/model_list.go`).
async fn ollama_with_online_models(local: bool) -> Fake {
    start(move |req: &Seen| {
        let online = r#"{"name":"mine:latest","size":384,"remote_model":"gpt-oss:120b","remote_host":"https://ollama.com:443"},{"name":"kimi-k2.5:cloud","size":0}"#;
        if req.first_line.starts_with("GET /api/tags") {
            let mine = if local {
                r#"{"name":"qwen3:4b","size":2500000000},"#
            } else {
                ""
            };
            Resp::Json(200, "application/json", format!(r#"{{"models":[{mine}{online}]}}"#))
        } else if req.first_line.starts_with("POST /api/show") {
            let remote = if req.body.contains("mine:latest") {
                r#","remote_model":"gpt-oss:120b","remote_host":"https://ollama.com:443""#
            } else {
                ""
            };
            Resp::Json(
                200,
                "application/json",
                format!(r#"{{"capabilities":["completion"]{remote}}}"#),
            )
        } else {
            Resp::Json(404, "application/json", "{}".to_owned())
        }
    })
    .await
}

#[tokio::test]
async fn models_that_run_online_are_never_listed_as_models_of_this_computer() {
    for local in [true, false] {
        let fake = ollama_with_online_models(local).await;
        let found = probe(&fake.root, LocalServerKind::Ollama, 2_000)
            .await
            .expect("found");
        let ids: Vec<&str> = found.models.iter().map(|m| m.id.as_str()).collect();
        let want: &[&str] = if local { &["qwen3:4b"] } else { &[] };
        assert_eq!(ids, want, "local model present: {local}");
        fake.stop();
    }
}

#[tokio::test]
async fn a_send_to_a_model_that_runs_online_is_refused_with_nothing_sent() {
    // Marked by the server (a name that says nothing), and named as a cloud model.
    for model in ["mine:latest", "kimi-k2.5:cloud"] {
        let fake = ollama_with_online_models(true).await;
        let c = client(ProviderKind::Ollama, Some(fake.root.clone()), model);
        c.complete(shaped(ProviderKind::Ollama, model))
            .await
            .expect_err("refused");
        let mut sink = |_: StreamEvent| {};
        c.complete_stream(shaped(ProviderKind::Ollama, model), &mut sink)
            .await
            .expect_err("refused when streamed too");
        assert!(
            fake.seen()
                .iter()
                .all(|s| !s.first_line.starts_with("POST /api/chat") && !s.body.contains("rules")),
            "{model}: no prompt left for the server: {:?}",
            fake.seen()
        );
        fake.stop();
    }
}
