//! The version this build reports: About, the log, the web stamp and the provider user agent.
//!
//! The number is the crate's own (`CARGO_PKG_VERSION`, set by `scripts/version.sh` from the root
//! Cargo.toml). A nightly adds its pre-release and commit through two compile-time variables that
//! `scripts/version.sh nightly-env` prints: `DELU_PRERELEASE` (`nightly.20261204`) and
//! `DELU_BUILD_ID` (the short commit). Nothing here reads git, the clock or the network at run time.

/// The crate version: `X.Y.Z`, or `X.Y.Z-beta.N` on a beta.
const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
const PRERELEASE: Option<&str> = option_env!("DELU_PRERELEASE");
const BUILD_ID: Option<&str> = option_env!("DELU_BUILD_ID");

/// The version of this build, as SemVer without build metadata: `0.1.0`, `0.2.0-beta.1`, `0.1.0-nightly.20261204`.
pub(crate) fn version() -> String {
    compose(CRATE_VERSION, PRERELEASE)
}

/// The web page's own stamp (`<meta name="delu-version">`, written by the build), read once at
/// startup: a local web build has no `DELU_BUILD_ID`, and About still says which commit it is
/// (VERSIONING.md section 3).
#[cfg(target_family = "wasm")]
static PAGE_VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[cfg(target_family = "wasm")]
pub(crate) fn note_page_version(stamp: &str) {
    let _ = PAGE_VERSION.set(stamp.to_owned());
}

#[cfg(target_family = "wasm")]
fn page_version() -> Option<&'static str> {
    PAGE_VERSION.get().map(String::as_str)
}

#[cfg(not(target_family = "wasm"))]
fn page_version() -> Option<&'static str> {
    None
}

/// `version()` plus `+<commit>` when the build knows its commit: what About and bug reports show.
pub(crate) fn display() -> String {
    shown(&version(), BUILD_ID, page_version())
}

/// The version a build shows: its own commit, else the page's stamp when that names this version.
fn shown(version: &str, build: Option<&str>, page: Option<&str>) -> String {
    if build.is_some_and(|b| !b.is_empty()) {
        return with_build(version, build);
    }
    match page.filter(|p| p.split('+').next() == Some(version)) {
        Some(stamp) => stamp.to_owned(),
        None => with_build(version, build),
    }
}

/// The user agent for AI providers: `delu-pad/<version>`. No build id, OS or device (BRIEF: no telemetry).
pub(crate) fn user_agent() -> String {
    format!("delu-pad/{}", version())
}

/// Whether the data format epoch rules treat this build as a pre-release (it never advances an epoch).
pub(crate) fn format_channel() -> delu_annot::Channel {
    delu_annot::Channel::of_version(&version())
}

fn compose(crate_version: &str, prerelease: Option<&str>) -> String {
    match prerelease.filter(|p| !p.is_empty()) {
        Some(pre) => format!(
            "{}-{pre}",
            crate_version.split('-').next().unwrap_or(crate_version)
        ),
        None => crate_version.to_owned(),
    }
}

fn with_build(version: &str, id: Option<&str>) -> String {
    match id.filter(|i| !i.is_empty()) {
        Some(id) => format!("{version}+{id}"),
        None => version.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crate_version_is_a_stable_semver_here() {
        assert_eq!(version(), CRATE_VERSION);
        assert!(user_agent().starts_with("delu-pad/0."));
        assert!(!user_agent().contains('+'));
    }

    #[test]
    fn a_nightly_replaces_the_prerelease_and_keeps_the_commit_out_of_the_version() {
        let v = compose("0.1.0", Some("nightly.20261204"));
        assert_eq!(v, "0.1.0-nightly.20261204");
        assert_eq!(
            with_build(&v, Some("3f2a1bc")),
            "0.1.0-nightly.20261204+3f2a1bc"
        );
        assert_eq!(with_build(&v, None), v);
        assert_eq!(compose("0.1.0", None), "0.1.0");
        assert_eq!(compose("0.1.0", Some("")), "0.1.0");
        assert_eq!(
            compose("0.2.0-beta.1", Some("nightly.20261204")),
            "0.2.0-nightly.20261204"
        );
    }

    #[test]
    fn about_shows_the_pages_stamp_when_the_build_has_none() {
        assert_eq!(shown("0.1.0", None, Some("0.1.0+2393b20")), "0.1.0+2393b20");
        // a stamp of another version is not this build's
        assert_eq!(shown("0.1.0", None, Some("0.2.0+2393b20")), "0.1.0");
        // a compile-time build id wins, and is not doubled
        assert_eq!(
            shown("0.1.0", Some("abc1234"), Some("0.1.0+2393b20")),
            "0.1.0+abc1234"
        );
        assert_eq!(shown("0.1.0", None, None), "0.1.0");
    }

    #[test]
    fn channels() {
        assert_eq!(
            delu_annot::Channel::of_version("0.1.0-nightly.20261204"),
            delu_annot::Channel::Prerelease
        );
    }
}
