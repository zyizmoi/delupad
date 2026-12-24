//! The [`Vault`] port: where notes live.

use crate::{PortError, PortFuture, VaultPath};
use sha2::{Digest, Sha256};

/// File metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Meta {
    /// Size in bytes.
    pub len: u64,
    /// Last modification time, Unix ms.
    pub modified_ms: i64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    use core::fmt::Write as _;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}
/// A folder of files (the user's notes), behind whatever storage the platform has.
///
/// Native: the file system. Web: OPFS or a picked folder. Paths are always [`VaultPath`]s.
/// Implementations create missing parent folders on write and append.
pub trait Vault {
    /// Lists files (not folders) under `prefix`, recursively, sorted.
    ///
    /// `prefix` is a folder path such as "Essays" (a trailing '/' is ignored); "" lists the
    /// whole vault. It matches whole path segments: "a" matches "a/x.md" but not "ab.md".
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>>;

    /// Reads a whole file. [`PortError::NotFound`] if it does not exist.
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>>;

    /// Replaces a file's content, creating it if needed.
    ///
    /// Must be atomic: a reader sees the old or the new content, never a mix (write a
    /// temporary file and rename it, or the platform's equivalent).
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>>;

    /// Appends to a file, creating it if needed. Used for the annotation event log, so a
    /// single call must not interleave with another append.
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>>;

    /// Deletes a file. [`PortError::NotFound`] if it does not exist.
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>>;

    /// Moves a file. [`PortError::NotFound`] if `from` is missing,
    /// [`PortError::AlreadyExists`] if `to` exists.
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>>;

    /// Size and modification time. [`PortError::NotFound`] if the file does not exist.
    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>>;

    /// Replaces a file only if its current content still hashes to
    /// `expected_hash` (hex SHA-256; the empty string means "must not
    /// exist"). This is the safe-apply check of the sync engine (§7.4):
    /// a file the person edited since the plan is left dirty for the next
    /// round instead of being overwritten. The default implementation
    /// re-reads and hashes here; adapters may override with an atomic
    /// compare-and-rename so the check and the write are one step.
    ///
    /// # Errors
    /// [`PortError::Changed`] when the content no longer matches,
    /// otherwise as [`Vault::write`].
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(async move {
            match self.read(path).await {
                Ok(current) => {
                    if sha256_hex(&current) != expected_hash {
                        return Err(PortError::Changed(path.as_str().to_string()));
                    }
                }
                Err(PortError::NotFound(_)) => {
                    if !expected_hash.is_empty() {
                        return Err(PortError::Changed(path.as_str().to_string()));
                    }
                }
                Err(e) => return Err(e),
            }
            self.write(path, bytes).await
        })
    }
    /// Where this folder is on this device, so that a copy of it can be told
    /// from the folder itself moved; `None` where a folder cannot be copied.
    fn place(&self) -> Option<String> {
        None
    }

    /// The bytes of `path` in the folder now at `place`, one
    /// [`Vault::place`] gave earlier; `None` when no such file is there.
    fn read_at<'a>(
        &'a self,
        _place: &'a str,
        _path: &'a VaultPath,
    ) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    /// Deletes a file only if its current content still hashes to
    /// `expected_hash` (hex SHA-256). A missing file is already deleted
    /// and answers Ok. The sync engine's delete counterpart to
    /// [`Vault::write_if_unchanged`]; adapters may override atomically.
    ///
    /// # Errors
    /// [`PortError::Changed`] when the content no longer matches,
    /// otherwise as [`Vault::remove`].
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(async move {
            match self.read(path).await {
                Ok(current) => {
                    if sha256_hex(&current) != expected_hash {
                        return Err(PortError::Changed(path.as_str().to_string()));
                    }
                }
                Err(PortError::NotFound(_)) => return Ok(()),
                Err(e) => return Err(e),
            }
            self.remove(path).await
        })
    }
}
