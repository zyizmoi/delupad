//! The version this build reports: About, the log, the web stamp and the provider user agent.
//!
//! The number is the crate's own (`CARGO_PKG_VERSION`, set by `scripts/version.sh` from the root
//! Cargo.toml). A nightly adds its pre-release through `DELU_PRERELEASE`; a native build script
//! exports the whole stamp (`DELU_STAMP`: version, UTC build time and commit) before cargo. The web
//! build passes no stamp to cargo: the page's `<meta name="delu-version">` names the build that was
//! actually served, and this module reads it once at startup. Nothing here reads git, the clock or
//! the network at run time.

/// The crate version: `X.Y.Z`, or `X.Y.Z-beta.N` on a beta.
const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");
const PRERELEASE: Option<&str> = option_env!("DELU_PRERELEASE");
const BUILD_ID: Option<&str> = option_env!("DELU_BUILD_ID");
/// The whole stamp (`0.1.0+20261207T0412Z.befd573`), exported by the build scripts.
const BUILD_STAMP: Option<&str> = option_env!("DELU_STAMP");

/// The version of this build, as SemVer without build metadata: `0.1.0`, `0.2.0-beta.1`, `0.1.0-nightly.20261204`.
pub(crate) fn version() -> String {
    compose(CRATE_VERSION, PRERELEASE)
}

/// The web page's own stamp (`<meta name="delu-version">`, written by the build), read once at
/// startup: a local web build has no `DELU_STAMP`, and About still says which build served the page.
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

/// The raw stamp this build reports: the served page's, else the stamp cargo embedded, else
/// `version+commit`. Its metadata is `<YYYYMMDD>T<HHMM>Z[.<sha7>[-dirty]]`.
pub(crate) fn stamp() -> String {
    shown(&version(), BUILD_STAMP, BUILD_ID, page_version())
}

/// What About and bug reports show: the raw stamp.
pub(crate) fn display() -> String {
    #[cfg(test)]
    if let Some(shown) = TEST_DISPLAY.with(|c| c.borrow().clone()) {
        return shown;
    }
    stamp()
}

/// The build time in the stamp, for people: `2026-12-07 04:12 UTC`. None when the build has no
/// stamped time (a plain `cargo run`). UTC needs no clock or zone lookup, so About stays a pure render.
pub(crate) fn built_at() -> Option<String> {
    let stamp = stamp();
    let time = stamp.split_once('+')?.1.split('.').next()?;
    human_time(time)
}

/// The user agent for AI providers: `delu-pad/<version>`. No build id, OS or device (BRIEF: no telemetry).
pub(crate) fn user_agent() -> String {
    format!("delu-pad/{}", version())
}

#[cfg(test)]
thread_local! {
    /// Test-only text for [`display`]: a page is tried with a long stamp whatever this build is.
    static TEST_DISPLAY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Test-only channel override (the gate/support pattern): the epoch
    /// tests pin Stable so a prerelease-baked test build (DELU_PRERELEASE
    /// exported, e.g. after `version.sh nightly-env`) still exercises the
    /// raise behind the gate.
    static TEST_CHANNEL: std::cell::Cell<Option<delu_annot::Channel>> =
        const { std::cell::Cell::new(None) };
    /// Test-only override of [`ships_demo`]: a test build is a debug build, so
    /// the beta and release gates need this to be exercised.
    static TEST_SHIPS_DEMO: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Overrides [`ships_demo`] for one test thread. None restores the build's own answer.
#[cfg(test)]
pub(crate) fn set_ships_demo_for_test(ships: Option<bool>) {
    TEST_SHIPS_DEMO.with(|c| c.set(ships));
}

/// Overrides what About shows as the version for one test thread. None restores this build's.
#[cfg(test)]
pub(crate) fn set_display_for_test(shown: Option<&str>) {
    TEST_DISPLAY.with(|c| *c.borrow_mut() = shown.map(str::to_owned));
}

/// Overrides the format channel for one test thread. None restores the
/// channel of the version this build reports.
#[cfg(test)]
pub(crate) fn set_channel_for_test(channel: Option<delu_annot::Channel>) {
    TEST_CHANNEL.with(|c| c.set(channel));
}

/// Whether the data format epoch rules treat this build as a pre-release (it never advances an epoch).
pub(crate) fn format_channel() -> delu_annot::Channel {
    #[cfg(test)]
    if let Some(channel) = TEST_CHANNEL.with(std::cell::Cell::get) {
        return channel;
    }
    delu_annot::Channel::of_version(&version())
}

fn is_alpha_version(version: &str) -> bool {
    let core = version.split('+').next().unwrap_or(version);
    core.contains("-alpha")
}

/// Whether this build ships the Demo library: alpha builds (the owner's channel), dev
/// (debug) builds and the web build do; beta and release builds do not (owner,
/// 13 Dec 2026).
pub(crate) fn ships_demo() -> bool {
    #[cfg(test)]
    if let Some(ships) = TEST_SHIPS_DEMO.with(std::cell::Cell::get) {
        return ships;
    }
    cfg!(target_family = "wasm") || ships_demo_for(&version(), cfg!(debug_assertions))
}

/// [`ships_demo`] for a version, and whether this is a dev (debug) build.
pub(crate) fn ships_demo_for(version: &str, dev: bool) -> bool {
    dev || is_alpha_version(version)
}

/// The stamp this build shows: the page's (the build actually served), else the compile-time stamp,
/// else the commit. A stamp of another version is not this build's.
fn shown(version: &str, stamp: Option<&str>, build: Option<&str>, page: Option<&str>) -> String {
    if let Some(page) = page.filter(|p| names(p, version)) {
        return page.to_owned();
    }
    if let Some(stamp) = stamp.filter(|s| names(s, version)) {
        return stamp.to_owned();
    }
    with_build(version, build)
}

fn names(stamp: &str, version: &str) -> bool {
    !stamp.is_empty() && stamp.split('+').next() == Some(version)
}

/// `20261207T0412Z` as `2026-12-07 04:12 UTC`; anything else is not a build time.
fn human_time(t: &str) -> Option<String> {
    let bytes = t.as_bytes();
    if bytes.len() != 14 || bytes[8] != b'T' || bytes[13] != b'Z' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 8 || i == 13 || b.is_ascii_digit())
    {
        return None;
    }
    Some(format!(
        "{}-{}-{} {}:{} UTC",
        &t[0..4],
        &t[4..6],
        &t[6..8],
        &t[9..11],
        &t[11..13]
    ))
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
    fn the_channel_test_hook_overrides_the_version_channel() {
        let baked = delu_annot::Channel::of_version(&version());
        set_channel_for_test(Some(delu_annot::Channel::Stable));
        assert_eq!(format_channel(), delu_annot::Channel::Stable);
        set_channel_for_test(Some(delu_annot::Channel::Prerelease));
        assert_eq!(format_channel(), delu_annot::Channel::Prerelease);
        set_channel_for_test(None);
        assert_eq!(format_channel(), baked);
    }

    #[test]
    fn a_nightly_replaces_the_prerelease_and_keeps_the_build_metadata_out_of_the_version() {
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
    fn a_stamp_carries_the_time_and_the_commit() {
        assert_eq!(
            shown("0.1.0", None, None, Some("0.1.0+20261207T0412Z.2393b20")),
            "0.1.0+20261207T0412Z.2393b20"
        );
        assert_eq!(
            shown("0.1.0", Some("0.1.0+20261207T0412Z.abc1234"), None, None),
            "0.1.0+20261207T0412Z.abc1234"
        );
        // The served page is its own build, even when cargo embedded an older exported stamp.
        assert_eq!(
            shown(
                "0.1.0",
                Some("0.1.0+20261207T0412Z.aaa1111"),
                None,
                Some("0.1.0+20261207T0510Z.bbb2222")
            ),
            "0.1.0+20261207T0510Z.bbb2222"
        );
        // A stamp of another version is not this build's.
        assert_eq!(
            shown(
                "0.1.0",
                Some("0.2.0+20261207T0412Z"),
                None,
                Some("0.2.0+20261207T0412Z")
            ),
            "0.1.0"
        );
        // A release stamp carries the time alone; an id alone still names the commit.
        assert_eq!(
            shown("0.1.0", Some("0.1.0+20261207T0412Z"), None, None),
            "0.1.0+20261207T0412Z"
        );
        assert_eq!(
            shown(
                "0.1.0",
                None,
                Some("abc1234"),
                Some("0.1.0+20261207T0412Z.2393b20")
            ),
            "0.1.0+20261207T0412Z.2393b20"
        );
        assert_eq!(shown("0.1.0", None, None, None), "0.1.0");
    }

    #[test]
    fn the_build_time_reads_as_utc() {
        assert_eq!(
            human_time("20261207T0412Z").as_deref(),
            Some("2026-12-07 04:12 UTC")
        );
        assert_eq!(
            human_time("20231114T2213Z").as_deref(),
            Some("2023-11-14 22:13 UTC")
        );
        assert_eq!(human_time("abc1234"), None);
        assert_eq!(human_time("20261207T0412"), None);
        assert_eq!(human_time("20261207T0412+"), None);
    }

    #[test]
    fn channels() {
        assert_eq!(
            delu_annot::Channel::of_version("0.1.0-nightly.20261204"),
            delu_annot::Channel::Prerelease
        );
    }

    /// The Demo library is alpha-only (owner, 13 Dec 2026): beta and release ship
    /// none; a dev (debug) build keeps it.
    #[test]
    fn the_demo_is_alpha_and_dev_only() {
        assert!(ships_demo_for("0.2.0-alpha.1", false));
        assert!(ships_demo_for(
            "0.2.0-alpha.1+20261213T1200Z.abc1234",
            false
        ));
        assert!(ships_demo_for("0.2.0-beta.1", true), "a dev build keeps it");
        assert!(!ships_demo_for("0.2.0-beta.1", false));
        assert!(!ships_demo_for("0.1.0", false), "a release");
        assert!(!ships_demo_for("0.1.0-nightly.20261204", false));
    }

    #[test]
    fn the_demo_test_hook_overrides_the_channel() {
        let baked = ships_demo();
        set_ships_demo_for_test(Some(false));
        assert!(!ships_demo());
        set_ships_demo_for_test(Some(true));
        assert!(ships_demo());
        set_ships_demo_for_test(None);
        assert_eq!(ships_demo(), baked);
    }
}
