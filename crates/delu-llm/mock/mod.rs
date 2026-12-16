//! A local HTTP/1.1 server that imitates the provider wire formats, shared by the scenario tests and
//! the browser test.
//!
//! The first path segment names the scenario: `http://127.0.0.1:PORT/<scenario>/...`. Each request
//! is recorded. `test-key` is the only accepted key (`x-api-key` or `Authorization: Bearer`).
#![allow(dead_code, clippy::disallowed_methods, clippy::pedantic)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

pub use crate::scenarios::Seen;

pub struct MockServer {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl MockServer {
    pub fn start() -> Self {
        Self::start_on(0)
    }

    pub fn start_on(port: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let s = Arc::clone(&s);
                thread::spawn(move || handle(conn, &s));
            }
        });
        Self { base, seen }
    }

    /// The base URL of one scenario.
    pub fn url(&self, scenario: &str) -> String {
        format!("{}/{scenario}", self.base)
    }

    /// The last request of a scenario.
    pub fn last(&self, scenario: &str) -> Option<Seen> {
        let prefix = format!("/{scenario}/");
        self.seen
            .lock()
            .expect("lock")
            .iter()
            .rev()
            .find(|s| s.path.starts_with(&prefix))
            .cloned()
    }
}

fn handle(mut conn: TcpStream, seen: &Mutex<Vec<Seen>>) {
    let mut reader = BufReader::new(conn.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let method = line.split_whitespace().next().unwrap_or("").to_string();
    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut headers = Vec::new();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.trim().split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let mut body = vec![0u8; len];
    let _ = reader.read_exact(&mut body);
    let body = String::from_utf8_lossy(&body).to_string();
    // The browser test reads back what a scenario sent: `GET /__seen/<scenario>`.
    if let Some(name) = path.strip_prefix("/__seen/") {
        let prefix = format!("/{name}/");
        let last = seen
            .lock()
            .expect("lock")
            .iter()
            .rev()
            .find(|s| s.path.starts_with(&prefix))
            .cloned();
        let body = match last {
            Some(s) => serde_json::json!({"path": s.path, "headers": s.headers, "body": s.body})
                .to_string(),
            None => "null".to_owned(),
        };
        let head = format!(
            "HTTP/1.1 200 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\naccess-control-allow-origin: *\r\n\r\n",
            body.len()
        );
        let _ = conn.write_all(head.as_bytes());
        let _ = conn.write_all(body.as_bytes());
        return;
    }
    seen.lock().expect("lock").push(Seen {
        path: path.clone(),
        headers: headers.clone(),
        body: body.clone(),
    });
    // Browser pages: answer the CORS preflight and allow every origin (like the real providers).
    let r = if method == "OPTIONS" {
        Reply {
            status: 204,
            ctype: "text/plain",
            body: String::new(),
            extra: vec![],
        }
    } else {
        respond(&path, &headers, &body)
    };
    let mut head = format!(
        "HTTP/1.1 {} X\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n",
        r.status,
        r.ctype,
        r.body.len()
    );
    head.push_str("access-control-allow-origin: *\r\naccess-control-allow-headers: *, authorization\r\naccess-control-allow-methods: POST, GET, OPTIONS\r\naccess-control-expose-headers: *\r\n");
    for (k, v) in &r.extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = conn.write_all(head.as_bytes());
    let _ = conn.write_all(r.body.as_bytes());
}

struct Reply {
    status: u16,
    ctype: &'static str,
    body: String,
    extra: Vec<(&'static str, &'static str)>,
}

fn json(status: u16, body: impl Into<String>) -> Reply {
    Reply {
        status,
        ctype: "application/json",
        body: body.into(),
        extra: vec![],
    }
}

fn respond(path: &str, headers: &[(String, String)], body: &str) -> Reply {
    let scenario = path.trim_start_matches('/').split('/').next().unwrap_or("");
    let key_ok = headers.iter().any(|(k, v)| {
        (k == "x-api-key" && v == "test-key") || (k == "authorization" && v == "Bearer test-key")
    });
    let anth = path.ends_with("/messages");
    let resp = path.ends_with("/responses");
    let native = path.ends_with("/api/chat");
    let err = |status: u16, kind: &str, msg: &str| {
        if anth {
            json(
                status,
                format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"{msg}"}}}}"#),
            )
        } else {
            json(
                status,
                format!(r#"{{"error":{{"message":"{msg}","type":"{kind}","code":"{kind}"}}}}"#),
            )
        }
    };
    if !key_ok && !scenario.contains("nokey") {
        return err(401, "authentication_error", "bad key");
    }
    // The fallback scenario's first call names the withdrawn free model; its retry does not.
    if scenario.ends_with("_fallback") && body.contains(delu_ai::GO_BUILTIN_KEY_MODEL) {
        return err(
            404,
            "model_not_found",
            &format!("model {} not found", delu_ai::GO_BUILTIN_KEY_MODEL),
        );
    }
    let schema = body.contains("json_schema");
    let stream = body.contains("\"stream\":true");
    let text = if schema {
        r#"{\"mood\":\"calm\",\"score\":3}"#
    } else {
        "Hello from the mock"
    };
    match scenario {
        s if s.ends_with("_401") => err(401, "authentication_error", "invalid x-api-key"),
        s if s.ends_with("_429q") => err(
            429,
            "insufficient_quota",
            "You exceeded your current quota, check your plan and billing",
        ),
        s if s.ends_with("_429") => {
            let mut r = err(429, "rate_limit_error", "slow down");
            r.extra = vec![("retry-after", "2")];
            r
        }
        s if s.ends_with("_503") => {
            let mut r = err(503, "overloaded_error", "overloaded");
            r.extra = vec![("retry-after-ms", "1500")];
            r
        }
        s if s.ends_with("_garbage") => json(200, "this is not json"),
        s if s.ends_with("_truncated") => {
            if anth {
                json(
                    200,
                    r#"{"id":"m","type":"message","role":"assistant","model":"x","content":[{"type":"text","text":"{\"mood\":"}],"stop_reason":"max_tokens","stop_sequence":null,"usage":{"input_tokens":5,"output_tokens":64}}"#,
                )
            } else if resp {
                json(
                    200,
                    r#"{"id":"r","object":"response","created_at":1,"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"model":"x","output":[{"type":"message","id":"m","role":"assistant","status":"incomplete","content":[{"type":"output_text","text":"{\"mood\":","annotations":[]}]}],"usage":{"input_tokens":5,"output_tokens":64,"total_tokens":69}}"#,
                )
            } else {
                json(
                    200,
                    r#"{"id":"c","object":"chat.completion","created":1,"model":"x","choices":[{"index":0,"message":{"role":"assistant","content":"{\"mood\":"},"finish_reason":"length"}],"usage":{"prompt_tokens":5,"completion_tokens":64,"total_tokens":69}}"#,
                )
            }
        }
        _ if anth => json(
            200,
            format!(
                r#"{{"id":"msg_1","type":"message","role":"assistant","model":"claude-test","content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn","stop_sequence":null,"usage":{{"input_tokens":12,"cache_read_input_tokens":4000,"cache_creation_input_tokens":300,"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":300}},"output_tokens":20}}}}"#
            ),
        ),
        _ if resp => {
            let full = format!(
                r#"{{"id":"resp_1","object":"response","created_at":1,"status":"completed","model":"gpt-test","output":[{{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{{"type":"output_text","text":"{text}","annotations":[]}}]}}],"usage":{{"input_tokens":5000,"output_tokens":20,"total_tokens":5020,"input_tokens_details":{{"cached_tokens":4000}},"output_tokens_details":{{"reasoning_tokens":5}}}}}}"#
            );
            if stream {
                let ev = |n: &str, d: String| format!("event: {n}\ndata: {d}\n\n");
                let inprog = full.replace(r#""status":"completed""#, r#""status":"in_progress""#);
                let mut b = String::new();
                b += &ev(
                    "response.created",
                    format!(
                        r#"{{"type":"response.created","sequence_number":0,"response":{inprog}}}"#
                    ),
                );
                b += &ev("response.output_item.added", r#"{"type":"response.output_item.added","sequence_number":1,"output_index":0,"item":{"type":"message","id":"msg_1","role":"assistant","status":"in_progress","content":[]}}"#.into());
                b += &ev("response.content_part.added", r#"{"type":"response.content_part.added","sequence_number":2,"item_id":"msg_1","output_index":0,"content_index":0,"part":{"type":"output_text","text":"","annotations":[]}}"#.into());
                b += &ev("response.output_text.delta", r#"{"type":"response.output_text.delta","sequence_number":3,"item_id":"msg_1","output_index":0,"content_index":0,"delta":"Hello from "}"#.into());
                b += &ev("response.output_text.delta", r#"{"type":"response.output_text.delta","sequence_number":4,"item_id":"msg_1","output_index":0,"content_index":0,"delta":"the mock"}"#.into());
                b += &ev("response.output_text.done", r#"{"type":"response.output_text.done","sequence_number":5,"item_id":"msg_1","output_index":0,"content_index":0,"text":"Hello from the mock"}"#.into());
                b += &ev("response.content_part.done", r#"{"type":"response.content_part.done","sequence_number":6,"item_id":"msg_1","output_index":0,"content_index":0,"part":{"type":"output_text","text":"Hello from the mock","annotations":[]}}"#.into());
                b += &ev("response.output_item.done", r#"{"type":"response.output_item.done","sequence_number":7,"output_index":0,"item":{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Hello from the mock","annotations":[]}]}}"#.into());
                b += &ev(
                    "response.completed",
                    format!(
                        r#"{{"type":"response.completed","sequence_number":8,"response":{full}}}"#
                    ),
                );
                Reply {
                    status: 200,
                    ctype: "text/event-stream",
                    body: b,
                    extra: vec![],
                }
            } else {
                json(200, full)
            }
        }
        _ if native => json(
            200,
            format!(
                r#"{{"model":"llama3","created_at":"2026-01-01T00:00:00Z","message":{{"role":"assistant","content":"{text}"}},"done":true,"done_reason":"stop","prompt_eval_count":5000,"eval_count":20}}"#
            ),
        ),
        _ => json(
            200,
            format!(
                r#"{{"id":"c1","object":"chat.completion","created":1,"model":"x","choices":[{{"index":0,"message":{{"role":"assistant","content":"{text}"}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":5000,"completion_tokens":20,"total_tokens":5020,"prompt_tokens_details":{{"cached_tokens":4000,"cache_write_tokens":300}},"completion_tokens_details":{{"reasoning_tokens":5}},"cost":0.0012}}}}"#
            ),
        ),
    }
}
