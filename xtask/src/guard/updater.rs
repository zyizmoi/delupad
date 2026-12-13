//! `guard no-updater`: the opt-in updater (`updater` feature: Settings row, daily
//! check, Sparkle) cannot reach a shipped build. Owner decision, 14 Dec 2026: the
//! updater is built but ships OFF in every build — beta, release, web release and the
//! owner's personal builds — until Delupad is signed with an Apple Developer ID and
//! notarised (docs/spec/specs/release-feed.md). Until then testers update by hand.
//!
//! 1. No shipped feature set resolves the `updater` feature, and it is not a default
//!    feature (nor forwarded by any other feature). A positive control
//!    (`--features updater`) proves the check can fail.
//! 2. No script, CI file or justfile recipe passes the feature, except the dev paths
//!    that exist to test it: `scripts/mac-dev.sh` and `scripts/web-dev.sh` (dev
//!    builds), `platforms/web/build.sh` behind its `UPDATER` env gate, and
//!    `scripts/release.sh` behind `WITH_UPDATER=1`, which that script restricts to
//!    ad-hoc dev packages only; the refusal is asserted here so the gate cannot be
//!    removed while the scan stays green.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

/// The app feature sets shipped builds use: the default graph (release and the
/// release web build), beta, and the owner's personal (alpha) builds.
const SHIPPED_FEATURE_SETS: &[&[&str]] = &[&[], &["beta"], &["personal"], &["beta", "personal"]];

/// The only files allowed to pass the `updater` feature: the two dev recipes, the web
/// build script behind its `UPDATER` env gate, release.sh behind `WITH_UPDATER=1`
/// (ad-hoc dev packages only; see check 3), and beta-mac.sh, which never passes it but
/// names `WITH_UPDATER=1` in its refusal (asserted in check 3).
const UPDATER_FEATURE_OK: &[&str] = &[
    "scripts/mac-dev.sh",
    "scripts/web-dev.sh",
    "scripts/release.sh",
    "scripts/beta-mac.sh",
    "platforms/web/build.sh",
];
/// True when a line passes `updater` to cargo: through `--features` or its short form
/// `-F`, in any of the forms used in scripts (`--features updater`,
/// `--features=updater`, `-F updater`, `-Fupdater`, `--features beta,updater`,
/// quoted), or by `--all-features`, which turns it on too.
fn passes_updater(line: &str) -> bool {
    if line
        .split_whitespace()
        .any(|w| w.trim_matches(['"', '\'']) == "--all-features")
    {
        return true;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let word = word.trim_matches(['"', '\'']);
        let list = if let Some(v) = word.strip_prefix("--features=") {
            v
        } else if word == "--features" || word == "-F" {
            words.get(i + 1).copied().unwrap_or("")
        } else if let Some(v) = word.strip_prefix("-F").filter(|v| !v.is_empty()) {
            v.trim_start_matches('=')
        } else {
            continue;
        };
        if list
            .split(',')
            .any(|f| f.trim_matches(['"', '\'']) == "updater")
        {
            return true;
        }
    }
    false
}

/// True when a line switches the updater on by environment (`WITH_UPDATER=1` in
/// release.sh's dev gate, `UPDATER=1` in the web dev recipe). A word in prose or a
/// parenthesised mention is not a switch: only a leading assignment token counts.
fn passes_updater_env(line: &str) -> bool {
    line.split_whitespace().any(|w| {
        let w = w.trim_matches(['"', '\'']);
        w.starts_with("UPDATER=1") || w.starts_with("WITH_UPDATER=1")
    })
}

/// Every feature of the manifest that `default` turns on, following the feature table
/// (a feature that lists another local feature turns it on too). Mirrors
/// guard/no-hotpatch.
fn default_closure(doc: &DocumentMut) -> Vec<String> {
    let Some(features) = doc.get("features").and_then(|f| f.as_table()) else {
        return Vec::new();
    };
    let mut seen: Vec<String> = Vec::new();
    let mut todo: Vec<String> = vec!["default".to_string()];
    while let Some(name) = todo.pop() {
        let Some(list) = features.get(&name).and_then(|v| v.as_array()) else {
            continue;
        };
        for f in list.iter().filter_map(|v| v.as_str()) {
            if f.contains('/') || f.starts_with("dep:") || seen.iter().any(|s| s == f) {
                continue;
            }
            seen.push(f.to_string());
            todo.push(f.to_string());
        }
    }
    seen
}

fn updater_in_tree(extra: &[&str]) -> Result<bool> {
    // Inverting the app package itself lists its own resolved feature nodes
    // (`delu-pad feature "updater" (command-line)`); a forward listing hides them.
    let mut c = cargo();
    c.args([
        "tree", "-p", "delu-pad", "-e", "features", "-i", "delu-pad", "--prefix", "none",
    ])
    .args(extra);
    Ok(util::output(&mut c)?
        .lines()
        .any(|l| l.contains("delu-pad feature \"updater\"")))
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-updater");

    // 1. The manifest: `updater` is no default and no shipped feature forwards it.
    let text = util::read("apps/delu-pad/Cargo.toml")?;
    let doc: DocumentMut = text.parse()?;
    if default_closure(&doc).iter().any(|f| f == "updater") {
        report.bad("apps/delu-pad/Cargo.toml makes the updater feature a default feature");
    }
    if let Some(features) = doc.get("features").and_then(|f| f.as_table()) {
        for (name, value) in features.iter() {
            if name == "updater" {
                continue;
            }
            if value.as_array().is_some_and(|list| {
                list.iter()
                    .filter_map(|v| v.as_str())
                    .any(|f| f == "updater")
            }) {
                report.bad(format!(
                    "apps/delu-pad/Cargo.toml feature {name} turns on updater; a shipped build could carry it"
                ));
            }
        }
    }

    // 2. The shipped feature graphs: no `updater` feature node; the positive control
    //    proves the tree output really carries feature nodes.
    for set in SHIPPED_FEATURE_SETS {
        let joined = set.join(",");
        let extra: Vec<&str> = if set.is_empty() {
            Vec::new()
        } else {
            vec!["--features", &joined]
        };
        if updater_in_tree(&extra)? {
            report.bad(format!(
                "the shipped feature set [{joined}] resolves the updater feature"
            ));
        }
    }
    if !updater_in_tree(&["--features", "updater"])? {
        report
            .bad("sanity: --features updater shows no updater feature node (this check is stale)");
    }

    // 3. Scripts: only the named dev paths may pass the feature or its env switches,
    //    and release.sh's ad-hoc refusal must still be there.
    let root = util::root();
    let scripted = ["yml", "yaml", "sh", "ps1", "py"];
    for f in util::git_files(true, &["cicd", "scripts", "platforms"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !scripted.contains(&ext) || f.starts_with("cicd/.dagu/") {
            continue;
        }
        if UPDATER_FEATURE_OK.contains(&f.as_str()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| passes_updater(line) || passes_updater_env(line))
        {
            report.bad(format!(
                "{f}:{} passes the updater feature; only the dev paths in xtask/src/guard/updater.rs may",
                n + 1
            ));
        }
    }
    for (n, line) in util::read("justfile")?.lines().enumerate() {
        if passes_updater(line) || passes_updater_env(line) {
            report.bad(format!(
                "justfile:{} passes the updater feature; no justfile recipe may ship it",
                n + 1
            ));
        }
    }
    let release = util::read("scripts/release.sh")?;
    if !release.contains("WITH_UPDATER=1 needs SIGNING_IDENTITY=-") {
        report.bad("scripts/release.sh no longer restricts WITH_UPDATER=1 to ad-hoc dev packages");
    }
    let beta_mac = util::read("scripts/beta-mac.sh")?;
    if !beta_mac.contains("export WITH_UPDATER=0") {
        report.bad("scripts/beta-mac.sh no longer forces WITH_UPDATER=0 for shipped beta builds");
    }
    let web_build = util::read("platforms/web/build.sh")?;
    if !web_build.contains("${UPDATER:-}") {
        report.bad("platforms/web/build.sh no longer gates the updater feature behind UPDATER");
    }

    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::{passes_updater, passes_updater_env};

    #[test]
    fn finds_updater_in_every_feature_list_form() {
        for line in [
            "--features updater",
            "--features=updater",
            "-F updater",
            "-Fupdater",
            "--features beta,updater",
            "--features \"updater\"",
            "--all-features",
        ] {
            assert!(passes_updater(line), "{line}");
        }
        for line in [
            "--features beta",
            "--features dev-keys,perf-hud",
            "cargo build -p delu-pad",
            "# the updater feature stays off in shipped builds",
        ] {
            assert!(!passes_updater(line), "{line}");
        }
    }

    #[test]
    fn finds_the_env_switches() {
        assert!(passes_updater_env("WITH_UPDATER=1 scripts/release.sh"));
        assert!(passes_updater_env("FAST=1 UPDATER=1 build.sh"));
        assert!(!passes_updater_env("# WITH_UPDATER is off by default"));
        assert!(!passes_updater_env("export WITH_UPDATER=0"));
    }
}
