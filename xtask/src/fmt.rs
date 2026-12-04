//! `cargo xtask fmt [--check]`: rustfmt over every tracked `.rs` file outside `vendor/`.
//!
//! `cargo fmt --all` asks `cargo metadata`, which follows path dependencies into vendor/ and, from a
//! worktree nested in another checkout (internal-worktrees/*), resolves the outer Cargo.toml as their
//! workspace and fails. This runs rustfmt directly, the same way .githooks/pre-commit does, so it works
//! from the main checkout and from any nested worktree. Settings come from rustfmt.toml.

use crate::util::{git_files, root, run};
use anyhow::{Result, bail};
use std::process::Command;

/// Files per rustfmt invocation (keeps the command line short).
const CHUNK: usize = 200;

/// Runs `fmt` (rewrite) or `fmt --check`.
pub fn run_fmt(args: &[String]) -> Result<()> {
    let check = match args {
        [] => false,
        [a] if a == "--check" => true,
        _ => bail!("usage: cargo xtask fmt [--check]"),
    };
    let root = root();
    let files: Vec<String> = git_files(false, &["*.rs"])?
        .into_iter()
        .filter(|f| !f.starts_with("vendor/") && !f.contains("/vendor/"))
        // A tracked file can be deleted in the working tree.
        .filter(|f| root.join(f).is_file())
        .collect();
    for chunk in files.chunks(CHUNK) {
        let mut c = Command::new("rustfmt");
        c.current_dir(&root)
            .arg("--config-path")
            .arg(root.join("rustfmt.toml"))
            .args(["--edition", "2024"]);
        if check {
            c.arg("--check");
        }
        run(c.args(chunk))?;
    }
    Ok(())
}
