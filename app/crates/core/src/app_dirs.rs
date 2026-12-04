//! Where this computer's application data lives: `<data dir>/delu-pad` (on macOS
//! `~/Library/Application Support/delu-pad`, on Windows `%LOCALAPPDATA%\delu-pad`, on Linux
//! `~/.local/share/delu-pad`).
//!
//! Builds before Delu Pad's own name kept it in `quiet-md`. The first call copies that folder
//! to the new one when the new one is not there yet. The old folder is never changed or deleted:
//! it stays as the way back, and for an older build beside this one.

use crate::vfs::{self, PathExt as _};
use std::path::{Path, PathBuf};

/// The application data folder's name.
pub const DIR_NAME: &str = "delu-pad";
/// What it was called in the Quiet fork.
const OLD_DIR_NAME: &str = "quiet-md";

/// The folder the platform keeps per-user application data in.
fn base() -> PathBuf { dirs::data_local_dir().unwrap_or_else(vfs::temp_dir) }

/// The application data folder, migrated from `quiet-md` on first use (not in tests, which
/// must not copy the developer's real data). Cached: the folder is looked at once per run.
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let (old, new) = (base().join(OLD_DIR_NAME), base().join(DIR_NAME));
        if !cfg!(test) { let _ = migrate(&old, &new); }
        new
    }).clone()
}

/// Copies directory `old` to `new` when `new` does not exist and `old` does; returns whether it
/// did. Copies beside `new` first and renames, so a copy that stops half way is redone, never
/// taken for the folder. Never changes or deletes `old`.
pub fn migrate(old: &Path, new: &Path) -> std::io::Result<bool> {
    if new.exists() || !old.fs_is_dir() { return Ok(false); }
    let name = new.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let part = new.with_file_name(format!("{name}.migrating"));
    let _ = vfs::remove_dir_all(&part);
    copy_tree(old, &part)?;
    vfs::rename(&part, new)?;
    Ok(true)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    vfs::create_dir_all(to)?;
    for entry in vfs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.path().fs_is_dir() { copy_tree(&entry.path(), &target)?; } else { vfs::copy(entry.path(), &target)?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-app-dirs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_old_folder_is_copied_once_and_kept() {
        let root = tmp("copy");
        let (old, new) = (root.join("quiet-md"), root.join("delu-pad"));
        std::fs::create_dir_all(old.join("settings")).unwrap();
        std::fs::write(old.join("library.json"), "{\"path\":\"/x\"}").unwrap();
        std::fs::write(old.join("settings/preferences.json"), "{}").unwrap();
        assert!(migrate(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("library.json")).unwrap(), "{\"path\":\"/x\"}");
        assert!(new.join("settings/preferences.json").is_file());
        assert!(old.join("library.json").is_file() && old.join("settings/preferences.json").is_file(), "the old folder is left alone");
        assert!(!root.join("delu-pad.migrating").exists());
        // The new folder now exists: later runs (and edits made in it) are not overwritten.
        std::fs::write(new.join("library.json"), "{}").unwrap();
        assert!(!migrate(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("library.json")).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_to_copy_is_not_an_error() {
        let root = tmp("none");
        assert!(!migrate(&root.join("quiet-md"), &root.join("delu-pad")).unwrap());
        assert!(!root.join("delu-pad").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stale_partial_copy_is_redone() {
        let root = tmp("stale");
        let (old, new) = (root.join("quiet-md"), root.join("delu-pad"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a.json"), "1").unwrap();
        std::fs::create_dir_all(root.join("delu-pad.migrating")).unwrap();
        std::fs::write(root.join("delu-pad.migrating/junk"), "x").unwrap();
        assert!(migrate(&old, &new).unwrap());
        assert!(new.join("a.json").is_file() && !new.join("junk").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
