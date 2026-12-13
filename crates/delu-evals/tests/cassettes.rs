//! Cassette record and replay through the real binary and the library, with no network and no key.
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::process::Command;

use delu_ai::{MicroUsd, MockLlm, ModelRef, PriceTable, ProviderKind};
use delu_evals::{Budget, Dataset, RunConfig, find_secret_marker, run_budgeted};
// Only the live-spec tests use these (they need the provider table the `live` feature links).
#[cfg(feature = "live")]
use delu_evals::{Cassette, Recorder, Report, run};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/data")
}

fn dataset() -> Dataset {
    let read = |f: &str| std::fs::read_to_string(data_dir().join(f)).unwrap();
    Dataset::from_jsonl(&read("paragraphs.jsonl"), &read("labels.jsonl")).unwrap()
}

fn evals(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_delu-evals"))
        .args(args)
        .output()
        .unwrap()
}

/// Every `*.json` under `dir`. A folder that cannot be read fails the test instead of reading
/// as empty.
fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let rd = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for e in rd {
        let p = e
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .path();
        if p.is_dir() {
            out.extend(json_files(&p));
        } else if p.extension().is_some_and(|x| x == "json") {
            out.push(p);
        }
    }
    out
}

/// No cassette may name a credential header or look like a key. Also checks the folder the project
/// commits its recordings to (`evals/cassettes`), when there is one.
fn assert_no_secrets(dir: &Path) {
    let files = json_files(dir);
    assert!(
        !files.is_empty(),
        "{}: no cassettes to scan, so the check would pass vacuously",
        dir.display()
    );
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            find_secret_marker(&text),
            None,
            "{} looks like it holds a credential",
            path.display()
        );
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        // A decision cassette (jev-*) holds the request key and the reply body, never a header.
        let expected: &[&str] = if path
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with("jev-"))
        {
            &["body", "key", "status", "version"]
        } else {
            &["key", "model", "text", "usage", "version"]
        };
        assert_eq!(
            keys,
            expected,
            "{}: a cassette holds the reply and nothing else",
            path.display()
        );
    }
}

#[test]
fn committed_cassettes_hold_no_keys_or_headers() {
    assert_no_secrets(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/cassettes"));
}

#[test]
fn a_mock_run_records_and_replays_to_the_same_report() {
    let dir = tempfile::tempdir().unwrap();
    let cassettes = dir.path().join("c");
    let c = cassettes.to_str().unwrap();
    let (r1, r2) = (dir.path().join("r1.json"), dir.path().join("r2.json"));

    let rec = evals(&[
        "--client",
        "mock",
        "--record",
        c,
        "--out",
        r1.to_str().unwrap(),
    ]);
    assert!(
        rec.status.success(),
        "{}",
        String::from_utf8_lossy(&rec.stderr)
    );
    assert_eq!(json_files(&cassettes).len(), dataset().len());
    assert_no_secrets(&cassettes);

    let rep = evals(&[
        "--client",
        "mock",
        "--replay",
        c,
        "--out",
        r2.to_str().unwrap(),
    ]);
    assert!(
        rep.status.success(),
        "{}",
        String::from_utf8_lossy(&rep.stderr)
    );
    assert_eq!(
        rec.stdout, rep.stdout,
        "the replay prints the recording's table"
    );
    assert_eq!(
        std::fs::read_to_string(&r1).unwrap(),
        std::fs::read_to_string(&r2).unwrap()
    );
}

#[test]
fn a_replay_with_no_cassettes_or_the_wrong_ones_fails_loudly() {
    let dir = tempfile::tempdir().unwrap();
    let out = evals(&["--client", "mock", "--replay", dir.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no cassettes"));

    // A cassette for some other request: every paragraph misses and is counted as a call error.
    std::fs::write(
        dir.path().join("x.json"),
        r#"{"version":1,"key":"other","model":"m","text":"{}","usage":{"input":1,"cache_read":0,"cache_write":0,"cache_write_1h":0,"output":1,"reasoning":0,"reported_cost":null}}"#,
    )
    .unwrap();
    let out = evals(&["--client", "mock", "--replay", dir.path().to_str().unwrap()]);
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("call"),
        "misses are reported"
    );
}

/// The live client is replayed with no key: recordings made for a provider and model (here by the
/// mock, in-process) answer `--client live --replay`, so CI never needs a key or the network.
// The two live-spec tests need the provider table, which only the `live` feature links; the CI
// workspace test runs without features, so they run with `--features live`.
#[cfg(feature = "live")]
#[test]
fn a_live_spec_replays_offline_from_recorded_cassettes() {
    let dir = tempfile::tempdir().unwrap();
    let model = ModelRef {
        provider: ProviderKind::Anthropic,
        model: "claude-haiku-5-5".into(),
    };
    let config = RunConfig::new(model);
    let sink_dir = dir.path().to_path_buf();
    let mock = MockLlm::new();
    let recorder = Recorder::new(&mock, move |c: &Cassette| {
        std::fs::write(sink_dir.join(c.file_name()), c.to_json()).map_err(|e| e.to_string())
    });
    let live_report = futures::executor::block_on(run(&recorder, &dataset(), &config));
    assert_no_secrets(dir.path());

    let out_path = dir.path().join("report.out");
    let out = evals(&[
        "--client",
        "live",
        "--provider",
        "anthropic",
        "--model",
        "claude-haiku-5-5",
        "--replay",
        dir.path().to_str().unwrap(),
        "--out",
        out_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let replayed: Report =
        serde_json::from_str(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    // The per-annotation verdicts are kept in memory only, so they are not in the JSON.
    let mut live_report = live_report;
    for c in &mut live_report.cases {
        c.verdicts.clear();
    }
    assert_eq!(replayed, live_report);
    assert_eq!(replayed.model, "anthropic/claude-haiku-5-5");
}

#[cfg(feature = "live")]
#[test]
fn a_live_run_without_a_key_stops_before_any_call() {
    // The throwaway cassette folder is not used: with no --replay the binary must look for the dev
    // key. A provider name that cannot exist keeps this from ever touching a real key.
    let out = evals(&[
        "--client",
        "live",
        "--provider",
        "no-such-provider",
        "--model",
        "m",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no-such-provider"));
}

#[test]
fn the_budget_stops_a_run_at_the_cap() {
    let data = dataset();
    let model = ModelRef {
        provider: ProviderKind::Anthropic,
        model: "claude-haiku-5-5".into(),
    };
    let config = RunConfig::new(model);

    // One micro-dollar: the first reply already reaches it.
    let tiny = Budget::new(MicroUsd(1), PriceTable::bundled());
    let r = futures::executor::block_on(run_budgeted(&MockLlm::new(), &data, &config, Some(&tiny)));
    assert_eq!(r.report.headline.cases, 1);
    assert_eq!(r.skipped, data.len() - 1);
    assert!(r.spent >= MicroUsd(1));

    // A generous cap changes nothing.
    let big = Budget::new(MicroUsd(100_000_000), PriceTable::bundled());
    let r = futures::executor::block_on(run_budgeted(&MockLlm::new(), &data, &config, Some(&big)));
    assert_eq!((r.report.headline.cases, r.skipped), (data.len(), 0));

    // A model with no price counts as the whole cap: the run stops after one call.
    let unknown = RunConfig::new(ModelRef {
        provider: ProviderKind::Anthropic,
        model: "some-new-model".into(),
    });
    let r = futures::executor::block_on(run_budgeted(&MockLlm::new(), &data, &unknown, Some(&big)));
    assert_eq!(r.report.headline.cases, 1);
}
