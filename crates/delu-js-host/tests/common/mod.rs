//! A tiny local HTTP/1.1 server that imitates the Anthropic and OpenAI wire formats.
#![allow(
    dead_code,
    clippy::disallowed_methods,
    clippy::doc_markdown,
    clippy::pedantic
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

/// One request the server saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub struct MockServer {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl MockServer {
    /// Starts on an ephemeral 127.0.0.1 port. Runs until the process ends.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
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

    pub fn last(&self) -> Seen {
        self.seen
            .lock()
            .expect("lock")
            .last()
            .cloned()
            .expect("a request")
    }
}

fn handle(mut conn: TcpStream, seen: &Mutex<Vec<Seen>>) {
    let mut reader = BufReader::new(conn.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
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
    let wants_stream = body.contains("\"stream\":true");
    let is_object =
        body.contains("json_schema") || body.contains("output_config") || body.contains("\"json\"");
    seen.lock().expect("lock").push(Seen {
        path: path.clone(),
        headers: headers.clone(),
        body,
    });

    let key_ok = headers.iter().any(|(k, v)| {
        (k == "x-api-key" && v == "test-key") || (k == "authorization" && v == "Bearer test-key")
    });
    let (status, ctype, payload) = if !key_ok {
        (
            401,
            "application/json",
            r#"{"error":{"message":"bad key","type":"authentication_error"}}"#.to_string(),
        )
    } else if path.contains("rate") {
        (
            429,
            "application/json",
            r#"{"error":{"message":"slow down"}}"#.to_string(),
        )
    } else if path.ends_with("/responses") {
        responses(is_object)
    } else if path.ends_with("/messages") {
        anthropic(wants_stream, is_object)
    } else {
        openai(wants_stream, is_object)
    };
    let text = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = conn.write_all(text.as_bytes());
}

fn sse(events: &[(&str, &str)]) -> String {
    events
        .iter()
        .map(|(e, d)| format!("event: {e}\ndata: {d}\n\n"))
        .collect()
}

fn anthropic(stream: bool, object: bool) -> (u16, &'static str, String) {
    let text = if object {
        r#"{\"mood\":\"calm\",\"score\":3}"#
    } else {
        "Hello from Claude"
    };
    if stream {
        let d1 = r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello "}}"#;
        let d2 = r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"from Claude"}}"#;
        let body = sse(&[
            (
                "message_start",
                r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-test","content":[],"stop_reason":null,"usage":{"input_tokens":11,"output_tokens":1}}}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            ),
            ("content_block_delta", d1),
            ("content_block_delta", d2),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":0}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":7}}"#,
            ),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ]);
        return (200, "text/event-stream", body);
    }
    let body = format!(
        r#"{{"id":"msg_1","type":"message","role":"assistant","model":"claude-test","content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn","stop_sequence":null,"usage":{{"input_tokens":11,"output_tokens":7}}}}"#
    );
    (200, "application/json", body)
}

fn responses(object: bool) -> (u16, &'static str, String) {
    let text = if object {
        r#"{\"mood\":\"calm\",\"score\":3}"#
    } else {
        "Hello from GPT"
    };
    let body = format!(
        r#"{{"id":"resp_1","object":"response","created_at":1,"status":"completed","model":"gpt-test","output":[{{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{{"type":"output_text","text":"{text}","annotations":[]}}]}}],"usage":{{"input_tokens":50,"output_tokens":3,"total_tokens":53,"input_tokens_details":{{"cached_tokens":40}},"output_tokens_details":{{"reasoning_tokens":0}}}}}}"#
    );
    (200, "application/json", body)
}

fn openai(stream: bool, object: bool) -> (u16, &'static str, String) {
    let text = if object {
        r#"{\"mood\":\"calm\",\"score\":3}"#
    } else {
        "Hello from GPT"
    };
    if stream {
        let chunk = |c: &str, fin: &str| {
            format!(
                r#"{{"id":"c1","object":"chat.completion.chunk","created":1,"model":"gpt-test","choices":[{{"index":0,"delta":{c},"finish_reason":{fin}}}]}}"#
            )
        };
        let mut body = String::new();
        for d in [
            chunk(r#"{"role":"assistant","content":""}"#, "null"),
            chunk(r#"{"content":"Hello "}"#, "null"),
            chunk(r#"{"content":"from GPT"}"#, "null"),
            chunk("{}", r#""stop""#),
            r#"{"id":"c1","object":"chat.completion.chunk","created":1,"model":"gpt-test","choices":[],"usage":{"prompt_tokens":5,"completion_tokens":3,"total_tokens":8}}"#.to_string(),
        ] {
            body.push_str(&format!("data: {d}\n\n"));
        }
        body.push_str("data: [DONE]\n\n");
        return (200, "text/event-stream", body);
    }
    let body = format!(
        r#"{{"id":"c1","object":"chat.completion","created":1,"model":"gpt-test","choices":[{{"index":0,"message":{{"role":"assistant","content":"{text}"}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":5,"completion_tokens":3,"total_tokens":8}}}}"#
    );
    (200, "application/json", body)
}
