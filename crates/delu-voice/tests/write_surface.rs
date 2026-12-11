//! The write surface of voice capture, enforced (voice-capture §13.4). These tests fail the build
//! when a path appears that could carry a model's words into the text of a note.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every Rust file under the crates and the apps, outside `target` and `vendor`.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if !matches!(
                    p.file_name().and_then(|n| n.to_str()),
                    Some("target" | "vendor" | ".git")
                ) {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root().join("crates"), &mut files);
    walk(&root().join("apps"), &mut files);
    files
        .into_iter()
        .filter_map(|p| {
            let text = fs::read_to_string(&p).ok()?;
            let rel = p
                .strip_prefix(root())
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");
            Some((rel, text))
        })
        .collect()
}

/// Files that mention `needle` in code (a line that is not a comment), outside `allowed` prefixes.
fn outside(needle: &str, allowed: &[&str]) -> Vec<String> {
    sources()
        .into_iter()
        .filter(|(path, _)| !allowed.iter().any(|a| path.starts_with(a)))
        .filter(|(_, text)| {
            text.lines()
                .any(|l| l.contains(needle) && !l.trim_start().starts_with("//"))
        })
        // A function of the same name in another crate is not ours: it must name this crate.
        .filter(|(_, text)| text.contains("delu_voice"))
        .map(|(p, _)| p)
        .collect()
}

#[test]
fn engine_output_is_built_only_by_engine_adapters() {
    let bad = outside(
        "EngineOutput::new(",
        &[
            "crates/delu-voice/",
            "apps/delu-pad/src/delu_voice/",
            "apps/delu-pad/src/voice/",
            "crates/delu-evals/",
        ],
    );
    assert!(
        bad.is_empty(),
        "EngineOutput built outside an engine adapter: {bad:?}"
    );
}

#[test]
fn the_ai_crates_do_not_depend_on_the_voice_crate_or_hold_a_string_in_a_choice() {
    for krate in ["delu-ai", "delu-reader", "delu-graph", "delu-llm"] {
        let manifest = fs::read_to_string(root().join("crates").join(krate).join("Cargo.toml"))
            .unwrap_or_default();
        assert!(
            !manifest.contains("delu-voice"),
            "{krate} must not depend on delu-voice"
        );
    }
    // Adding a field to a choice answer (a String, say) breaks this destructure: review first.
    let a = delu_ai::ChoiceAnswer::certain(0, 2);
    let delu_ai::ChoiceAnswer {
        pick: _,
        probabilities: _,
        confidence: _,
    } = a;
    // The schema sent to providers without a decision model holds only enums.
    let q = delu_ai::ChoiceQuestion::new("Q", "s", vec![delu_ai::ChoiceOption::new("1", "a", "b")]);
    let schema = delu_ai::choice_json_schema(&q);
    let props = schema["properties"].as_object().expect("properties");
    assert!(
        props.values().all(|p| p.get("enum").is_some()),
        "a free string field in the choice schema"
    );
}

#[test]
fn filing_and_taking_back_are_called_only_from_the_voice_surface() {
    for needle in ["file_voice_note(", "take_back("] {
        let bad = outside(
            needle,
            &[
                "crates/delu-voice/",
                "apps/delu-pad/src/delu_voice/",
                "apps/delu-pad/src/voice/",
                "crates/delu-evals/",
            ],
        );
        assert!(
            bad.is_empty(),
            "{needle} used outside the voice surface: {bad:?}"
        );
    }
}

#[test]
fn the_cloud_speech_request_has_no_prompt_field() {
    let src = fs::read_to_string(root().join("crates/delu-voice/src/cloud.rs")).expect("cloud.rs");
    let decl = src
        .split("pub struct SttRequest")
        .nth(1)
        .and_then(|s| s.split('}').next())
        .expect("SttRequest");
    assert!(
        !decl.contains("prompt"),
        "SttRequest must not carry a prompt"
    );
    let req = delu_voice::SttRequest {
        audio: b"x",
        file_name: "a.m4a",
        language: "en",
        model: delu_voice::SttModel::OpenAiWhisper1,
    };
    assert!(
        !String::from_utf8_lossy(&req.multipart_body("B").expect("body"))
            .contains("name=\"prompt\"")
    );
}

#[test]
fn a_model_title_reaches_a_file_name_only_through_the_users_tap() {
    // file_voice_note takes a Transcript only: the function pointer type pins the signature.
    let _: fn(
        &str,
        &delu_voice::Transcript,
        delu_voice::Spot,
    ) -> Result<delu_voice::Filed, delu_voice::VoiceError> = delu_voice::file_voice_note;
    // Title::adopt is called only from the Use it action.
    let bad = outside(
        "Title::adopt(",
        &[
            "crates/delu-voice/",
            "apps/delu-pad/src/delu_voice/",
            "apps/delu-pad/src/voice/",
            "crates/delu-evals/",
        ],
    );
    assert!(
        bad.is_empty(),
        "Title::adopt called outside the Use it action: {bad:?}"
    );
    // No function in the voice crate takes a TitleAnswer or a TitleProposal and returns a Transcript.
    for (path, text) in sources()
        .into_iter()
        .filter(|(p, _)| p.starts_with("crates/delu-voice/src/"))
    {
        let mut sig = String::new();
        for line in text.lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if line.contains("fn ") || !sig.is_empty() {
                sig.push_str(line);
                if line.contains('{') || line.trim_end().ends_with(';') {
                    let takes_title = sig.contains("TitleAnswer") || sig.contains("TitleProposal");
                    let returns_transcript = sig
                        .split("->")
                        .nth(1)
                        .is_some_and(|r| r.contains("Transcript") || r.contains("EngineOutput"));
                    assert!(!(takes_title && returns_transcript), "{path}: {sig}");
                    sig.clear();
                }
            }
        }
    }
}
