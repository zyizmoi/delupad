//! `guard no-dev-keys [--web] [files...]`: a release build has no trace of the dev-key reader
//! (crates/delu-native, dev_keys.rs) or of the web build's dev-proxy entries.
//!
//! 1. A debug build of delu-native with the dev-keys feature contains the reader (so the check
//!    below can fail at all).
//! 2. A release build of delu-native with the dev-keys feature on contains none of it: the reader
//!    is behind cfg(debug_assertions).
//! 3. Any files given (a release app or evals build, a release web .wasm) contain none of the
//!    dev-key strings and none of the dev-proxy strings.
//! 4. With `--web`: the app's wasm built as the release web build is (web profile, no dev-proxy
//!    feature) contains none of them, and the same wasm built with dev-proxy (the FAST build)
//!    contains them. Slow: two wasm builds of the app.

use crate::util::{self, Report, cargo};
use anyhow::{Context, Result};
use std::path::Path;

const NEEDLES: &[&str] = &["delu-pad-dev", "find-generic-password"];
/// The web build's "via dev proxy" providers: their label and the proxy's address.
const PROXY_NEEDLES: &[&str] = &["dev proxy", "127.0.0.1:8830", "scripts/dev-proxy"];

fn has(file: &Path, needle: &str) -> Result<bool> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    Ok(bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
}

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let web = args.iter().any(|a| a == "--web");
    let mut report = Report::new("guard no-dev-keys");
    let meta = util::output(cargo().args(["metadata", "--format-version", "1", "--no-deps"]))?;
    let meta: serde_json::Value = serde_json::from_str(&meta)?;
    let target = std::path::PathBuf::from(
        meta["target_directory"]
            .as_str()
            .context("no target_directory")?,
    );

    println!("== debug build with dev-keys (the reader must be there)");
    util::run(cargo().args(["build", "-q", "-p", "delu-native", "--features", "dev-keys"]))?;
    let dbg = target.join("debug/libdelu_native.rlib");
    for n in NEEDLES {
        if !has(&dbg, n)? {
            report.bad(format!(
                "the debug build does not contain '{n}', so this check proves nothing"
            ));
        }
    }
    println!("== release build with dev-keys (the reader must be gone)");
    util::run(cargo().args([
        "build",
        "-q",
        "-p",
        "delu-native",
        "--features",
        "dev-keys",
        "--release",
    ]))?;
    let rel = target.join("release/libdelu_native.rlib");
    for n in NEEDLES {
        if has(&rel, n)? {
            report.bad(format!("the release build contains '{n}'"));
        }
    }
    for bin in args.iter().filter(|a| !a.starts_with("--")) {
        println!("== {bin}");
        for n in NEEDLES.iter().chain(PROXY_NEEDLES) {
            if has(Path::new(bin), n)? {
                report.bad(format!("{bin} contains '{n}'"));
            }
        }
    }
    if web {
        println!("== web: release profile with dev-proxy (the entries must be there)");
        util::run(cargo().args([
            "build",
            "-q",
            "--locked",
            "--profile",
            "release",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "delu-pad",
            "--bin",
            "delu-pad",
            "--features",
            "dev-proxy",
        ]))?;
        let fast = target.join("wasm32-unknown-unknown/release/delu-pad.wasm");
        for n in PROXY_NEEDLES {
            if !has(&fast, n)? {
                report.bad(format!(
                    "the dev-proxy wasm does not contain '{n}', so this check proves nothing"
                ));
            }
        }
        println!(
            "== web: the release web profile, as scripts/web-build.sh builds it (the entries must be gone)"
        );
        util::run(cargo().args([
            "build",
            "-q",
            "--locked",
            "--profile",
            "web",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "delu-pad",
            "--bin",
            "delu-pad",
        ]))?;
        let rel_wasm = target.join("wasm32-unknown-unknown/web/delu-pad.wasm");
        for n in NEEDLES.iter().chain(PROXY_NEEDLES) {
            if has(&rel_wasm, n)? {
                report.bad(format!("the release web wasm contains '{n}'"));
            }
        }
    }
    report.finish("release builds carry no dev-key reader and no dev-proxy entries")
}
