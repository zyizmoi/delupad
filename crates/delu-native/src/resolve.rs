//! Maps a [`VaultPath`] onto the disk and refuses links that leave the vault.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use delu_ports::{PortError, VaultPath};

use crate::error::port_error;

/// The on-disk path of `path` under `root`, after checking every part of it that exists.
///
/// `root` must be canonical. A symbolic link on the way is followed only when its real
/// location is still inside `root`. A dangling link is refused, because its target cannot be
/// checked. Parts that do not exist yet are allowed, since a write creates them.
///
/// The check and the later open are two steps, so a process that can already write inside
/// the vault could swap a checked folder for a link in between. That needs local write
/// access to the vault, which already means access to every note in it, so the gap is
/// accepted and documented rather than closed with `O_NOFOLLOW` (not portable without a
/// platform crate, and a rename-based write replaces a link instead of following it).
///
/// # Errors
/// [`PortError::Io`] when a link leaves the vault or cannot be resolved.
pub(crate) fn resolve(root: &Path, path: &VaultPath) -> Result<PathBuf, PortError> {
    let mut current = root.to_path_buf();
    for segment in path.components() {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let inside = fs::canonicalize(&current).is_ok_and(|real| real.starts_with(root));
                if !inside {
                    return Err(PortError::Io(format!(
                        "{path}: refusing to follow a symbolic link that leaves the vault"
                    )));
                }
            }
            Ok(_) => {}
            // Nothing exists at this level, so nothing below it can be a link either.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(port_error(path.as_str(), &e)),
        }
    }
    Ok(current)
}

/// Like [`resolve`], but a link at the end of `path` is replaced by the file it points to.
///
/// A write uses this, so it updates the note behind a link and the link itself survives. An
/// atomic replace of the link would otherwise turn it into a plain file.
///
/// # Errors
/// As [`resolve`].
pub(crate) fn resolve_target(root: &Path, path: &VaultPath) -> Result<PathBuf, PortError> {
    let abs = resolve(root, path)?;
    match fs::symlink_metadata(&abs) {
        // `resolve` has checked that the real location is inside the vault.
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::canonicalize(&abs).map_err(|e| port_error(path.as_str(), &e))
        }
        _ => Ok(abs),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use delu_ports::{PortError, VaultPath};

    use super::{resolve, resolve_target};

    fn p(s: &str) -> VaultPath {
        VaultPath::new(s).expect("valid test path")
    }

    #[test]
    fn plain_paths_map_under_the_root_even_when_missing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        let got = resolve(&root, &p("Essays/new/a.md")).expect("resolves");
        assert_eq!(got, root.join("Essays").join("new").join("a.md"));
    }

    #[test]
    fn links_that_stay_inside_are_followed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        fs::create_dir(root.join("real")).expect("mkdir");
        symlink(root.join("real"), root.join("alias")).expect("symlink");
        assert!(resolve(&root, &p("alias/x.md")).is_ok());
    }

    #[test]
    fn links_that_leave_the_vault_are_refused() {
        let vault = tempfile::tempdir().expect("temp dir");
        let outside = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(vault.path()).expect("canonical");
        symlink(outside.path(), root.join("out")).expect("symlink");
        let err = resolve(&root, &p("out/x.md")).expect_err("escape refused");
        assert!(matches!(&err, PortError::Io(m) if m.contains("symbolic link")));
    }

    #[test]
    fn dangling_links_are_refused() {
        let vault = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(vault.path()).expect("canonical");
        symlink(root.join("nowhere"), root.join("dangling.md")).expect("symlink");
        assert!(matches!(
            resolve(&root, &p("dangling.md")),
            Err(PortError::Io(_))
        ));
    }

    #[test]
    fn write_targets_follow_an_inside_link_to_its_file() {
        let vault = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(vault.path()).expect("canonical");
        fs::write(root.join("a.md"), "a").expect("write");
        symlink(root.join("a.md"), root.join("alias.md")).expect("link");
        assert_eq!(
            resolve_target(&root, &p("alias.md")).expect("resolves"),
            root.join("a.md")
        );
        // A plain path is left as it is, even when it does not exist yet.
        assert_eq!(
            resolve_target(&root, &p("new.md")).expect("resolves"),
            root.join("new.md")
        );
    }
}
