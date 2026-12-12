//! `guard no-perf-hud`: the dev-only Perf HUD (feature `perf-hud`, apps/delu-pad/src/perf_hud.rs)
//! cannot reach a release or CI build.
//!
//! The panel is on in every dev recipe: scripts/mac-dev.sh (`just dev`, `mac`, `dev-release`,
//! `dev-demo`), scripts/mac-hot.sh (`just hot`), scripts/web-dev.sh (`just web`, `web-demo`,
//! `web-ai`, through `PERF_HUD=1`), scripts/android-build.sh (the debug APKs of `just android` and
//! `just apk`) and scripts/linux-personal.sh. The feature is not a default, no CI file names it,
//! and only those scripts may pass it.

use crate::util::{self, Report, cargo};
use anyhow::Result;
use toml_edit::DocumentMut;

/// Files allowed to name the feature in code, with the words a line that names it must carry (any
/// one is enough). `debug` and `personal` keep the Android switches in dev variants; `PERF_HUD`
/// keeps the web build and the Android check opt-in.
const DEV_PASSING: &[(&str, &[&str])] = &[
    ("scripts/mac-dev.sh", &[]),
    ("scripts/mac-hot.sh", &[]),
    ("platforms/web/build.sh", &["PERF_HUD"]),
    ("scripts/android-build.sh", &["debug", "personal"]),
    ("scripts/android-check.sh", &["PERF_HUD"]),
    ("scripts/linux-personal.sh", &[]),
    // The owner-run test of the feature-gated render tests (repo review A16-01); it builds no artefact.
    ("scripts/test-dev-features.sh", &[]),
];

/// Every dev path that must still carry the panel, so this guard cannot pass on a vanished
/// feature: (file, word on its build line, recipe or recipes it is for).
const DEV_PATHS: &[(&str, &str, &str)] = &[
    (
        "scripts/mac-dev.sh",
        "perf-hud",
        "just dev, mac, dev-release, dev-demo",
    ),
    ("scripts/mac-hot.sh", "perf-hud", "just hot"),
    (
        "scripts/web-dev.sh",
        "PERF_HUD=1",
        "just web, web-demo, web-ai",
    ),
    (
        "scripts/android-build.sh",
        "perf-hud",
        "just android, apk (debug)",
    ),
    (
        "scripts/linux-personal.sh",
        "perf-hud",
        "just linux-personal",
    ),
];

/// The only files that may read or set the web build's `PERF_HUD` switch: the quick build reads
/// it, the web dev script sets it, and the Android check takes it by hand. Release and CI scripts
/// never do.
const PERF_HUD_ENV: &[&str] = &[
    "platforms/web/build.sh",
    "scripts/web-dev.sh",
    "scripts/android-check.sh",
];

/// A code line that names the feature (a comment does not count).
fn names_feature(line: &str) -> bool {
    let line = line.trim_start();
    !line.starts_with('#') && line.contains("perf-hud")
}

fn render_counts(features: &[&str]) -> Result<bool> {
    let mut c = cargo();
    c.args([
        "tree", "-p", "delu-pad", "-e", "features", "-i", "gpui", "--prefix", "none",
    ])
    .args(features);
    Ok(util::output(&mut c)?.contains("gpui feature \"render-counts\""))
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-perf-hud");

    // 1. Opt-in only: a release graph gets the panel by default otherwise. The feature must also
    // still turn on the frame counters the overlay draws from (vendor patch 0099).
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
    if default.iter().any(|f| f == "perf-hud") {
        report.bad("apps/delu-pad/Cargo.toml makes perf-hud a default feature");
    }
    // No other feature may pull it in either: a release that turns on some dev helper would then
    // carry the panel without naming it.
    if let Some(features) = doc["features"].as_table() {
        for (name, value) in features.iter() {
            if name == "perf-hud" {
                continue;
            }
            let pulls = value
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("perf-hud")));
            if pulls {
                report.bad(format!(
                    "apps/delu-pad/Cargo.toml: feature {name} pulls in perf-hud"
                ));
            }
        }
    }
    let wired = doc["features"]["perf-hud"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("gpui/render-counts")));
    if !wired {
        report.bad("apps/delu-pad/Cargo.toml: perf-hud no longer enables gpui/render-counts");
    }
    if render_counts(&[])? {
        report.bad("the default app graph enables gpui/render-counts, so a release carries the HUD's counters");
    }
    if !render_counts(&["--features", "perf-hud"])? {
        report.bad(
            "sanity: --features perf-hud does not enable gpui/render-counts (this check is stale)",
        );
    }

    // 2. Only the dev scripts may name the feature, and the Android paths keep their gate. CI
    // files must never name it: a CI graph is not a dev build.
    let root = util::root();
    let mut files = util::git_files(true, &["cicd", "scripts", "platforms"])?;
    files.push("justfile".into());
    for f in files {
        let ext = f.rsplit('.').next().unwrap_or_default();
        let scripted = ["yml", "yaml", "sh", "ps1", "py", "justfile"].contains(&ext);
        if !scripted || f.starts_with("cicd/.dagu/") {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        let ci = f.starts_with("cicd/") || f == "justfile";
        for (n, line) in body.lines().enumerate() {
            let code = !line.trim_start().starts_with('#');
            // The guard's own CI step, recipe and name say "no-perf-hud"; those lines are not uses.
            if line.contains("no-perf-hud") {
                continue;
            }
            if ci && code && line.contains("PERF_HUD") {
                report.bad(format!(
                    "{f}:{} uses the Perf HUD switch in a CI or release file",
                    n + 1
                ));
            }
            if !names_feature(line) {
                continue;
            }
            let Some((_, gates)) = DEV_PASSING.iter().find(|(file, _)| *file == f) else {
                report.bad(format!(
                    "{f}:{} names the perf-hud feature; only the dev scripts may",
                    n + 1
                ));
                continue;
            };
            if !gates.is_empty() && !gates.iter().any(|gate| line.contains(gate)) {
                report.bad(format!(
                    "{f}:{} names perf-hud without its {} gate",
                    n + 1,
                    gates.join(" or ")
                ));
            }
        }
        if ext != "justfile"
            && !ci
            && line_has(&body, "PERF_HUD")
            && !PERF_HUD_ENV.contains(&f.as_str())
        {
            report.bad(format!(
                "{f} reads or sets PERF_HUD; only the quick web build, scripts/web-dev.sh and \
                 the Android check may"
            ));
        }
    }

    // 3. The dev recipes must still carry the panel: a renamed or dropped flag would otherwise
    // leave this guard green while `just web` ships without the overlay.
    for (f, marker, recipes) in DEV_PATHS {
        let text = util::read(f)?;
        if !line_has(&text, marker) {
            report.bad(format!("{f} no longer passes {marker} ({recipes})"));
        }
    }
    if !line_has(&util::read("platforms/web/build.sh")?, "PERF_HUD") {
        report.bad("platforms/web/build.sh no longer honours PERF_HUD for quick builds");
    }
    report.finish("ok")
}

/// Whether any code (not comment) line of `text` contains `needle`.
fn line_has(text: &str, needle: &str) -> bool {
    text.lines()
        .any(|l| !l.trim_start().starts_with('#') && l.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::{line_has, names_feature};

    #[test]
    fn comments_do_not_count_as_uses() {
        assert!(names_feature("cargo build --features dev-keys,perf-hud"));
        // The web switch is a different token and a different check.
        assert!(!names_feature("  FAST=1 PERF_HUD=1 build.sh"));
        assert!(!names_feature("# perf-hud is on in every dev build"));
        assert!(!names_feature("  # --features perf-hud"));
        assert!(!names_feature("cargo build --features dev-keys"));
    }

    #[test]
    fn env_marker_ignores_comments() {
        assert!(line_has("FAST=1 PERF_HUD=1 build.sh", "PERF_HUD"));
        assert!(!line_has(
            "# PERF_HUD is the quick build's switch",
            "PERF_HUD"
        ));
    }
}
