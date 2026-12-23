//! `cargo xtask guard <name>`: the repo gates the CI runs (`.github/workflows/ci.yml` runs them).

mod brand;
mod build_paths;
mod changes;
mod dev_keychain;
mod dev_keys;
mod english;
mod hotpatch;
mod network;
mod no_mock;
mod no_test_flush;
mod nucleo;
mod patches;
mod perf_hud;
mod screenshots;
mod secrets;
mod size;
mod temp_dirs;
mod test_checks;
mod trial_ledger;
mod updater;
mod version;
mod voice;

use anyhow::{Result, bail};

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("brand") => brand::run(),
        Some("build-paths") => build_paths::run(rest),
        Some("changes") => changes::run(),
        Some("network") => network::run(rest),
        Some("no-dev-keys") => dev_keys::run(rest),
        Some("no-keychain-dev") => dev_keychain::run(),
        Some("no-hotpatch") => hotpatch::run(),
        Some("no-perf-hud") => perf_hud::run(),
        Some("no-mock") => no_mock::run(),
        Some("no-test-flush") => no_test_flush::run(),
        Some("no-nucleo") => nucleo::run(),
        Some("patches") => patches::run(),
        Some("secrets") => secrets::run(rest),
        Some("version") => version::run(),
        Some("size") => size::run(),
        Some("temp-dirs") => temp_dirs::run(),
        Some("test-checks") => test_checks::run(),
        Some("screenshots") => screenshots::run(),
        Some("english") => english::run(),
        Some("no-updater") => updater::run(),
        Some("no-voice") => voice::run(),
        Some("no-trial-ledger") => trial_ledger::run(),
        _ => bail!(
            "usage: cargo xtask guard <brand|build-paths [--deny text] <files or folders>|changes|network|no-dev-keys [--web] [--web-built] [--no-build] [--debug-api] [files]|no-keychain-dev|no-hotpatch|no-perf-hud|no-mock|no-test-flush|no-updater|no-voice|no-trial-ledger|patches|secrets [--staged] [files]|version|size|temp-dirs|test-checks|screenshots|english|no-nucleo>"
        ),
    }
}
