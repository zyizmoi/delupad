//! `guard network`: a shipped source names no host that is not in cicd/network-allowlist.txt.
//!
//! Delu Pad makes no network call except the ones the user turns on (docs/architecture/network.md).
//! Scans the shipped sources only: the crates' src, the apps' src, the web shell, the app's assets
//! and the platform packaging. Test code (from the first `#[cfg(test)]` line of a file) and comment
//! lines are skipped; vendored code, docs, tests/ and dev scripts are not shipped.
//! `--list` prints every host found, with its file.

use crate::util::{self, Report};
use anyhow::{Context, Result};
use regex::Regex;
use std::collections::BTreeSet;

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let allow_text =
        util::read("cicd/network-allowlist.txt").context("cicd/network-allowlist.txt")?;
    let shipped = Regex::new(
        r"^(crates/[^/]+/src/|apps/delu-pad/src/|apps/delu-cli/src/|platforms/web/|apps/delu-pad/assets/|platforms/(macos|windows|linux|ios|android)/)",
    )?;
    let skipped = Regex::new(
        r"^vendor/|(^|/)tests?/|(^|/)tests?\.rs$|_tests\.rs$|gradlew|(^|/)(LICENSE|OFL|COPYING)[^/]*$|\.(txt|md|png|jpe?g|tiff?|bmp|ico|icns|ttf|otf|woff2?|zlib|gz|zip|webp|svg|wasm|so|jar|bin|lock)$",
    )?;
    // Packaging and signing scripts that used to live outside the scanned folders (app/scripts).
    // A container build file is packaging tooling too: its base image and rustup URL are not
    // hosts the app can reach (scripts/linux-personal.sh builds the personal Linux package).
    let tooling = Regex::new(
        r"^platforms/(macos|windows|linux)/[^/]+\.(sh|ps1)$|^platforms/linux/Dockerfile(\..+)?$",
    )?;
    let url = Regex::new(r#"[A-Za-z][A-Za-z0-9+.-]*://[^/"' )>\\?#]*"#)?;

    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    let root = util::root();
    for f in util::git_files(false, &[])? {
        if !shipped.is_match(&f) || skipped.is_match(&f) || tooling.is_match(&f) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        for line in text.lines() {
            if line.contains("#[cfg(test)]") {
                break;
            }
            if line.trim_start().starts_with("//") {
                continue;
            }
            for m in url.find_iter(line) {
                let mut u = m
                    .as_str()
                    .split_once("://")
                    .map_or("", |(_, r)| r)
                    .to_string();
                if let Some((_, host)) = u.split_once('@') {
                    u = host.to_string();
                }
                let host = if u.starts_with('[') {
                    u.split_once(']')
                        .map_or(u.clone(), |(h, _)| format!("{h}]"))
                } else {
                    u.split(':').next().unwrap_or("").to_string()
                };
                if !host.is_empty() && !host.starts_with(['{', '$', '%']) {
                    found.insert((host.to_lowercase(), f.clone()));
                }
            }
        }
    }
    if args.iter().any(|a| a == "--list") {
        for (h, f) in &found {
            println!("{h}\t{f}");
        }
        return Ok(());
    }
    let allowed: Vec<String> = allow_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_lowercase)
        .collect();
    let mut report = Report::new("guard network");
    for (host, file) in &found {
        let ok = allowed.iter().any(|p| {
            p.strip_prefix('*')
                .map_or(host == p, |suffix| host.ends_with(suffix))
        });
        if !ok {
            report.bad(format!(
                "host not in cicd/network-allowlist.txt: {host} ({file})"
            ));
        }
    }
    report.finish("ok")
}
