//! `guard no-dev-keys [--web] [files...]`: a release build has no trace of the dev-key reader
//! (crates/delu-native, dev_keys.rs), no baked personal-build key (app feature `personal`) and no
//! web build dev-proxy entries.
//!
//! 1. A debug build of delu-native with the dev-keys feature contains the reader (so the check
//!    below can fail at all).
//! 2. A release build of delu-native with the dev-keys feature on contains none of it: the reader
//!    is behind cfg(debug_assertions).
//! 3. Any files given (a release app or evals build, a release web .wasm) contain none of the
//!    dev-key strings, none of the personal-build markers and none of the dev-proxy strings.
//! 4. With `--web`: the app's wasm built as the release web build is (web profile, no dev-proxy
//!    feature) contains none of them (the reader's dev-only `delu-reader …` console lines
//!    included: they compile out without the `debug-api` feature), and the same wasm built
//!    with dev-proxy (the FAST build) contains the proxy entries. A third build with `debug-api`
//!    is the positive control for the debug needle. Slow: three wasm builds of the app, unless
//!    `--web-built` says they exist already (the CI
//!    builds them in app-web and web-release: target/wasm32-unknown-unknown/{release,web}/delu-pad.wasm) and
//!    only the scan runs (the positive control is then skipped).
//! 5. `--no-build` skips steps 1 and 2 and only scans the files given (the release DAGs run it on the
//!    packaged artifacts: dist/delu-web, the APK, the .app binary, the Linux tarball's binaries). With
//!    no file given (and no `--web`) it fails: a scan of nothing proves nothing. `--debug-api` also
//!    fails on the web page's `window.__delu` debug API (cicd/release-web.yaml passes it on dist/delu-web).
//! 6. In every mode, the app's manifest: delu-pad's `dev-keys` feature must not enable
//!    delu-native's reader, so no app build (a debug one included) can read the dev keychain.
//!    The reader stays for the dev proxy and the live test crates, on their own side.
//!
//! The personal markers have no positive control here: proving them present needs a personal build,
//! which bakes the owner's key and is never built by a gate.

use crate::util::{self, Report, cargo};
use anyhow::{Context, Result};
use std::path::Path;
use toml_edit::DocumentMut;

/// The dev-key reader in delu-native: its service name and the macOS tool it runs.
const DEV_NEEDLES: &[&str] = &["delu-pad-dev", "find-generic-password"];
/// A personal build (app feature `personal`) bakes a provider key into the binary. These strings
/// are compiled only with that feature: the Settings label and the marker build.rs emits. A release
/// artifact that carries them has a baked key and must never ship.
const PERSONAL_NEEDLES: &[&str] = &[
    "Built into this personal build",
    "delu-personal-build-marker",
];
/// The Linux reader's tool name. It is compiled in on Linux only, so a macOS debug build cannot prove it
/// is there; it must still be absent from every release artifact and from the release delu-native rlib.
const LINUX_NEEDLES: &[&str] = &["secret-tool"];
/// The web page's debug API (apps/delu-pad/src/delu_reader/debug.rs) and the reader's dev-only
/// console lines (glue.rs `reader_dbg!`, compiled out without wasm+`debug-api`). Scanned on
/// given files with `--debug-api`.
const DEBUG_API_NEEDLES: &[&str] = &["__delu", "delu-reader "];
/// The reader's dev-only console lines alone: the release web wasm is scanned for this one
/// (`__delu` would false-positive on the shipped `__deluInput`/`__deluMark` bridges).
const READER_DBG_NEEDLE: &str = "delu-reader ";
/// The web build's "via dev proxy" providers: their label, launcher and Jev route. A port is no longer a marker:
/// `web-ai.sh` builds one page per `PROXY_PORT`, and a release build must carry none of this surface.
const PROXY_NEEDLES: &[&str] = &["dev proxy", "scripts/dev-proxy", "/opencode-go/systemone"];

/// True when delu-pad's `dev-keys` feature enables delu-native (the dev-key reader). An
/// unparseable manifest counts as linked, so the guard fails loud instead of passing blind.
fn app_flag_links_dev_reader(manifest: &str) -> bool {
    let Ok(doc) = manifest.parse::<DocumentMut>() else {
        return true;
    };
    let Some(features) = doc.get("features").and_then(|f| f.as_table()) else {
        return false;
    };
    let Some(list) = features.get("dev-keys").and_then(|v| v.as_array()) else {
        return false;
    };
    list.iter()
        .filter_map(|v| v.as_str())
        .any(|entry| entry.contains("delu-native"))
}

fn has(file: &Path, needle: &str) -> Result<bool> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    Ok(bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
}

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let web = args.iter().any(|a| a == "--web");
    let no_build = args.iter().any(|a| a == "--no-build");
    let debug_api = args.iter().any(|a| a == "--debug-api");
    // The CI already built both wasm files (app-web: release profile with dev-proxy; web-release: the web profile).
    let web_built = args.iter().any(|a| a == "--web-built");
    let mut report = Report::new("guard no-dev-keys");
    let files = args.iter().filter(|a| !a.starts_with("--")).count();
    if no_build && !web && files == 0 {
        anyhow::bail!(
            "--no-build with no file to scan checks nothing (a glob that matched nothing?); name the artefacts"
        );
    }
    let meta = util::output(cargo().args(["metadata", "--format-version", "1", "--no-deps"]))?;
    let meta: serde_json::Value = serde_json::from_str(&meta)?;
    let target = std::path::PathBuf::from(
        meta["target_directory"]
            .as_str()
            .context("no target_directory")?,
    );

    // 6. The app's own flag must link none of the reader, in any build mode.
    let manifest = util::read("apps/delu-pad/Cargo.toml")?;
    if app_flag_links_dev_reader(&manifest) {
        report.bad(
            "apps/delu-pad/Cargo.toml: the dev-keys feature links delu-native's dev-key reader, \
             so an app build can read the dev keychain",
        );
    }

    if !no_build {
        println!("== debug build with dev-keys (the reader must be there)");
        util::run(cargo().args(["build", "-q", "-p", "delu-native", "--features", "dev-keys"]))?;
        let dbg = target.join("debug/libdelu_native.rlib");
        for n in DEV_NEEDLES {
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
        for n in DEV_NEEDLES.iter().chain(LINUX_NEEDLES) {
            if has(&rel, n)? {
                report.bad(format!("the release build contains '{n}'"));
            }
        }
    }
    for bin in args.iter().filter(|a| !a.starts_with("--")) {
        println!("== {bin}");
        let api = if debug_api { DEBUG_API_NEEDLES } else { &[] };
        for n in DEV_NEEDLES
            .iter()
            .chain(LINUX_NEEDLES)
            .chain(PERSONAL_NEEDLES)
            .chain(PROXY_NEEDLES)
            .chain(api)
        {
            if has(Path::new(bin), n)? {
                report.bad(format!("{bin} contains '{n}'"));
            }
        }
    }
    if web {
        println!("== web: release profile with dev-proxy (the entries must be there)");
        if !web_built {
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
        }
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
        if !web_built {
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
        }
        let rel_wasm = target.join("wasm32-unknown-unknown/web/delu-pad.wasm");
        for n in DEV_NEEDLES
            .iter()
            .chain(LINUX_NEEDLES)
            .chain(PERSONAL_NEEDLES)
            .chain(PROXY_NEEDLES)
            .chain(std::iter::once(&READER_DBG_NEEDLE))
        {
            if has(&rel_wasm, n)? {
                report.bad(format!("the release web wasm contains '{n}'"));
            }
        }
        if !web_built {
            println!("== web: the same wasm with debug-api (the debug needle must be there)");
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
                "--features",
                "debug-api",
            ]))?;
            if !has(&rel_wasm, READER_DBG_NEEDLE)? {
                report.bad(format!(
                    "the debug-api wasm does not contain '{READER_DBG_NEEDLE}', so this check proves nothing"
                ));
            }
        }
    }
    report.finish(
        "release builds carry no dev-key reader, no baked personal key and no dev-proxy entries, \
         and the app's dev-keys flag links none of the reader",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_build_with_no_file_fails() {
        let err = run(&["--no-build".to_string()]).unwrap_err();
        assert!(err.to_string().contains("checks nothing"), "{err}");
    }

    #[test]
    fn debug_api_needles_cover_the_page_api_and_the_reader_lines() {
        assert!(DEBUG_API_NEEDLES.contains(&"__delu"));
        assert!(DEBUG_API_NEEDLES.contains(&"delu-reader "));
    }

    #[test]
    fn proxy_needles_cover_the_dev_surface_not_a_particular_port() {
        assert!(PROXY_NEEDLES.contains(&"dev proxy"));
        assert!(PROXY_NEEDLES.contains(&"scripts/dev-proxy"));
        assert!(PROXY_NEEDLES.contains(&"/opencode-go/systemone"));
        assert!(!PROXY_NEEDLES.iter().any(|n| n.contains(':')));
    }

    #[test]
    fn the_app_flag_must_not_link_the_dev_reader() {
        assert!(app_flag_links_dev_reader(
            "[features]\ndev-keys = [\"delu-native/dev-keys\"]\n"
        ));
        assert!(!app_flag_links_dev_reader("[features]\ndev-keys = []\n"));
        assert!(!app_flag_links_dev_reader("[features]\ndefault = []\n"));
        assert!(app_flag_links_dev_reader("not toml ["));
    }

    #[test]
    fn has_finds_a_dev_proxy_marker_and_not_a_dev_one() {
        let path =
            std::env::temp_dir().join(format!("delu-guard-proxy-{}.bin", std::process::id()));
        std::fs::write(&path, b"prefix /opencode-go/systemone suffix").unwrap();
        assert!(has(&path, "/opencode-go/systemone").unwrap());
        assert!(!has(&path, "delu-pad-dev").unwrap());
        std::fs::remove_file(&path).unwrap();
    }
}
