//! `guard version`: every copy of the version equals `[workspace.package].version` of the root
//! Cargo.toml (docs/spec/VERSIONING.md, section 3). The scripts/version.sh `check` command calls this.

use crate::util::{self, Report};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::collections::BTreeSet;
use toml_edit::DocumentMut;

/// Entry point.
pub fn run() -> Result<()> {
    let root = util::workspace_manifest()?;
    let v = root["workspace"]["package"]["version"]
        .as_str()
        .context("Cargo.toml: no [workspace.package] version")?
        .to_string();
    let semver =
        Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-beta\.[1-9][0-9]*)?$")?;
    if !semver.is_match(&v) {
        bail!("'{v}' is not X.Y.Z or X.Y.Z-beta.N (the forms a release can take)");
    }
    let mut report = Report::new("guard version");
    let mut ours: BTreeSet<String> = BTreeSet::new();
    let mut manifests: Vec<String> = Vec::new();
    for dir in ["crates", "apps"] {
        for entry in std::fs::read_dir(util::root().join(dir))?.flatten() {
            let rel = format!("{dir}/{}/Cargo.toml", entry.file_name().to_string_lossy());
            if util::root().join(&rel).exists() {
                manifests.push(rel);
            }
        }
    }
    manifests.push("xtask/Cargo.toml".into());
    manifests.sort();
    for rel in &manifests {
        let doc: DocumentMut = util::read(rel)?.parse()?;
        if let Some(name) = doc["package"]["name"].as_str() {
            ours.insert(name.to_string());
        }
        // The workspace crates inherit the version rather than type it.
        let inherits = doc["package"]["version"]
            .get("workspace")
            .and_then(|w| w.as_bool())
            == Some(true);
        if !inherits {
            report.bad(format!("{rel} does not use version.workspace = true"));
        }
    }
    // The web test crate is its own workspace: it types the version.
    let web_test = "crates/delu-llm/web-test/Cargo.toml";
    let doc: DocumentMut = util::read(web_test)?.parse()?;
    if let Some(name) = doc["package"]["name"].as_str() {
        ours.insert(name.to_string());
    }
    if doc["package"]["version"].as_str() != Some(v.as_str()) {
        report.bad(format!(
            "{web_test} has {:?}, the source (Cargo.toml) has {v}",
            doc["package"]["version"].as_str()
        ));
    }
    for lock in ["Cargo.lock", "crates/delu-llm/web-test/Cargo.lock"] {
        let Ok(text) = util::read(lock) else { continue };
        let doc: DocumentMut = text.parse()?;
        let Some(packages) = doc.get("package").and_then(|p| p.as_array_of_tables()) else {
            continue;
        };
        for p in packages {
            let name = p.get("name").and_then(|n| n.as_str()).unwrap_or_default();
            if ours.contains(name)
                && p.get("source").is_none()
                && p.get("version").and_then(|x| x.as_str()) != Some(v.as_str())
            {
                report.bad(format!(
                    "{lock} ({name}) has {:?}, the source (Cargo.toml) has {v}",
                    p.get("version").and_then(|x| x.as_str())
                ));
            }
        }
    }
    let iss = util::read("platforms/windows/delu-pad.iss")?;
    let define = format!("#define AppVersion \"{v}\"");
    if !iss.lines().any(|l| l.trim_start() == define) {
        report.bad(format!(
            "platforms/windows/delu-pad.iss does not define AppVersion as {v}"
        ));
    }
    // Android: Gradle takes the version from -P properties; a typed literal would be a second source.
    let gradle = util::read("platforms/android/app/build.gradle.kts")?;
    let typed = Regex::new(r#"(?m)^\s*version(Name|Code)\s*=\s*("|[0-9])"#)?;
    if typed.is_match(&gradle) {
        report.bad("platforms/android/app/build.gradle.kts types a versionName or versionCode; it must read -PdeluVersionName and -PdeluVersionCode");
    }
    if !(gradle.contains("deluVersionName") && gradle.contains("deluVersionCode")) {
        report.bad("platforms/android/app/build.gradle.kts does not read deluVersionName and deluVersionCode");
    }
    for script in ["scripts/android-build.sh", "scripts/mac-app.sh"] {
        if !util::read(script)?.contains("version.sh") {
            report.bad(format!(
                "{script} does not take its version from scripts/version.sh"
            ));
        }
    }
    report.finish(&format!("version {v}: no drift ({} manifests, the lock files, the Windows installer, Gradle and the bundle scripts)", manifests.len() + 1))
}
