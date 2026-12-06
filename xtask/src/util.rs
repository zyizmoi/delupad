//! Shared helpers: the repository root, running cargo and git, reading the workspace manifest.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use toml_edit::DocumentMut;

/// The repository root: the nearest ancestor of the current directory whose
/// `Cargo.toml` has a `[workspace]` table, resolved once per process.
///
/// This must be a run-time lookup, not `env!("CARGO_MANIFEST_DIR")`: a worktree warmed from
/// another worktree's `target/` keeps that target's xtask binary (a workspace member's Cargo
/// fingerprint is relative and the clone matches), so a build-time path would make the guards,
/// links, fmt and vendor check act on the *other* tree. `scripts/xtask.sh` cd's to its own root
/// and `cargo xtask` runs inside the tree, so the walk finds the right one. `XTASK_VERBOSE=1`
/// prints the result; a failed walk warns and falls back to the build-time root.
pub fn root() -> &'static Path {
    ROOT.as_path()
}

static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(root) = find_root(&cwd) {
        if verbose() {
            eprintln!("xtask: root {}", root.display());
        }
        return root;
    }
    let baked = baked_root();
    eprintln!(
        "xtask: no Cargo.toml with a [workspace] table above {}; using the build-time root {}",
        cwd.display(),
        baked.display()
    );
    baked
});

/// The nearest directory at or above `start` whose `Cargo.toml` has a `[workspace]` table.
fn find_root(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|dir| {
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
        let doc: DocumentMut = manifest.parse().ok()?;
        if doc.get("workspace").and_then(|w| w.as_table()).is_some() {
            Some(dir.to_path_buf())
        } else {
            None
        }
    })
}

/// The root baked into the binary at build time (xtask lives directly under it). Only the
/// fallback of [`root`] uses it.
fn baked_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// `XTASK_VERBOSE` set to anything but `0` or empty: print what xtask acts on.
fn verbose() -> bool {
    std::env::var_os("XTASK_VERBOSE").is_some_and(|v| !v.is_empty() && v != "0")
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

#[cfg(test)]
mod tests {
    use super::{find_root, root};
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-root-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn manifest(dir: &Path, workspace: bool) {
        let text = if workspace {
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/a\"]\n"
        } else {
            "[package]\nname = \"a\"\nversion = \"0.0.0\"\nedition = \"2024\"\n"
        };
        fs::write(dir.join("Cargo.toml"), text).unwrap();
    }

    #[test]
    fn a_temp_workspace_is_the_root_not_the_build_tree() {
        let dir = scratch("workspace");
        manifest(&dir, true);
        let nested = dir.join("crates/a/src");
        fs::create_dir_all(&nested).unwrap();
        manifest(&dir.join("crates/a"), false);
        assert_eq!(find_root(&dir), Some(dir.clone()));
        assert_eq!(find_root(&nested), Some(dir.clone()));
        // The bug: a binary built in another checkout answered with its build tree.
        let built = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert_ne!(find_root(&nested).as_deref(), Some(built));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_package_manifest_alone_is_skipped() {
        let dir = scratch("package");
        manifest(&dir, false);
        let nested = dir.join("src");
        fs::create_dir_all(&nested).unwrap();
        assert_ne!(find_root(&nested).as_deref(), Some(dir.as_path()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn root_is_this_workspace_from_the_xtask_package() {
        // `cargo test` starts in xtask/, inside this repository's workspace.
        let built = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert_eq!(root(), built);
    }
}
