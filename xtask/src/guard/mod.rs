//! `cargo xtask guard <name>`: the repo gates the CI runs (cicd/ci.yaml).

mod brand;
mod dev_keys;
mod hotpatch;
mod network;
mod screenshots;
mod size;
mod version;

use anyhow::{Result, bail};

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("brand") => brand::run(),
        Some("network") => network::run(rest),
        Some("no-dev-keys") => dev_keys::run(rest),
        Some("no-hotpatch") => hotpatch::run(),
        Some("version") => version::run(),
        Some("size") => size::run(),
        Some("screenshots") => screenshots::run(),
        _ => bail!(
            "usage: cargo xtask guard <brand|network|no-dev-keys [--web] [files]|no-hotpatch|version|size|screenshots>"
        ),
    }
}
