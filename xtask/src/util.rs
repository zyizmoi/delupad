//! Shared helpers: the repository root, running cargo and git, reading the workspace manifest.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use toml_edit::DocumentMut;

/// The repository root (xtask lives directly under it).
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// `cargo` (the one that started xtask) run from the repository root.
pub fn cargo() -> Command {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.current_dir(root());
    c
}

/// Runs a command and fails when it exits non-zero.
pub fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("starting {cmd:?}"))?;
    if !status.success() {
        bail!("{cmd:?} failed ({status})");
    }
    Ok(())
}

/// Runs a command and returns its stdout (stderr passes through).
pub fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stderr(std::process::Stdio::inherit())
        .output()
        .with_context(|| format!("starting {cmd:?}"))?;
    if !out.status.success() {
        bail!("{cmd:?} failed ({})", out.status);
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Tracked paths (with `others`: also untracked, not ignored ones), optionally limited to pathspecs.
pub fn git_files(others: bool, pathspecs: &[&str]) -> Result<Vec<String>> {
    let mut c = Command::new("git");
    c.current_dir(root()).args(["ls-files", "-z", "--cached"]);
    if others {
        c.args(["--others", "--exclude-standard"]);
    }
    if !pathspecs.is_empty() {
        c.arg("--").args(pathspecs);
    }
    Ok(output(&mut c)?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}

/// The text of a file under the repository root.
pub fn read(rel: &str) -> Result<String> {
    let p = root().join(rel);
    std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))
}

/// The root Cargo.toml.
pub fn workspace_manifest() -> Result<DocumentMut> {
    Ok(read("Cargo.toml")?.parse()?)
}

/// A string list from `[workspace.metadata.delu]` in the root Cargo.toml.
pub fn delu_list(key: &str) -> Result<Vec<String>> {
    let doc = workspace_manifest()?;
    let list = doc
        .get("workspace")
        .and_then(|w| w.get("metadata"))
        .and_then(|m| m.get("delu"))
        .and_then(|d| d.get(key))
        .and_then(|l| l.as_array())
        .with_context(|| format!("Cargo.toml: workspace.metadata.delu.{key} is missing"))?;
    Ok(list
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect())
}

/// Collects failures so a guard reports all of them before it exits non-zero.
#[derive(Default)]
pub struct Report {
    name: &'static str,
    failed: usize,
}

impl Report {
    pub fn new(name: &'static str) -> Self {
        Self { name, failed: 0 }
    }

    /// Records and prints one failure.
    pub fn bad(&mut self, msg: impl AsRef<str>) {
        eprintln!("{}: {}", self.name, msg.as_ref());
        self.failed += 1;
    }

    /// How many failures were recorded.
    pub fn failed(&self) -> usize {
        self.failed
    }

    /// Fails the command when anything was recorded; otherwise prints `ok`.
    pub fn finish(self, ok: &str) -> Result<()> {
        if self.failed > 0 {
            bail!("{}: {} problem(s)", self.name, self.failed);
        }
        println!("{}: {ok}", self.name);
        Ok(())
    }
}
