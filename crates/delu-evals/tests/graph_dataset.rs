//! The shipped graph eval data loads, and the must-hold metrics hold.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

use delu_evals::{GraphEvalInput, parse_cassette, parse_gold, run_graph};
use std::path::Path;

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    let mut es: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            walk(&p, root, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, std::fs::read_to_string(&p).unwrap()));
        }
    }
}

fn input() -> GraphEvalInput {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/graph");
    let mut notes = Vec::new();
    walk(&data.join("vault"), &data.join("vault"), &mut notes);
    GraphEvalInput {
        notes,
        gold: parse_gold(&std::fs::read_to_string(data.join("gold.jsonl")).unwrap()).unwrap(),
        cassette: parse_cassette(&std::fs::read_to_string(data.join("cassette.jsonl")).unwrap())
            .unwrap(),
        api_source: None,
    }
}

#[test]
fn the_vault_has_about_eighty_notes_and_the_run_is_deterministic() {
    let a = run_graph(&input()).unwrap();
    assert_eq!(a.notes, 80);
    assert_eq!(a, run_graph(&input()).unwrap());
}

#[test]
fn must_hold_metrics_hold() {
    let r = run_graph(&input()).unwrap();
    assert_eq!(r.violations(), Vec::<String>::new());
    assert_eq!(r.metrics["relations.bad_replies_dropped"].value, 1.0);
    assert_eq!(r.metrics["evidence.grounded"].value, 1.0);
}

/// The areas of the shipped vault stay as the relations make them: connected, each named from its own
/// words, as many as the vault has topics (a folder never joins or splits one).
#[test]
fn the_areas_stay_connected_and_named() {
    let r = run_graph(&input()).unwrap();
    assert_eq!(r.metrics["areas.disconnected"].value, 0.0);
    assert_eq!(r.metrics["areas.label_grounded"].value, 1.0);
    let base: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/results/baseline-graph.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let want = |k: &str| base["metrics"][k]["value"].as_f64().unwrap();
    assert_eq!(
        r.metrics["areas.count_error"].value,
        want("areas.count_error")
    );
    assert!(r.metrics["areas.ari"].value >= want("areas.ari") - 0.02);
}

#[test]
fn a_worse_report_is_a_regression_and_a_missing_metric_too() {
    let base = run_graph(&input()).unwrap();
    let mut worse = base.clone();
    worse.metrics.get_mut("links.hits_at_5.csls").unwrap().value -= 0.2;
    assert_eq!(worse.regressions(&base, 0.02).len(), 1);
    assert!(worse.regressions(&base, 0.5).is_empty(), "within tolerance");
    let mut missing = base.clone();
    missing.metrics.remove("areas.ari");
    assert_eq!(missing.regressions(&base, 0.02), ["areas.ari: missing"]);
}

/// The committed baseline names exactly the metrics the run measures. An entry for a metric with
/// nothing to measure (`relations.same_question` once) fails the CI compare as missing; a measured
/// metric the baseline lacks would pass unjudged.
#[test]
fn the_baseline_names_exactly_the_measured_metrics() {
    let mut i = input();
    i.api_source = Some(reader_sources());
    let r = run_graph(&i).unwrap();
    let base: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/results/baseline-graph.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let want: std::collections::BTreeSet<&str> = base["metrics"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let got: std::collections::BTreeSet<&str> = r.metrics.keys().map(String::as_str).collect();
    assert_eq!(got, want);
}

#[test]
fn a_gold_row_naming_an_unknown_note_is_an_error() {
    let mut i = input();
    i.gold = parse_gold(r#"{"kind":"link","a":"nope.md","b":"also-nope.md"}"#).unwrap();
    assert!(run_graph(&i).is_err());
}

/// Every `.rs` file of every crate the reader reaches, joined: the scan the CLI defaults to.
fn reader_sources() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut src = String::new();
    for c in [
        "delu-graph",
        "delu-md",
        "delu-ai",
        "delu-reader",
        "delu-annot",
        "delu-core",
    ] {
        sources(&root.join("crates").join(c).join("src"), &mut src);
    }
    src
}

/// Every `.rs` file under `dir`, joined.
fn sources(dir: &Path, out: &mut String) {
    let mut es: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push_str(&std::fs::read_to_string(&p).unwrap());
            out.push('\n');
        }
    }
}

#[test]
fn no_crate_the_reader_reaches_has_a_public_api_that_writes_its_words_into_a_note() {
    let src = reader_sources();
    assert_eq!(delu_evals::api_violations(&src), Vec::<String>::new());
    let mut i = input();
    i.api_source = Some(src);
    let r = run_graph(&i).unwrap();
    assert_eq!(r.metrics["no_write.violations"].value, 0.0);
}
