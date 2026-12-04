//! Developer commands, run as `cargo xtask <command>` (the alias is in .cargo/config.toml).
//!
//! | Command | What it does |
//! | --- | --- |
//! | `guard <name>` | a repo gate: `brand`, `network`, `no-dev-keys [--web] [files]`, `no-hotpatch`, `version`, `size` |
//! | `core-wasm <build\|clippy>` | the core crates for wasm32-unknown-unknown |
//! | `vendor <sync\|check\|save\|refresh>` | the vendored GPUI tree (vendor/PATCHES.md) |
//!
//! Dagu (cicd/*.yaml) calls these directly; the justfile is only a menu over them.

mod core_wasm;
mod guard;
mod util;
mod vendor;

use anyhow::{Result, bail};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("xtask: {e:#}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("guard") => guard::run(rest),
        Some("core-wasm") => core_wasm::run(rest),
        Some("vendor") => vendor::run(rest),
        _ => bail!(
            "usage: cargo xtask <guard <brand|network|no-dev-keys|no-hotpatch|version|size> | core-wasm <build|clippy> | vendor <sync|check|save|refresh>>"
        ),
    }
}
