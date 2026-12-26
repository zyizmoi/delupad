//! [`FsVault`]: the [`Vault`] port over a folder on disk.

use std::fs::{self, OpenOptions};
use std::future::ready;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use delu_ports::{Meta, PortError, PortFuture, Vault, VaultPath};

use crate::atomic::{Access, write_atomic_as};
use crate::clock::to_unix_ms;
use crate::error::{Error, port_error};
use crate::resolve::{resolve, resolve_target};
use crate::walk::files_under;

/// A [`Vault`] over a folder on disk.
///
/// Paths are relative to the folder: a [`VaultPath`] cannot climb out of it. Writes are atomic
/// (see [`Vault::write`]). A symbolic link that points outside the folder is never followed,
/// and a path that goes through one fails with [`PortError::Io`]. Links that stay inside
/// the folder work as usual. Calls block the current thread, and the futures they return are
/// already complete.
///
/// ```
/// use delu_native::FsVault;
/// use delu_ports::{Vault, VaultPath};
/// use futures::executor::block_on;
///
/// let dir = tempfile::tempdir()?;
/// let vault = FsVault::open(dir.path())?;
/// let note = VaultPath::new("Essays/Parking.md")?;
/// block_on(vault.write(&note, b"# Parking\n"))?;
/// assert_eq!(block_on(vault.read(&note))?, b"# Parking\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct FsVault {
    root: PathBuf,
    /// Serializes appends made through this vault, so each one lands as a whole.
    appends: Arc<Mutex<()>>,
    /// Serializes guarded (hash-then-rename) writes against each other, so the
    /// check and the rename are one step for vault callers (sync-protocol
    /// section 7.4 RC4). The app editor saves through a different path, so this
    /// narrows but cannot close the window against an in-app save; the engine
    /// still treats a mismatched path as skipped-dirty.
    guards: Arc<Mutex<()>>,
}

impl FsVault {
    /// Opens `root` as a vault. The folder must already exist.
    ///
    /// The path is made canonical once, so later checks compare real locations.
    ///
    /// ```
    /// use delu_native::{Error, FsVault};
    /// let missing = std::path::Path::new("/no/such/vault");
    /// assert!(matches!(FsVault::open(missing), Err(Error::Open { .. })));
    /// ```
    ///
    /// # Errors
    /// [`Error::Open`] if the folder is missing or cannot be read, and
    /// [`Error::NotADirectory`] if `root` is a file.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, Error> {
        let given = root.as_ref();
        let root = fs::canonicalize(given).map_err(|source| Error::Open {
            path: given.to_path_buf(),
            source,
        })?;
        if !root.is_dir() {
            return Err(Error::NotADirectory(given.to_path_buf()));
        }
        Ok(Self {
            root,
            appends: Arc::new(Mutex::new(())),
            guards: Arc::new(Mutex::new(())),
        })
    }

    /// The folder's canonical path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn list_now(&self, prefix: &str) -> Result<Vec<VaultPath>, PortError> {
        let prefix = prefix.trim_end_matches('/');
        if prefix.is_empty() {
            // A folder that is gone (unmounted, moved) is not an empty vault: a caller would
            // read "no files" as "every file was deleted".
            fs::metadata(&self.root).map_err(|e| port_error("", &e))?;
            return files_under(&self.root, &self.root, "");
        }
        let folder = VaultPath::new(prefix)?;
        let abs = resolve(&self.root, &folder)?;
        files_under(&self.root, &abs, folder.as_str())
    }

    fn read_now(&self, path: &VaultPath) -> Result<Vec<u8>, PortError> {
        let abs = resolve(&self.root, path)?;
        fs::read(&abs).map_err(|e| port_error(path.as_str(), &e))
    }

    fn write_now(&self, path: &VaultPath, bytes: &[u8]) -> Result<(), PortError> {
        let abs = resolve_target(&self.root, path)?;
        let access = access_for(path);
        create_parents(&abs, path.as_str(), access)?;
        write_atomic_as(&abs, bytes, access).map_err(|e| port_error(path.as_str(), &e))
    }

    fn append_now(&self, path: &VaultPath, bytes: &[u8]) -> Result<(), PortError> {
        let abs = resolve(&self.root, path)?;
        let access = access_for(path);
        create_parents(&abs, path.as_str(), access)?;
        let _guard = self.appends.lock().unwrap_or_else(PoisonError::into_inner);
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        if access == Access::Private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&abs)
            .map_err(|e| port_error(path.as_str(), &e))?;
        // A line log (`.jsonl`) whose last write was torn by a crash ends mid-line: start the new
        // record on a line of its own, so it is not glued to the torn one and lost with it.
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
            && ends_mid_line(&abs)
        {
            file.write_all(b"\n")
                .map_err(|e| port_error(path.as_str(), &e))?;
        }
        file.write_all(bytes)
            .map_err(|e| port_error(path.as_str(), &e))
    }

    fn remove_now(&self, path: &VaultPath) -> Result<(), PortError> {
        let abs = resolve(&self.root, path)?;
        fs::remove_file(&abs).map_err(|e| port_error(path.as_str(), &e))
    }

    fn rename_now(&self, from: &VaultPath, to: &VaultPath) -> Result<(), PortError> {
        let from_abs = resolve(&self.root, from)?;
        let to_abs = resolve(&self.root, to)?;
        if !exists(&from_abs, from.as_str())? {
            return Err(PortError::NotFound(from.as_str().to_owned()));
        }
        if exists(&to_abs, to.as_str())? {
            // Another spelling of the same name, on a disk that takes the two for one.
            return if self.respell(from, to)? {
                Ok(())
            } else {
                Err(PortError::AlreadyExists(to.as_str().to_owned()))
            };
        }
        // The check and the rename are two steps: another process could create `to` in
        // between, and the rename would then replace it.
        create_parents(&to_abs, to.as_str(), access_for(to))?;
        fs::rename(&from_abs, &to_abs).map_err(|e| port_error(from.as_str(), &e))?;
        self.drop_respelled_folders(from, to);
        Ok(())
    }

    /// Gives each folder of `from`, then its file, the spelling `to` has, where the disk takes
    /// the two spellings for one. False, with nothing changed, where `to` is another file.
    fn respell(&self, from: &VaultPath, to: &VaultPath) -> Result<bool, PortError> {
        let old: Vec<&str> = from.components().collect();
        let new: Vec<&str> = to.components().collect();
        if old.len() != new.len() {
            return Ok(false);
        }
        // Looked at whole before anything moves.
        let mut moves = Vec::new();
        let mut folder = self.root.clone();
        for (old, new) in old.iter().zip(&new) {
            let target = folder.join(new);
            if old != new {
                let names: Vec<_> = fs::read_dir(&folder)
                    .and_then(|entries| entries.map(|e| e.map(|e| e.file_name())).collect())
                    .map_err(|e| port_error(from.as_str(), &e))?;
                if !names.iter().any(|name| name == new) {
                    if !same_entry(&folder.join(old), &target) {
                        return Ok(false);
                    }
                    moves.push((folder.join(old), target.clone()));
                } else if names.iter().any(|name| name == old) {
                    return Ok(false);
                }
            }
            folder = target;
        }
        for (old, new) in moves {
            fs::rename(old, &new).map_err(|e| port_error(from.as_str(), &e))?;
            // A folder that folds names can report success and keep the old one, which would
            // later read as a rename back.
            if !listed(&new).map_err(|e| port_error(from.as_str(), &e))? {
                return Err(PortError::Io(format!("{from}: the name did not change")));
            }
        }
        Ok(true)
    }

    /// On a disk that keeps both spellings, a file moved to its folder's other spelling
    /// leaves the old folder behind: it goes once it is empty.
    fn drop_respelled_folders(&self, from: &VaultPath, to: &VaultPath) {
        if from.as_str().to_lowercase() != to.as_str().to_lowercase() {
            return;
        }
        let old: Vec<&str> = from.components().collect();
        let new: Vec<&str> = to.components().collect();
        for end in (1..old.len()).rev() {
            if old[..end] != new[..end] {
                let folder = old[..end]
                    .iter()
                    .fold(self.root.clone(), |dir, part| dir.join(part));
                // Refused while anything is in it.
                let _ = fs::remove_dir(folder);
            }
        }
    }

    fn stat_now(&self, path: &VaultPath) -> Result<Meta, PortError> {
        let abs = resolve(&self.root, path)?;
        let meta = fs::metadata(&abs).map_err(|e| port_error(path.as_str(), &e))?;
        let modified = meta.modified().map_err(|e| port_error(path.as_str(), &e))?;
        Ok(Meta {
            len: meta.len(),
            modified_ms: to_unix_ms(modified),
        })
    }
    fn write_guarded_now(
        &self,
        path: &VaultPath,
        expected_hash: &str,
        bytes: &[u8],
    ) -> Result<(), PortError> {
        let _guard = self.guards.lock().unwrap_or_else(PoisonError::into_inner);
        match self.read_now(path) {
            Ok(current) => {
                if sha256_hex(&current) != expected_hash {
                    return Err(PortError::Changed(path.as_str().to_owned()));
                }
            }
            Err(PortError::NotFound(_)) => {
                if !expected_hash.is_empty() {
                    return Err(PortError::Changed(path.as_str().to_owned()));
                }
            }
            Err(e) => return Err(e),
        }
        self.write_now(path, bytes)
    }

    fn remove_guarded_now(&self, path: &VaultPath, expected_hash: &str) -> Result<(), PortError> {
        let _guard = self.guards.lock().unwrap_or_else(PoisonError::into_inner);
        match self.read_now(path) {
            Ok(current) => {
                if sha256_hex(&current) != expected_hash {
                    return Err(PortError::Changed(path.as_str().to_owned()));
                }
            }
            Err(PortError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e),
        }
        self.remove_now(path)
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use core::fmt::Write as _;
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Creates the folders above `abs`, so a write into a new folder works.
fn create_parents(abs: &Path, shown: &str, access: Access) -> Result<(), PortError> {
    let Some(dir) = abs.parent() else {
        return Ok(());
    };
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    if access == Access::Private {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    #[cfg(not(unix))]
    let _ = access;
    builder.create(dir).map_err(|e| port_error(shown, &e))
}

/// Who may read what a write to `path` creates. Files under `.delu/` (voice transcripts,
/// sidecars, caches) are the app's own and hold derived text, so they are owner-only. The
/// user's note files keep the default umask, so other tools (sync clients, editors, backups
/// run by another account in a shared group) keep working.
/// True when the file at `abs` exists, is not empty, and its last byte is not a newline.
fn ends_mid_line(abs: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(abs) else {
        return false;
    };
    let mut last = [0u8; 1];
    f.seek(SeekFrom::End(-1)).is_ok() && f.read_exact(&mut last).is_ok() && last != *b"\n"
}

fn access_for(path: &VaultPath) -> Access {
    if path.components().next() == Some(".delu") {
        Access::Private
    } else {
        Access::Default
    }
}

/// Whether anything (file, folder or link) is at `abs`. A link is not followed.
/// Whether its folder lists the entry at `path` under exactly that name.
fn listed(path: &Path) -> std::io::Result<bool> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(false);
    };
    for entry in fs::read_dir(folder)? {
        if entry?.file_name() == name {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether two paths reach one entry of one folder.
#[cfg(unix)]
fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    matches!(
        (fs::symlink_metadata(a), fs::symlink_metadata(b)),
        (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino()
    )
}

/// Whether two paths reach one entry of one folder. Windows resolves a path to the spelling
/// on its disk.
#[cfg(not(unix))]
fn same_entry(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

fn exists(abs: &Path, shown: &str) -> Result<bool, PortError> {
    match fs::symlink_metadata(abs) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(port_error(shown, &e)),
    }
}

impl Vault for FsVault {
    fn place(&self) -> Option<String> {
        self.root.to_str().map(str::to_owned)
    }

    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        Box::pin(ready(self.list_now(prefix)))
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(ready(self.read_now(path)))
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.write_now(path, bytes)))
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.append_now(path, bytes)))
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.remove_now(path)))
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.rename_now(from, to)))
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        Box::pin(ready(self.stat_now(path)))
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(ready(self.write_guarded_now(path, expected_hash, bytes)))
    }

    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(ready(self.remove_guarded_now(path, expected_hash)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, FsVault) {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = FsVault::open(dir.path()).expect("vault");
        (dir, vault)
    }

    #[test]
    fn a_folder_that_is_gone_is_an_error_not_an_empty_vault() {
        use futures::executor::block_on;
        let (dir, vault) = vault();
        std::fs::remove_dir_all(dir.path()).expect("remove");
        assert!(block_on(vault.list("")).is_err());
    }

    /// On a disk that takes both spellings for one file (macOS, Windows) and on one that
    /// does not.
    #[test]
    fn a_new_spelling_renames_in_place() {
        use futures::executor::block_on;
        let (_dir, vault) = vault();
        let path = |p: &str| VaultPath::new(p).expect("path");
        let paths = || -> Vec<String> {
            let mut all: Vec<_> = block_on(vault.list(""))
                .expect("list")
                .iter()
                .map(ToString::to_string)
                .collect();
            all.sort();
            all
        };
        block_on(vault.write(&path("notes/deep/trial.md"), b"one")).expect("write");
        block_on(vault.write(&path("notes/other.md"), b"two")).expect("write");
        block_on(vault.rename(&path("notes/deep/trial.md"), &path("Notes/Deep/Trial.md")))
            .expect("rename");
        assert_eq!(
            block_on(vault.read(&path("Notes/Deep/Trial.md"))).expect("read"),
            b"one"
        );
        // The second file of the folder follows: already done where the disk folds names.
        block_on(vault.rename(&path("notes/other.md"), &path("Notes/other.md"))).expect("rename");
        assert_eq!(paths(), ["Notes/Deep/Trial.md", "Notes/other.md"]);
        // Another file is never renamed over.
        assert_eq!(
            block_on(vault.rename(&path("Notes/other.md"), &path("Notes/Deep/Trial.md"))),
            Err(PortError::AlreadyExists("Notes/Deep/Trial.md".into()))
        );
        assert_eq!(paths().len(), 2);
    }

    #[test]
    fn guarded_writes_refuse_changed_files() {
        use futures::executor::block_on;
        let (_dir, vault) = vault();
        let path = VaultPath::new("Plan.md").expect("path");
        block_on(vault.write(&path, b"one")).expect("write");
        let hash_one = sha256_hex(b"one");
        // Matching hash writes; stale hash refuses and leaves the file alone.
        block_on(vault.write_if_unchanged(&path, &hash_one, b"two")).expect("guarded write");
        assert_eq!(block_on(vault.read(&path)).expect("read"), b"two");
        let refused = block_on(vault.write_if_unchanged(&path, &hash_one, b"three"));
        assert!(
            matches!(refused, Err(PortError::Changed(_))),
            "stale write refused: {refused:?}"
        );
        assert_eq!(block_on(vault.read(&path)).expect("read"), b"two");
        // Guarded remove follows the same hash.
        let hash_two = sha256_hex(b"two");
        assert!(block_on(vault.remove_if_unchanged(&path, &hash_one)).is_err());
        block_on(vault.remove_if_unchanged(&path, &hash_two)).expect("guarded remove");
        assert!(matches!(
            block_on(vault.read(&path)),
            Err(PortError::NotFound(_))
        ));
        // Empty expected hash means the file must not exist.
        block_on(vault.write_if_unchanged(&path, "", b"new")).expect("create guarded");
        assert!(block_on(vault.write_if_unchanged(&path, "", b"again")).is_err());
    }
}
