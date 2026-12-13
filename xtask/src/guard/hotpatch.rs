//! `guard no-hotpatch`: the dev-only `hotpatch` feature (subsecond, `dx serve --hot-patch`)
//! cannot reach a release or CI build, and no dev-only feature of the app is a default one.
//! It is allowed in scripts/mac-hot.sh, the justfile's hot recipe and docs only.
//! See docs/research/research-hot-reload.md.
//!
//! The `personal` feature (a baked provider key for the owner's personal builds,
//! scripts/linux-personal.sh and scripts/android-build.sh --personal) is in the same list: it must
//! never be a default feature, so a release or CI graph can never carry the key. No CI, release
//! script or justfile release recipe may pass it either; only the personal build scripts may.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

/// Features of delu-pad that must stay out of the default, release and web graphs.
const DEV_FEATURES: &[&str] = &[
    "dev-keys",
    "dev-proxy",
    "dev-seed",
    "debug-api",
    "hotpatch",
    "devtools",
    "perf-hud",
    "trace-slices",
    "personal",
    // The updater is built but shipped off until Developer ID signing (guard no-updater
    // proves the shipped graphs; listed here so it can never become a default feature).
    "updater",
];

/// The only files allowed to pass the `personal` feature to cargo: the personal Linux build (host
/// and container) and the Android script's `--personal` path. Everything else would bake a live key
/// into an artifact that CI or a release can publish.
const PERSONAL_FEATURE_OK: &[&str] = &[
    "scripts/android-build.sh",
    "scripts/linux-personal.sh",
    "scripts/linux-personal-container.sh",
];

/// True when a line passes `personal` to cargo: through `--features` or its short form `-F`, in any
/// of the forms used in scripts (`--features personal`, `--features=personal`, `-F personal`,
/// `-Fpersonal`, `--features perf-hud,personal`, quoted), or by `--all-features`, which turns it on
/// too.
fn passes_personal(line: &str) -> bool {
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
            .any(|f| f.trim_matches(['"', '\'']) == "personal")
        {
            return true;
        }
    }
    false
}

/// Every feature of the manifest that `default` turns on, following the feature table (a feature
/// that lists another local feature turns it on too). `dep/feature` and `dep:x` entries are not
/// local features and are not followed.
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

fn tree(extra: &[&str]) -> Result<String> {
    let mut c = cargo();
    c.args([
        "tree",
        "-p",
        "delu-pad",
        "-e",
        "normal,build",
        "--prefix",
        "none",
    ])
    .args(extra);
    util::output(&mut c)
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-hotpatch");

    // 1. No dev-only feature is a default feature of the app; gpui's hot-reload only comes through hotpatch.
    let text = util::read("apps/delu-pad/Cargo.toml")?;
    let doc: DocumentMut = text.parse()?;
    // The default set as cargo resolves it: a default feature that turns on another one carries it.
    let default = default_closure(&doc);
    for f in DEV_FEATURES {
        if default.iter().any(|d| d == f) {
            report.bad(format!(
                "apps/delu-pad/Cargo.toml makes the dev-only feature {f} a default feature"
            ));
        }
    }
    if default.iter().any(|d| d.contains("hot")) {
        report.bad("apps/delu-pad/Cargo.toml turns hotpatch or hot-reload on by default");
    }
    for (n, line) in text.lines().enumerate() {
        if line.contains("hot-reload")
            && !line.starts_with("hotpatch = ")
            && !line.trim_start().starts_with('#')
        {
            report.bad(format!(
                "apps/delu-pad/Cargo.toml:{} enables gpui/hot-reload outside the hotpatch feature",
                n + 1
            ));
        }
    }

    // 2. No CI, release, packaging or build script names it (mac-hot.sh may; CI lines naming this guard are not uses).
    let root = util::root();
    let scripted = ["yml", "yaml", "sh", "ps1", "py"];
    for f in util::git_files(true, &["cicd", "scripts", "platforms"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !scripted.contains(&ext) || f == "scripts/mac-hot.sh" || f.starts_with("cicd/.dagu/") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        let uses = text.lines().any(|l| {
            ["hotpatch", "hot-patch", "hot-reload", "subsecond"]
                .iter()
                .any(|n| l.contains(n))
                && !l.contains("guard no-hotpatch")
        });
        if uses {
            report.bad(format!("{f} mentions the hotpatch feature"));
        }
    }

    // 2b. Only the personal build scripts may pass `--features personal`; CI, release scripts and
    // the justfile must never bake a key into an artifact. The personal files are allowlisted above.
    for f in util::git_files(true, &["cicd", "scripts", "platforms"])? {
        let ext = f.rsplit('.').next().unwrap_or_default();
        if !scripted.contains(&ext)
            || f.starts_with("cicd/.dagu/")
            || PERSONAL_FEATURE_OK.contains(&f.as_str())
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        if let Some((n, _)) = text
            .lines()
            .enumerate()
            .find(|(_, line)| passes_personal(line))
        {
            report.bad(format!(
                "{f}:{} passes the personal feature; only the personal build scripts may",
                n + 1
            ));
        }
    }
    for (n, line) in util::read("justfile")?.lines().enumerate() {
        if passes_personal(line) {
            report.bad(format!(
                "justfile:{} passes the personal feature; no justfile recipe may release it",
                n + 1
            ));
        }
    }

    // 3. The default dependency graph has no subsecond; the feature graph does (so the check is not vacuous).
    if tree(&[])?.lines().any(|l| l.starts_with("subsecond ")) {
        report.bad("subsecond is in the app's default dependency graph");
    }
    if !tree(&["--features", "hotpatch"])?
        .lines()
        .any(|l| l.starts_with("subsecond "))
    {
        report.bad("sanity: --features hotpatch has no subsecond (this check is stale)");
    }
    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::passes_personal;

    #[test]
    fn finds_personal_in_every_feature_list_form() {
        for line in [
            "cargo build --features personal",
            "cargo build --features=personal",
            "cargo build --features=personal,perf-hud",
            "cargo build --features personal,perf-hud",
            "cargo build --features perf-hud,personal",
            "cargo build --features \"perf-hud,personal\"",
            "cargo build --features 'personal'",
            "cargo ndk build --features dev-keys,personal --lib",
            "cargo build -F personal",
            "cargo build -Fpersonal",
            "cargo build -F perf-hud,personal",
            "cargo build --release --all-features",
        ] {
            assert!(passes_personal(line), "missed: {line}");
        }
    }

    #[test]
    fn the_default_set_is_followed_through_other_features() {
        let doc: toml_edit::DocumentMut = "[features]\ndefault = [\"fast\"]\nfast = [\"gpui/x\", \"dev-keys\"]\ndev-keys = [\"delu-native/dev-keys\"]\npersonal = []\n"
            .parse()
            .unwrap();
        let closure = super::default_closure(&doc);
        assert!(closure.iter().any(|f| f == "dev-keys"), "{closure:?}");
        assert!(!closure.iter().any(|f| f == "personal"), "{closure:?}");
    }

    #[test]
    fn other_feature_lists_pass() {
        for line in [
            "cargo build --features dev-keys,perf-hud",
            "cargo build --features perf-hud",
            "cargo build --features dev-proxy,dev-seed,debug-api",
            "personal builds are the two scripts",
            "cargo build --features",
            "# --features is not a pass",
            "cargo build -F perf-hud",
            "lsof -nP -d cwd -Fn",
        ] {
            assert!(!passes_personal(line), "false positive: {line}");
        }
    }
}
