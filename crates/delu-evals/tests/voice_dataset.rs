//! The shipped voice eval set holds its hard limits and its floors (voice-capture §14.1, §14.3).

use std::path::{Path, PathBuf};

use delu_embed::HashingEmbedder;
use delu_evals::{VoiceEvalInput, run_voice};

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/voice")
}

fn library() -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|e| e == "md") {
                let rel = p
                    .strip_prefix(root)
                    .expect("prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).expect("read")));
            }
        }
    }
    let mut out = Vec::new();
    walk(&data().join("library"), &data().join("library"), &mut out);
    out
}

#[test]
fn the_seed_set_passes_every_hard_limit_and_floor() {
    let lib = library();
    let routing = std::fs::read_to_string(data().join("routing.jsonl")).expect("routing");
    let placement = std::fs::read_to_string(data().join("placement.jsonl")).expect("placement");
    let titles = std::fs::read_to_string(data().join("titles.jsonl")).expect("titles");
    let title_replies =
        std::fs::read_to_string(data().join("title-replies.jsonl")).expect("title replies");
    let input = VoiceEvalInput {
        library: &lib,
        routing: &routing,
        placement: &placement,
        titles: &titles,
        title_replies: &title_replies,
    };
    let hashing = HashingEmbedder::new(256);
    for (mode, embedder) in [
        ("keywords", None),
        ("hashing", Some(&hashing as &dyn delu_embed::Embedder)),
    ] {
        let r = run_voice(&input, embedder).expect("runs");
        assert_eq!(r.hard_failures(), Vec::<String>::new(), "{mode}");
        // Local-only floors of §14.1, on the seed set.
        assert!(r.routing.top1 >= 0.65, "{mode} top-1 {}", r.routing.top1);
        assert!(
            r.routing.top3 >= 0.92 - 0.05,
            "{mode} top-3 {}",
            r.routing.top3
        );
        assert!(
            r.placement.hit1 >= 0.70,
            "{mode} hit@1 {}",
            r.placement.hit1
        );
        assert!(
            r.placement.hit3 >= 0.90,
            "{mode} hit@3 {}",
            r.placement.hit3
        );
    }
}

#[test]
fn every_routing_case_names_notes_the_library_has() {
    let lib = library();
    let routing = std::fs::read_to_string(data().join("routing.jsonl")).expect("routing");
    for line in routing.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).expect("json");
        for a in v["accept"].as_array().into_iter().flatten() {
            let path = a.as_str().expect("path");
            assert!(
                lib.iter().any(|(p, _)| p == path),
                "{path} is not in the library"
            );
        }
    }
}
