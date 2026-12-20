//! `guard no-test-flush`: the test-only switch that skips the drive flush (`delu-doc`'s `test-no-flush`
//! feature, `crates/delu-doc/src/flush.rs`) cannot reach an app build. A shipped or dev build of Delupad
//! or of the `delu` CLI always flushes durable writes to the drive.
//!
//! 1. The normal+build feature graph of `delu-pad` (every feature set the shipped and dev builds use,
//!    and every single feature of its manifest) and of `delu-cli` has no `delu-doc` `test-no-flush`
//!    feature. A positive control (`--features delu-doc/test-no-flush`) proves the check can fail.
//! 2. No manifest line enables the feature outside a dev-dependencies table (a dependency's
//!    `features = ["test-no-flush"]`, a `[features]` entry forwarding `delu-doc/test-no-flush`). The one
//!    line that declares it, `test-no-flush = []` in `delu-doc`'s own `[features]`, is allowed.
//! 3. No script, CI file or justfile recipe passes the feature to cargo.
//!
//! Tests enable it through dev-dependencies, which `cargo` builds only for a test, bench or example
//! target. A test build of an app (`cargo test --no-run`) does carry it: those binaries are for tests.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

const FEATURE: &str = "test-no-flush";

fn flush_in_tree(package: &str, extra: &[&str]) -> Result<bool> {
    let mut c = cargo();
    c.args([
        "tree",
        "-p",
        package,
        "-e",
        "normal,build,features",
        "-i",
        "delu-doc",
        "--prefix",
        "none",
    ])
    .args(extra);
    Ok(util::output(&mut c)?
        .lines()
        .any(|l| l.contains("delu-doc feature \"test-no-flush\"")))
}

/// True when a manifest line turns the feature on outside dev-dependencies: any mention of it that is
/// not a comment and not the declaration `test-no-flush = []`.
fn manifest_line_enables(line: &str) -> bool {
    let t = line.trim();
    !t.starts_with('#') && t.contains(FEATURE) && t != "test-no-flush = []"
}

/// True when a script line passes the feature to cargo.
fn passes_feature(line: &str) -> bool {
    let t = line.trim_start();
    !t.starts_with('#') && t.contains(FEATURE) && !t.contains("guard no-test-flush")
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-test-flush");

    // 1. The feature graphs of the apps.
    for extra in super::no_mock::APP_FEATURE_SETS {
        let joined = extra.join(",");
        let args: Vec<&str> = if extra.is_empty() {
            Vec::new()
        } else {
            vec!["--features", &joined]
        };
        if flush_in_tree("delu-pad", &args)? {
            report.bad(format!(
                "delu-doc's {FEATURE} feature is in the delu-pad graph for {extra:?}"
            ));
        }
    }
    let manifest_text = util::read("apps/delu-pad/Cargo.toml")?;
    let manifest_doc: DocumentMut = manifest_text.parse()?;
    if let Some(features) = manifest_doc.get("features").and_then(|f| f.as_table()) {
        for (name, _) in features.iter() {
            if name != "default" && flush_in_tree("delu-pad", &["--features", name])? {
                report.bad(format!(
                    "app feature {name} brings delu-doc's {FEATURE} feature into the delu-pad graph"
                ));
            }
        }
    }
    if flush_in_tree("delu-cli", &[])? {
        report.bad(format!(
            "delu-doc's {FEATURE} feature is in the delu-cli graph"
        ));
    }
    if !flush_in_tree("delu-pad", &["--features", "delu-doc/test-no-flush"])? {
        report.bad(
            "sanity: --features delu-doc/test-no-flush shows no such feature (this check is stale)",
        );
    }

    // 2. Every manifest: only dev-dependencies may turn it on.
    let root = util::root();
    for f in util::git_files(true, &["Cargo.toml", "*/Cargo.toml"])? {
        if f.starts_with("vendor/") || !f.ends_with("Cargo.toml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        let mut table = String::new();
        for (n, line) in text.lines().enumerate() {
            let t = line.trim();
            if t.starts_with('[') {
                table = t.to_string();
            }
            if table.contains("dev-dependencies") {
                continue;
            }
            if manifest_line_enables(line) {
                report.bad(format!(
                    "{f}:{} enables {FEATURE} outside dev-dependencies",
                    n + 1
                ));
            }
        }
    }

    // 3. No script, CI file or recipe passes it.
    for f in util::git_files(true, &["scripts", "platforms", ".github"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !["yml", "yaml", "sh", "ps1", "py"].contains(&ext) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| passes_feature(line))
        {
            report.bad(format!(
                "{f}:{} passes {FEATURE}; only dev-dependencies may enable it",
                n + 1
            ));
        }
    }
    for (n, line) in util::read("justfile")?.lines().enumerate() {
        if passes_feature(line) {
            report.bad(format!(
                "justfile:{} passes {FEATURE}; no recipe may enable it",
                n + 1
            ));
        }
    }

    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::{manifest_line_enables, passes_feature};

    #[test]
    fn a_manifest_line_that_turns_it_on_is_caught() {
        for line in [
            "delu-doc = { workspace = true, features = [\"test-no-flush\"] }",
            "fast = [\"delu-doc/test-no-flush\"]",
            "delu-doc = { path = \".\", features = [\"test-no-flush\"] }",
        ] {
            assert!(manifest_line_enables(line), "missed: {line}");
        }
    }

    #[test]
    fn the_declaration_and_comments_pass() {
        for line in [
            "test-no-flush = []",
            "  test-no-flush = []  ",
            "# test-no-flush is for tests, through dev-dependencies",
            "delu-doc.workspace = true",
        ] {
            assert!(!manifest_line_enables(line), "false positive: {line}");
        }
    }

    #[test]
    fn a_script_that_passes_it_is_caught() {
        for line in [
            "cargo test --features delu-doc/test-no-flush",
            "cargo build -p delu-pad --features test-no-flush",
        ] {
            assert!(passes_feature(line), "missed: {line}");
        }
        for line in [
            "scripts/xtask.sh guard no-test-flush",
            "# the test-no-flush feature",
            "cargo test -p delu-doc",
        ] {
            assert!(!passes_feature(line), "false positive: {line}");
        }
    }
}
