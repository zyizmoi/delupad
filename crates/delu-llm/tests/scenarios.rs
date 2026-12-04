//! The 32 provider scenarios against the rig client over one local mock server.
//!
//! Writes a matrix (`target/scenario-matrix.md`). Each check is one observable fact: a header or
//! body field the provider would see, or a field of the decoded answer.
#![allow(
    clippy::disallowed_methods,
    clippy::pedantic,
    clippy::type_complexity,
    missing_docs
)]

#[path = "../mock/mod.rs"]
mod mock;
#[path = "../scenarios/mod.rs"]
mod scenarios;

use std::fmt::Write as _;
use std::path::PathBuf;

use delu_ai::LlmClient;
use delu_llm::RigClient;
use mock::MockServer;
use scenarios::{Outcome, scenarios};

static DETAIL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

#[tokio::test(flavor = "multi_thread")]
async fn the_rig_client_over_the_mock() {
    let server = MockServer::start();
    let mut table: Vec<(String, &'static str, bool, Option<String>)> = vec![];
    for s in scenarios() {
        let auth = s.auth(&server.base);
        let result = RigClient::new(auth).complete(s.request()).await;
        let seen = server.last(&s.name);
        writeln!(
            DETAIL.lock().unwrap(),
            "== {}\nresult: {:?}\nseen: {}\n",
            s.name,
            result,
            seen.as_ref().map_or(String::from("-"), |x| format!(
                "{} {:?} {}",
                x.path, x.headers, x.body
            ))
        )
        .unwrap();
        let outcome = Outcome { result, seen };
        for (name, f) in &s.checks {
            let note = outcome.result.as_ref().err().map(|e| format!("{e:?}"));
            table.push((s.name.clone(), name, f(&outcome), note));
        }
    }
    let mut md = String::from("| scenario | check | rig |\n|---|---|---|\n");
    let mut failed = vec![];
    for (sname, check, ok, note) in &table {
        let m = if *ok { "pass" } else { "FAIL" };
        writeln!(md, "| {sname} | {check} | {m} |").unwrap();
        if !ok {
            failed.push(format!("{sname} | {check} | {note:?}"));
        }
    }
    writeln!(md, "\n{} checks, {} failed", table.len(), failed.len()).unwrap();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scenario-detail.txt"), &*DETAIL.lock().unwrap()).unwrap();
    std::fs::write(dir.join("scenario-matrix.md"), &md).unwrap();
    assert!(failed.is_empty(), "failed checks:\n{}", failed.join("\n"));
    assert_eq!(
        scenarios().len(),
        32,
        "the scenario count is part of the contract"
    );
}
