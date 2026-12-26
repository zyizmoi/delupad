//! Developer commands, run as `cargo xtask <command>` (the alias is in .cargo/config.toml).
//!
//! The repository root is resolved at run time from the current directory (see `util::root`), so a
//! binary cloned into a warmed worktree acts on that worktree. Set `XTASK_VERBOSE=1` to print it.
//!
//! | Command | What it does |
//! | --- | --- |
//! | `guard <name>` | a repo gate: `brand`, `build-paths [--deny text] <files or folders>`, `changes`, `network`, `no-dev-keys [--web [--web-built]] [files]`, `no-keychain-dev`, `no-hotpatch`, `no-perf-hud`, `no-voice`, `no-trial-ledger`, `patches`, `secrets [--staged] [files]`, `version`, `size`, `test-checks`, `screenshots`, `english`, `no-nucleo` |
//! | `fmt [--check]` | rustfmt over the tracked .rs files outside vendor/ (works in nested worktrees, unlike cargo fmt --all) |
//! | `core-wasm <build\|clippy>` | the core crates for wasm32-unknown-unknown |
//! | `windows-clippy` | Clippy of the app for Windows, from a host without the Windows SDK |
//! | `vendor <sync\|check\|save\|refresh>` | the vendored GPUI tree (vendor/PATCHES.md) |
//! | `links` | every relative link in a tracked Markdown file resolves |
//! | `shot <name>` | one picture tool (an ignored test that writes PNGs when its variable is set) |
//! | `test-affected [--base <ref>] [--dry-run]` | run only the tests a change can affect (nextest; docs/development/testing.md) |
//!
//! CI calls these directly; the justfile is only a menu over them.

mod core_wasm;
mod fmt;
mod guard;
mod links;
mod shot;
mod test_affected;
mod util;
mod vendor;
mod windows;

use anyhow::{Result, bail};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        // A warmed worktree can run a cloned binary: say which tree it acted on.
        eprintln!("xtask: root {}", util::root().display());
        eprintln!("xtask: {e:#}");
        // 2 = the command itself failed (usage, I/O); a guard that finds a problem exits 1 (see guard secrets).
        std::process::exit(2);
    }
}

fn run(args: &[String]) -> Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("guard") => guard::run(rest),
        Some("fmt") => fmt::run_fmt(rest),
        Some("core-wasm") => core_wasm::run(rest),
        Some("vendor") => vendor::run(rest),
        Some("windows-clippy") => windows::run(rest),
        Some("links") => links::run(),
        Some("shot") => shot::run(rest),
        Some("test-affected") => test_affected::run_affected(rest),
        _ => bail!(
            "usage: cargo xtask <guard <brand|build-paths|changes|network|no-dev-keys|no-keychain-dev|no-hotpatch|no-perf-hud|no-mock|no-test-flush|no-voice|no-trial-ledger|patches|secrets|version|size|temp-dirs|test-checks|screenshots|english|no-nucleo> | fmt [--check] | core-wasm <build|clippy> | windows-clippy | vendor <sync|check|save|refresh> | links | test-affected [--base <ref>] [--dry-run] [--no-doc] [--profile <name>] [-- <nextest args>] | shot <note-page|dsync|ai-settings|tone-sheet|state-word|narrow-reading|narrow-window|mermaid-dump>>"
        ),
    }
}
