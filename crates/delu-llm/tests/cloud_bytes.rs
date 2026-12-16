//! What a cloud provider is sent, byte for byte: one automatic read, one Check me and one
//! reply on each, against the bodies main sent (`fixtures/cloud-requests.txt`). Work on
//! local models must not move them. Regenerate the file only for a change that means to
//! change what cloud providers receive: delete it and run this test once.
//!
//! The upstream is a fake on loopback that refuses every call; the keys are made up.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // a test
#![allow(
    clippy::disallowed_methods,
    reason = "a native test: the fake upstream has its own thread"
)]

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use delu_ai::{
    CompletionRequest, CompletionResponse, EnvState, LlmClient, LlmError, LlmFuture, ModelRef,
    ProviderConfig, ProviderKind, ReaderSettings, StreamSink,
};
use delu_core::{Author, Kind, NewAnnotation, Workspace};
use delu_llm::{BoxedClient, client_for};
use delu_ports::{
    FixedClock, MemorySecretStore, MemoryVault, SecretStore, SecretValue, SeqUlidGen, VaultPath,
};
use delu_reader::{BlockRef, ReaderSession};

struct Client(BoxedClient);

impl LlmClient for Client {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        self.0.complete(req)
    }

    fn complete_stream<'a>(
        &'a self,
        req: CompletionRequest,
        sink: &'a mut StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        self.0.complete_stream(req, sink)
    }
}

/// The request lines and bodies received.
type Seen = Arc<Mutex<Vec<String>>>;

/// A loopback upstream that keeps each request and answers 401.
fn upstream() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Seen::default();
    let kept = Arc::clone(&seen);
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { return };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = sock.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let len = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok())
                        .unwrap_or(0);
                    body.len() >= len
                });
                if whole || n == 0 {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&buf);
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let line = head.lines().next().unwrap_or_default();
                kept.lock().unwrap().push(format!("{line}\n{body}"));
            }
            let _ = sock.write_all(
                b"HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\n\
                  content-length: 2\r\nconnection: close\r\n\r\n{}",
            );
        }
    });
    (base, seen)
}

type Ws = Workspace<MemoryVault, FixedClock, SeqUlidGen>;

/// Twelve paragraphs, so a run has more to choose from than it takes, one of them long.
async fn note(session: &mut ReaderSession<Client>) -> (Ws, VaultPath) {
    let topics = ["parking", "buses", "zoning", "rents", "schools", "parks"];
    let mut text = String::from("# Parking\n");
    for i in 0..12 {
        let topic = topics[i % topics.len()];
        let _ = write!(
            text,
            "\nNobody has ever shown that {topic} could work any other way, and everyone agrees, so the debate about point {i} is settled for good.\n"
        );
    }
    let _ = write!(
        text,
        "\n{}\n",
        "Every city that tried it failed, which proves it cannot be done. ".repeat(60)
    );
    let vault = MemoryVault::new();
    vault.put("essay.md", &text).unwrap();
    let mut ws = Workspace::open(vault, FixedClock::new(0), SeqUlidGen::new())
        .await
        .unwrap();
    let path = VaultPath::new("essay.md").unwrap();
    session.open_note(&ws, &path).unwrap();
    let body = "Everyone always agrees that minimum parking mandates are essential for every growing city, and nobody has shown any harm.";
    ws.apply_block_edit(&path, 1, body).await.unwrap();
    for i in 1..=13 {
        session
            .block_edited(&ws, &path, &BlockRef::Index(i), 1_000 + i as u64)
            .unwrap();
        session
            .cursor_left_block(&path, &BlockRef::Index(i), 1_000 + i as u64)
            .unwrap();
    }
    (ws, path)
}

fn session(kind: &ProviderKind, model: &str, base: &str) -> ReaderSession<Client> {
    let mut config = ProviderConfig::new(kind.clone(), model);
    config.base_url = Some(base.to_owned());
    config.accepted_warning = true;
    let secrets = Arc::new(MemorySecretStore::new());
    futures::executor::block_on(secrets.set(
        &format!("provider/{}", delu_llm::credential_id(kind)),
        SecretValue::new("sk-test-not-a-key"),
    ))
    .unwrap();
    let client = client_for(&config, secrets, "delu-pad/test").unwrap();
    let model = ModelRef {
        provider: kind.clone(),
        model: model.to_owned(),
    };
    ReaderSession::new(Arc::new(Client(client)), model, ReaderSettings::default())
}

#[tokio::test]
async fn cloud_providers_are_sent_what_main_sent() {
    let env = EnvState {
        focused: true,
        on_battery: false,
        low_power: false,
    };
    let providers = [
        (ProviderKind::Anthropic, "claude-haiku-5-5"),
        (ProviderKind::OpenAi, "gpt-5-mini"),
        (ProviderKind::Google, "gemini-2.5-flash"),
        (ProviderKind::OpenRouter, "anthropic/claude-haiku-5-5"),
        (ProviderKind::OpenCodeGo, "glm-5.2"),
        (ProviderKind::OpenCode, "glm-5.2"),
        (ProviderKind::VercelAiGateway, "anthropic/claude-haiku-5-5"),
    ];
    let mut got = String::new();
    for (kind, model) in providers {
        for op in ["read", "check me", "reply"] {
            let (base, seen) = upstream();
            let mut reader = session(&kind, model, &base);
            let (mut ws, path) = note(&mut reader).await;
            match op {
                "read" => {
                    let mut runs = reader.tick(&ws, 600_000, env);
                    assert_eq!(runs.len(), 1, "{kind}: one automatic read");
                    let _ = reader.run(&mut ws, runs.remove(0), 600_000).await;
                }
                "check me" => {
                    let all: Vec<BlockRef> = (0..=13).map(BlockRef::Index).collect();
                    let run = reader.check_me(&ws, &path, &all, 600_000);
                    let _ = reader.run(&mut ws, run.unwrap(), 600_000).await;
                }
                _ => {
                    let ai = Author::Ai {
                        model: format!("{kind}/{model}"),
                    };
                    let card = ws
                        .add_annotation(&path, NewAnnotation::new(Kind::Fallacy, ai, 11, 25))
                        .await
                        .unwrap();
                    let _ = reader
                        .reply(&ws, &path, &card, "I meant most cities.", 600_000)
                        .await;
                }
            }
            let seen = seen.lock().unwrap();
            assert!(!seen.is_empty(), "{kind} {op}: nothing was sent");
            for request in seen.iter() {
                let _ = writeln!(got, "== {kind} {op}\n{request}");
            }
        }
    }
    let golden = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/cloud-requests.txt"
    );
    let Ok(want) = std::fs::read_to_string(golden) else {
        std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures")).unwrap();
        std::fs::write(golden, &got).unwrap();
        panic!("{golden} was missing and is now written: run again");
    };
    for (g, w) in got.split("\n== ").zip(want.split("\n== ")) {
        assert_eq!(g, w);
    }
    assert_eq!(got.len(), want.len());
}
