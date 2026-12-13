//! `guard no-mock`: the offline stand-in client (`delu_ai::MockLlm`, behind delu-ai's `mock`
//! feature) cannot reach an app build. Tests and CI enable it through dev-dependencies or the
//! delu-evals harness only; the app (desktop, Android, web; alpha, beta and release) never does,
//! so a fresh install with no provider connected makes no reads instead of showing canned notes.
//!
//! 1. The app's normal+build feature graph has no `delu-ai` `mock` feature, in the default set
//!    and in every feature set a build script passes (beta, the dev recipes, personal). A
//!    positive control (`--features delu-ai/mock`) proves the check can fail.
//! 2. No app manifest enables the feature in a normal dependency (dev-dependencies may).
//! 3. `MockLlm` appears in `apps/delu-pad/src` only in test code (render-test modules and
//!    `#[cfg(test)] mod tests`), never behind a production fallback.
//! 4. No script, CI file or justfile recipe passes the feature to cargo.

use crate::util::{self, Report, cargo};
use anyhow::Result;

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

/// True when a line passes delu-ai's `mock` feature to cargo (`--features delu-ai/mock`,
/// `--features mock` on a crate that has one, `-Fmock`), or turns every feature on.
fn passes_mock(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return false;
    }
    line.contains("--all-features")
        || line.contains("delu-ai/mock")
        || ["--features mock", "--features=mock", "-F mock", "-Fmock"]
            .iter()
            .any(|n| line.contains(n))
}

/// True when a source line sits in test code: the render-test modules (whole files) or after a
/// `#[cfg(test)] mod tests` opening in the same file.
fn in_test_code(path: &str, line_no: usize, test_mod_at: Option<usize>) -> bool {
    path.contains("render_tests") || test_mod_at.is_some_and(|at| line_no > at)
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-mock");

    // 1. The feature graph of every shipped app configuration.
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
    if !mock_in_tree(&["--features", "delu-ai/mock"])? {
        report.bad("sanity: --features delu-ai/mock shows no mock feature (this check is stale)");
    }

    // 2. The app manifest may enable it only as a dev-dependency (tests).
    let manifest = util::read("apps/delu-pad/Cargo.toml")?;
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
        if line.contains("delu-ai") && line.contains("\"mock\"") {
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
        let mut test_mod_at: Option<usize> = None;
        for (n, line) in text.lines().enumerate() {
            if line.contains("#[cfg(test)]") {
                test_mod_at.get_or_insert(n);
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

    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::passes_mock;

    #[test]
    fn finds_the_mock_feature_in_every_passing_form() {
        for line in [
            "cargo build --features delu-ai/mock",
            "cargo build -p delu-pad --features=delu-ai/mock",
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
}
