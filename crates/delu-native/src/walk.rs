//! Listing the files under a vault folder.

use std::fs;
use std::path::Path;

use delu_ports::{PortError, VaultPath};

use crate::atomic::{TEMP_PREFIX, remove_leftover};
use crate::error::port_error;

/// The files under `start`, recursively and sorted.
///
/// `root` is the canonical vault root, and `start_rel` is the vault path of `start` ("" for
/// the root). The walk skips `.git` entries and temporary files, and removes those a write left
/// behind long ago.
/// A symbolic link is listed only if it points at a file inside `root`. Links to folders are
/// not entered, which rules out cycles. A `start` that is missing or not a folder holds no
/// files.
///
/// # Errors
/// [`PortError`] for a folder that cannot be read.
pub(crate) fn files_under(
    root: &Path,
    start: &Path,
    start_rel: &str,
) -> Result<Vec<VaultPath>, PortError> {
    match fs::metadata(start) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(Vec::new()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(port_error(start_rel, &e)),
    }

    let mut found = Vec::new();
    let mut pending = vec![(start.to_path_buf(), start_rel.to_owned())];
    while let Some((dir, rel)) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| port_error(&rel, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| port_error(&rel, &e))?;
            let file_name = entry.file_name();
            // Names that are not UTF-8, or that VaultPath rejects, cannot be vault paths.
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name == ".git" {
                continue;
            }
            if name.starts_with(TEMP_PREFIX) {
                remove_leftover(&entry.path(), name);
                continue;
            }
            let child = if rel.is_empty() {
                name.to_owned()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(vault_path) = VaultPath::new(&child) else {
                continue;
            };
            let kind = entry.file_type().map_err(|e| port_error(&child, &e))?;
            if kind.is_dir() {
                pending.push((entry.path(), child));
            } else if kind.is_file() || (kind.is_symlink() && links_to_file_in(root, &entry.path()))
            {
                found.push(vault_path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// True if `link` resolves to a file inside `root`.
fn links_to_file_in(root: &Path, link: &Path) -> bool {
    fs::canonicalize(link).is_ok_and(|real| real.starts_with(root) && real.is_file())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use delu_ports::VaultPath;

    use super::files_under;

    fn names(root: &std::path::Path) -> Vec<String> {
        files_under(root, root, "")
            .expect("walk")
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect()
    }

    #[test]
    fn skips_git_entries_at_any_depth_and_temporary_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        fs::create_dir_all(root.join(".git").join("objects")).expect("mkdir");
        fs::write(root.join(".git").join("HEAD"), "ref").expect("write");
        fs::create_dir(root.join("sub")).expect("mkdir");
        fs::write(root.join("sub").join(".git"), "gitdir: x").expect("write");
        fs::write(root.join("sub").join(".delu-tmp-1-0"), "partial").expect("write");
        fs::write(root.join("sub").join(".git2"), "kept").expect("write");
        fs::write(root.join("a.md"), "a").expect("write");
        assert_eq!(names(&root), ["a.md", "sub/.git2"]);
    }

    /// A quit while downloading leaves a temporary file with a note's text. The walk removes it
    /// once it is old, and nothing else: not one being written now, not a name we do not make.
    #[test]
    fn removes_only_old_temporary_files_of_its_own() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        fs::create_dir(root.join("sub")).expect("mkdir");
        let put = |name: &str, old: bool| {
            let file = fs::File::create(root.join("sub").join(name)).expect("create");
            if old {
                file.set_modified(std::time::SystemTime::UNIX_EPOCH)
                    .expect("age");
            }
        };
        put(".delu-tmp-4231-298", true);
        let kept = [
            (".delu-tmp-4231-299", false),
            (".delu-tmp-mine", true),
            (".delu-tmp-4231-298.md", true),
            (".delu-tmp-12", true),
            ("4231-298.md", true),
        ];
        for (name, old) in kept {
            put(name, old);
        }
        names(&root);
        assert!(!root.join("sub/.delu-tmp-4231-298").exists());
        for (name, _) in kept {
            assert!(root.join("sub").join(name).exists(), "{name}");
        }
    }

    #[test]
    fn a_folder_that_is_not_there_holds_no_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        let missing = root.join("nope");
        assert_eq!(
            files_under(&root, &missing, "nope").expect("walk"),
            Vec::new()
        );
        let file = root.join("file.md");
        fs::write(&file, "x").expect("write");
        assert_eq!(
            files_under(&root, &file, "file.md").expect("walk"),
            Vec::new()
        );
    }

    #[cfg(unix)]
    #[test]
    fn names_that_are_not_vault_paths_are_skipped() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let root = fs::canonicalize(dir.path()).expect("canonical");
        fs::write(root.join("ok.md"), "x").expect("write");
        // A backslash is legal in a Unix file name but not in a vault path.
        let odd = root.join(OsStr::from_bytes(b"bad\\name.md"));
        fs::write(odd, "x").expect("write");
        assert_eq!(names(&root), ["ok.md"]);
        assert!(VaultPath::new("bad\\name.md").is_err());
    }
}
