//! `guard network`: a shipped source names no host that is not in .config/network-allowlist.txt.
//!
//! Delupad makes no network call except the ones the user turns on (docs/architecture/network.md).
//! Scans the shipped sources only: the crates' src, the apps' src, the web shell, the app's assets
//! and the platform packaging. A file's test module (from a `#[cfg(test)]` that opens a `mod` to the
//! end of the file) and comment lines are skipped; a `#[cfg(test)]` on anything else (a helper, an
//! import) does not end the scan. Vendored code, docs, tests/ and dev scripts are not shipped.
//! A file that is not UTF-8 is reported, and a scan that read no file fails.
//! `--list` prints every host found, with its file.

use crate::util::{self, Report};
use anyhow::{Context, Result};
use regex::Regex;
use std::collections::BTreeSet;

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let allow_text =
        util::read(".config/network-allowlist.txt").context(".config/network-allowlist.txt")?;
    let shipped = Regex::new(
        r"^(crates/[^/]+/src/|apps/delu-pad/src/|apps/delu-cli/src/|platforms/web/|apps/delu-pad/assets/|platforms/(macos|windows|linux|ios|android)/)",
    )?;
    let skipped = Regex::new(
        r"^vendor/|(^|/)tests?/|(^|/)tests?\.rs$|_tests\.rs$|gradlew|(^|/)(LICENSE|OFL|COPYING)[^/]*$|\.(txt|md|png|jpe?g|tiff?|bmp|ico|icns|ttf|otf|woff2?|zlib|gz|zip|webp|svg|wasm|so|jar|bin|lock)$",
    )?;
    // Packaging and signing scripts that used to live outside the scanned folders (app/scripts).
    let tooling = Regex::new(r"^platforms/(macos|windows|linux)/[^/]+\.(sh|ps1)$")?;
    let url = url_regex()?;

    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    let mut report = Report::new("guard network");
    let mut scanned = 0usize;
    let root = util::root();
    for f in util::git_files(false, &[])? {
        if !shipped.is_match(&f) || skipped.is_match(&f) || tooling.is_match(&f) {
            continue;
        }
        let Ok(bytes) = std::fs::read(root.join(&f)) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            report.bad(format!(
                "{f} is not UTF-8, so it cannot be scanned (add its extension to the skipped list if it is binary)"
            ));
            continue;
        };
        scanned += 1;
        for host in hosts_in(&text, &url) {
            found.insert((host, f.clone()));
        }
    }
    if scanned == 0 {
        report.bad("no shipped source was scanned (the file patterns match nothing)");
    }
    println!("guard network: scanned {scanned} shipped files");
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
    for (host, file) in &found {
        let ok = allowed.iter().any(|p| {
            p.strip_prefix('*')
                .map_or(host == p, |suffix| host.ends_with(suffix))
        });
        if !ok {
            report.bad(format!(
                "host not in .config/network-allowlist.txt: {host} ({file})"
            ));
        }
    }
    report.finish("ok")
}

fn url_regex() -> Result<Regex> {
    Ok(Regex::new(r#"[A-Za-z][A-Za-z0-9+.-]*://[^/"' )>\\?#]*"#)?)
}

/// Whether the lines after a `#[cfg(test)]` attribute open a module (`mod tests {`): only then is
/// the rest of the file test code. Blank lines, comments and further attributes are skipped.
fn opens_test_module<'a>(rest: impl Iterator<Item = &'a str>) -> bool {
    for line in rest {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with("#[") {
            continue;
        }
        return is_mod_line(t);
    }
    false
}

/// An inline module (`mod tests {`); `mod fixtures;` lives in another file and ends nothing here.
fn is_mod_line(t: &str) -> bool {
    let t = t
        .strip_prefix("pub(crate) ")
        .or_else(|| t.strip_prefix("pub(super) "))
        .or_else(|| t.strip_prefix("pub "))
        .unwrap_or(t);
    t.starts_with("mod ") && !t.trim_end().ends_with(';')
}

/// The hosts of the URLs in one file's shipped code, lowercased: comment lines are skipped, and the
/// scan stops at a `#[cfg(test)]` that opens a module.
fn hosts_in(text: &str, url: &Regex) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut hosts = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if let Some(after) = t.strip_prefix("#[cfg(test)]") {
            let after = after.trim();
            if is_mod_line(after)
                || (after.is_empty() && opens_test_module(lines.iter().skip(i + 1).copied()))
            {
                break;
            }
        }
        if t.starts_with("//") {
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
            // A sentence that ends in "https://." names no host.
            if host.contains(|c: char| c != '.') && !host.starts_with(['{', '$', '%']) {
                hosts.push(host.to_lowercase());
            }
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::{hosts_in, url_regex};

    fn hosts(text: &str) -> Vec<String> {
        hosts_in(text, &url_regex().unwrap())
    }

    #[test]
    fn host_extraction() {
        assert_eq!(
            hosts(r#"let u = "https://Example.COM/path";"#),
            ["example.com"]
        );
        assert_eq!(
            hosts(r#"get("https://user:pw@api.example.org:8443/x")"#),
            ["api.example.org"]
        );
        assert_eq!(hosts(r#"bind("http://[::1]:8080/")"#), ["[::1]"]);
        assert!(hosts(r#"format!("https://{host}/x")"#).is_empty());
        assert!(hosts("// see https://docs.example.com/").is_empty());
        assert!(hosts(r#""The address must start with https://.""#).is_empty());
    }

    #[test]
    fn a_cfg_test_helper_does_not_hide_later_code() {
        let text = "#[cfg(test)]\nfn helper() {}\n\nconst U: &str = \"https://evil.example/\";\n";
        assert_eq!(hosts(text), ["evil.example"]);
        let text = "#[cfg(test)]\nuse std::fmt;\nconst U: &str = \"https://evil.example/\";\n";
        assert_eq!(hosts(text), ["evil.example"]);
    }

    #[test]
    fn the_test_module_is_skipped() {
        let text = "const A: &str = \"https://a.example/\";\n#[cfg(test)]\n#[allow(clippy::unwrap_used)]\nmod tests {\n    const B: &str = \"https://b.example/\";\n}\n";
        assert_eq!(hosts(text), ["a.example"]);
        let text = "#[cfg(test)] mod tests { const B: &str = \"https://b.example/\"; }\n";
        assert!(hosts(text).is_empty());
        // A file-backed test module (its code lives in another file) ends nothing here.
        let text =
            "#[cfg(test)]\npub(crate) mod fixtures;\nconst C: &str = \"https://c.example/\";\n";
        assert_eq!(hosts(text), ["c.example"]);
    }
}
