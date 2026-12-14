//! `guard no-mock`: the offline stand-in client (`delu_ai::MockLlm`, behind delu-ai's `mock`
//! feature) cannot reach an app build. Tests and CI enable it through dev-dependencies or the
//! delu-evals harness only; the app (desktop, Android, web; alpha, beta and release) never does,
//! so a fresh install with no provider connected makes no reads instead of showing canned notes.
//!
//! 1. The app's normal+build feature graph has no `delu-ai` `mock` feature: the default set,
//!    every shipped feature combination, and every single feature in the manifest's
//!    `[features]` table walked on its own (so a new feature forwarding `delu-ai/mock` fails
//!    even before any build script uses it). A positive control (`--features delu-ai/mock`)
//!    proves the check can fail.
//! 2. No app manifest line outside dev-dependencies enables the feature (a dependency's
//!    `features = ["mock"]`, a `[features]` forwarding entry like `samples = ["delu-ai/mock"]`).
//! 3. `MockLlm` appears in `apps/delu-pad/src` only in test code (render-test modules and
//!    `#[cfg(test)] mod` blocks, recognised by scope tracking). This scan is a heuristic backstop:
//!    the feature gate itself is what keeps the type out of app builds.
//! 4. No script, CI file or justfile recipe passes the feature to cargo.
//!
//! delu-evals enables the feature as a normal dependency for its own binary; a build selecting
//! delu-pad and delu-evals together therefore unifies `mock` on for delu-ai. That is safe only
//! because no non-test app code names `MockLlm` (check 3): the type may be linked, never built.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

/// The app feature sets shipped builds use: the default graph (release and the release web
/// build), beta, the dev recipes' sets, and the owner's personal (alpha) builds.
const APP_FEATURE_SETS: &[&[&str]] = &[
    &[],
    &["beta"],
    &["dev-keys"],
    &["personal"],
    &["beta", "personal"],
    &["dev-proxy", "dev-seed", "debug-api"],
    &["dev-keys", "perf-hud"],
];

fn mock_in_tree(extra: &[&str]) -> Result<bool> {
    let mut c = cargo();
    c.args([
        "tree",
        "-p",
        "delu-pad",
        "-e",
        "normal,build,features",
        "-i",
        "delu-ai",
        "--prefix",
        "none",
    ])
    .args(extra);
    Ok(util::output(&mut c)?
        .lines()
        .any(|l| l.contains("delu-ai feature \"mock\"")))
}

/// True when a manifest line outside dev-dependencies turns delu-ai's `mock` feature on: the
/// quoted `"mock"` on a `delu-ai` dependency line, or a `delu-ai/mock` / `delu-ai?/mock`
/// forwarding entry in a `[features]` table.
fn manifest_line_enables_mock(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') {
        return false;
    }
    line.contains("delu-ai/mock")
        || line.contains("delu-ai?/mock")
        || (line.contains("delu-ai") && line.contains("\"mock\""))
}
/// True when a line passes delu-ai's `mock` feature to cargo (`--features delu-ai/mock`,
/// `--features mock` on a crate that has one, `-Fmock`), or turns every feature on.
fn passes_mock(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return false;
    }
    line.contains("--all-features")
        || line.contains("delu-ai/mock")
        || line.contains("delu-ai?/mock")
        || ["--features mock", "--features=mock", "-F mock", "-Fmock"]
            .iter()
            .any(|n| line.contains(n))
}

/// True when a source line sits in test code: the render-test modules (whole files) or after a
/// `#[cfg(test)] mod tests` opening in the same file.
fn in_test_code(path: &str, line_no: usize, test_mod_at: Option<usize>) -> bool {
    path.contains("render_tests") || test_mod_at.is_some_and(|at| line_no > at)
}

/// The value a line gives a model: `MODEL = "x"`, `"model": "x"`, `model: 'x'`.
fn model_value(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    let at = lower.find("model")?;
    let rest = line[at + "model".len()..].trim_start();
    let rest = rest.trim_start_matches(['"', '\'']).trim_start();
    let rest = rest
        .strip_prefix('=')
        .or_else(|| rest.strip_prefix(':'))?
        .trim_start();
    let rest = rest.trim_start_matches(['"', '\'']);
    Some(
        rest.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '/')))
            .next()
            .unwrap_or_default(),
    )
}

/// True when a line gives a model the stand-in client's name. The demo seed ships to every
/// user (the web build and the desktop and Android first launches), so no note, annotation,
/// reply or relation in it may name `mock`: it would show in the card's meta line.
fn mock_model_value(line: &str) -> bool {
    if line.trim_start().starts_with('#') {
        return false;
    }
    model_value(line).is_some_and(|v| v.eq_ignore_ascii_case("mock"))
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-mock");

    // 1. The feature graph of every shipped app configuration, then every single feature the
    // manifest declares (so a forwarding entry fails here even if no script passes it yet).
    for extra in APP_FEATURE_SETS {
        let joined = extra.join(",");
        let args: Vec<&str> = if extra.is_empty() {
            Vec::new()
        } else {
            vec!["--features", &joined]
        };
        if mock_in_tree(&args)? {
            report.bad(format!(
                "delu-ai's mock feature is in the delu-pad graph for {extra:?}"
            ));
        }
    }
    let manifest_text = util::read("apps/delu-pad/Cargo.toml")?;
    let manifest_doc: DocumentMut = manifest_text.parse()?;
    if let Some(features) = manifest_doc.get("features").and_then(|f| f.as_table()) {
        for (name, _) in features.iter() {
            if name != "default" && mock_in_tree(&["--features", name])? {
                report.bad(format!(
                    "app feature {name} brings delu-ai's mock feature into the delu-pad graph"
                ));
            }
        }
    }
    if !mock_in_tree(&["--features", "delu-ai/mock"])? {
        report.bad("sanity: --features delu-ai/mock shows no mock feature (this check is stale)");
    }

    // 2. The app manifest may enable it only as a dev-dependency (tests).
    let manifest = &manifest_text;
    let mut table = "";
    for (n, line) in manifest.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            table = t;
        }
        if table == "[dev-dependencies]"
            || table.starts_with("[target.") && table.contains("dev-dependencies")
        {
            continue;
        }
        if manifest_line_enables_mock(line) {
            report.bad(format!(
                "apps/delu-pad/Cargo.toml:{} enables delu-ai/mock outside dev-dependencies",
                n + 1
            ));
        }
    }

    // 3. No production source in the app names the stand-in client.
    let root = util::root();
    for f in util::git_files(true, &["apps/delu-pad/src"])? {
        if !f.ends_with(".rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        // Scope tracking: a `#[cfg(test)]` attribute counts only when the next nonblank line
        // opens a `mod`, so a cfg(test) import or helper above production code does not exempt it.
        let lines: Vec<&str> = text.lines().collect();
        let mut test_mod_at: Option<usize> = None;
        for (n, line) in lines.iter().enumerate() {
            if line.contains("#[cfg(test)]") {
                let opens_mod = lines[n + 1..]
                    .iter()
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(|l| l.trim_start().starts_with("mod "));
                if opens_mod {
                    test_mod_at.get_or_insert(n);
                }
            }
            if line.contains("MockLlm") && !in_test_code(&f, n, test_mod_at) {
                report.bad(format!(
                    "{f}:{} names MockLlm outside test code; app builds must not construct it",
                    n + 1
                ));
            }
        }
    }

    // 4. No build script, CI file or justfile recipe turns the feature on.
    let scripted = ["yml", "yaml", "sh", "ps1", "py"];
    for f in util::git_files(true, &["cicd", "scripts", "platforms"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !scripted.contains(&ext) || f.starts_with("cicd/.dagu/") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| passes_mock(line) && !line.contains("guard no-mock"))
        {
            report.bad(format!(
                "{f}:{} passes the mock feature; only tests and CI evals may enable it",
                n + 1
            ));
        }
    }
    for (n, line) in util::read("justfile")?.lines().enumerate() {
        if passes_mock(line) && !line.contains("guard no-mock") {
            report.bad(format!(
                "justfile:{} passes the mock feature; no recipe may enable it for an app run",
                n + 1
            ));
        }
    }

    // 5. The demo seed names no model, and never the stand-in client: it is every fresh
    // install's first library, so a "mock" model would show in every card's meta line.
    let mut seeds = util::git_files(
        true,
        &["platforms/web/delu-demo", "platforms/web/delu-library"],
    )?;
    seeds.extend(
        [
            "platforms/web/demo_library.py",
            "platforms/web/demo_filler.py",
            "platforms/web/graph_variant.py",
            "platforms/web/parity_variant.py",
            "apps/delu-pad/src/welcome.rs",
        ]
        .map(String::from),
    );
    for f in seeds {
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| mock_model_value(line))
        {
            report.bad(format!(
                "{f}:{} gives a model the value mock; the demo ships to every user",
                n + 1
            ));
        }
    }

    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::{manifest_line_enables_mock, mock_model_value, passes_mock};

    #[test]
    fn finds_the_mock_feature_in_every_passing_form() {
        for line in [
            "cargo build --features delu-ai/mock",
            "cargo build --features delu-ai?/mock",
            "cargo run -p delu-evals --all-features",
        ] {
            assert!(passes_mock(line), "missed: {line}");
        }
    }

    #[test]
    fn other_feature_lists_and_the_guard_itself_pass() {
        for line in [
            "cargo build --features dev-keys,perf-hud",
            "cargo build --features beta",
            "# delu-ai/mock is tests only",
            "scripts/xtask.sh guard no-mock",
        ] {
            // The guard's own invocation is filtered by the caller; the line alone is no pass.
            assert!(
                !passes_mock(line) || line.contains("guard no-mock"),
                "false positive: {line}"
            );
        }
    }

    #[test]
    fn a_seed_that_names_a_mock_model_is_caught() {
        for line in [
            "MODEL = \"mock\"",
            "\"model\": \"mock\"",
            "model: 'mock',",
            "{\"model\":\"mock\"}",
        ] {
            assert!(mock_model_value(line), "missed: {line}");
        }
        for line in [
            "MODEL = \"\"",
            "model: \"llama3.1:8b\"",
            "MODEL = \"mockery\"",
            "# MODEL = \"mock\"",
            "the model is arriving",
            "\"test_double\": true",
        ] {
            assert!(!mock_model_value(line), "false positive: {line}");
        }
    }

    #[test]
    fn a_feature_forwarding_the_mock_fails_the_manifest_check() {
        for line in [
            "samples = [\"delu-ai/mock\"]",
            "samples = [\"delu-ai?/mock\"]",
            "delu-ai = { workspace = true, features = [\"mock\"] }",
        ] {
            assert!(manifest_line_enables_mock(line), "missed: {line}");
        }
        for line in [
            "delu-ai.workspace = true",
            "hotpatch = [\"gpui/hot-reload\"]",
            "# samples = [\"delu-ai/mock\"] is tests only, in dev-dependencies",
        ] {
            assert!(!manifest_line_enables_mock(line), "false positive: {line}");
        }
    }
}
