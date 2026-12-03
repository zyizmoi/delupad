//! The [`Vault`] port: where notes live.

use crate::{PortError, PortFuture, VaultPath};

/// File metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Meta {
    /// Size in bytes.
    pub len: u64,
    /// Last modification time, Unix ms.
    pub modified_ms: i64,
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
}
