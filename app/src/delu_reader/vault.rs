//! The vault the reader works over: an in-memory mirror of the library's Markdown, plus
//! write-through of the `.delu/` sidecars to the library folder on native.

use std::path::PathBuf;

use delu_ports::{MemoryVault, Meta, PortError, PortFuture, Vault, VaultPath};

/// Sidecar folder inside the library (never inside a note).
const SIDECARS: &str = ".delu";

/// A [`MemoryVault`] whose `.delu/` files are also kept in `root/.delu/` when `root` is set.
/// The notes themselves are never written to disk from here.
#[derive(Debug, Clone)]
pub(crate) struct SidecarVault {
    mem: MemoryVault,
    root: Option<PathBuf>,
}

impl SidecarVault {
    /// An empty mirror; with `root`, existing sidecars are loaded and later changes persist there.
    pub(crate) fn new(root: Option<PathBuf>) -> Self {
        let v = Self { mem: MemoryVault::new(), root };
        v.load_sidecars();
        v
    }

    /// Adds or replaces a mirrored note (not persisted).
    pub(crate) fn put_note(&self, path: &str, text: &str) -> Result<(), delu_ports::PathError> {
        self.mem.put(path, text)
    }

    fn disk_path(&self, path: &VaultPath) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        path.as_str().starts_with(&format!("{SIDECARS}/")).then(|| root.join(path.as_str()))
    }

    fn load_sidecars(&self) {
        let Some(root) = &self.root else { return };
        let dir = root.join(SIDECARS).join("annotations");
        let Ok(entries) = fdl_core::vfs::read_dir(&dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".jsonl") {
                continue;
            }
            if let Ok(text) = fdl_core::vfs::read_to_string(e.path()) {
                // An invalid name is skipped: it cannot be a sidecar we wrote.
                let _ = self.mem.put(&format!("{SIDECARS}/annotations/{name}"), &text);
            }
        }
    }

    async fn persist(&self, path: &VaultPath) -> Result<(), PortError> {
        let Some(disk) = self.disk_path(path) else { return Ok(()) };
        let bytes = self.mem.read(path).await?;
        if let Some(parent) = disk.parent() {
            fdl_core::vfs::create_dir_all(parent).map_err(|e| PortError::Io(e.to_string()))?;
        }
        fdl_core::vfs::write(&disk, bytes).map_err(|e| PortError::Io(e.to_string()))
    }
}

impl Vault for SidecarVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.mem.list(prefix)
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.mem.read(path)
    }

    fn write<'a>(&'a self, path: &'a VaultPath, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.mem.write(path, bytes).await?;
            self.persist(path).await
        })
    }

    fn append<'a>(&'a self, path: &'a VaultPath, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.mem.append(path, bytes).await?;
            self.persist(path).await
        })
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.mem.remove(path).await?;
            if let Some(disk) = self.disk_path(path) {
                let _ = fdl_core::vfs::remove_file(disk);
            }
            Ok(())
        })
    }

    fn rename<'a>(&'a self, from: &'a VaultPath, to: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        self.mem.rename(from, to)
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        self.mem.stat(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delu_reader::bridge::drive;

    #[test]
    fn memory_only_without_root() {
        let v = SidecarVault::new(None);
        let p = VaultPath::new(".delu/annotations/x.jsonl").unwrap();
        drive(v.append(&p, b"a\n")).unwrap().unwrap();
        drive(v.append(&p, b"b\n")).unwrap().unwrap();
        assert_eq!(drive(v.read(&p)).unwrap().unwrap(), b"a\nb\n");
    }

    #[test]
    fn sidecars_persist_and_reload_but_notes_do_not() {
        let dir = std::env::temp_dir().join(format!("delu-sidecar-{}", uuid::Uuid::new_v4()));
        let v = SidecarVault::new(Some(dir.clone()));
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let note = VaultPath::new("a.md").unwrap();
        drive(v.append(&p, b"{}\n")).unwrap().unwrap();
        drive(v.write(&note, b"# a")).unwrap().unwrap();
        assert!(dir.join(".delu/annotations/n1.jsonl").exists());
        assert!(!dir.join("a.md").exists());
        let again = SidecarVault::new(Some(dir.clone()));
        assert_eq!(drive(again.read(&p)).unwrap().unwrap(), b"{}\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}
