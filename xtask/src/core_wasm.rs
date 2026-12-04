//! `cargo xtask core-wasm <build|clippy>`: the core crates (`workspace.metadata.delu.core`) for
//! wasm32-unknown-unknown. One list replaces the `--workspace --exclude` copies.

use crate::util::{self, cargo};
use anyhow::{Result, bail};

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let core = util::delu_list("core")?;
    let mut cmd = cargo();
    match args.first().map(String::as_str) {
        Some("build") => cmd.args(["build", "--locked", "--target", "wasm32-unknown-unknown"]),
        Some("clippy") => cmd.args(["clippy", "--locked", "--target", "wasm32-unknown-unknown"]),
        _ => bail!("usage: cargo xtask core-wasm <build|clippy>"),
    };
    for c in &core {
        cmd.args(["-p", c]);
    }
    if args[0] == "clippy" {
        cmd.args(["--", "-D", "warnings"]);
    }
    util::run(&mut cmd)
}
