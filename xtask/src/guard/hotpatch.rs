//! `guard no-hotpatch`: the dev-only `hotpatch` feature (subsecond, `dx serve --hot-patch`)
//! cannot reach a release or CI build, and no dev-only feature of the app is a default one.
//! It is allowed in scripts/mac-hot.sh, the justfile's hot recipe and docs only.
//! See docs/research/research-hot-reload.md.
//!
//! The `personal` feature (a baked provider key for the owner's personal builds,
//! scripts/linux-personal.sh and scripts/android-build.sh --personal) is in the same list: it must
//! never be a default feature, so a release or CI graph can never carry the key.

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
    "personal",
];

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
    let default: Vec<String> = doc["features"]["default"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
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
