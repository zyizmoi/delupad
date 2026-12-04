//! The vault the reader works over: an in-memory mirror of the library's Markdown, plus
//! write-through of the `.delu/` sidecars to the library folder on native.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use delu_annot::{Access, FORMAT_PATH, Support};
use delu_ports::{MemoryVault, Meta, PortError, PortFuture, Vault, VaultPath};

/// Sidecar folder inside the library (never inside a note).
const SIDECARS: &str = ".delu";

/// A [`MemoryVault`] whose `.delu/` files are also kept in `root/.delu/` when `root` is set.
/// The notes themselves are never written to disk from here.
#[derive(Debug, Clone)]
pub(crate) struct SidecarVault {
    mem: MemoryVault,
    root: Option<PathBuf>,
    /// What this build may do with the vault's sidecars (the data format epoch, VERSIONING.md 6.3).
    access: Access,
    /// `.delu/format.json` has been checked (or written) since this vault was opened.
    stamped: Arc<AtomicBool>,
}

impl SidecarVault {
    /// An empty mirror; with `root`, existing sidecars are loaded and later changes persist there.
    pub(crate) fn new(root: Option<PathBuf>) -> Self {
        let access = root.as_ref().map_or(Access::ReadWrite, |r| {
            let text = delu_doc::vfs::read_to_string(r.join(FORMAT_PATH)).ok();
            Support::CURRENT.access(text.as_deref())
        });
        let v = Self {
            mem: MemoryVault::new(),
            root,
            access,
            stamped: Arc::new(AtomicBool::new(false)),
        };
        v.load_sidecars();
        v
    }

    /// Whether a newer Delu Pad has changed this vault's format: then nothing under `.delu/` is written.
    pub(crate) fn access(&self) -> Access {
        self.access
    }

    /// Fails for a change under `.delu/` when the vault is read-only.
    fn writable(&self, path: &VaultPath) -> Result<(), PortError> {
        match self.access.notice() {
            Some(notice) if path.as_str().starts_with(&format!("{SIDECARS}/")) => {
                Err(PortError::Unsupported(notice.into()))
            }
            _ => Ok(()),
        }
    }

    /// Creates `.delu/format.json` before the first sidecar is written, when the vault has none.
    /// A pre-release build writes the stable epoch (it never advances one). An existing file is left alone.
    fn stamp(&self, root: &std::path::Path) -> Result<(), PortError> {
        if self.stamped.swap(true, Ordering::Relaxed) {
            return Ok(());
        }
        let file = root.join(FORMAT_PATH);
        let existing = delu_doc::vfs::read_to_string(&file).ok();
        let Some(text) =
            Support::CURRENT.stamp(existing.as_deref(), crate::buildinfo::format_channel())
        else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(|e| PortError::Io(e.to_string()))?;
        }
        delu_doc::vfs::write(&file, text).map_err(|e| PortError::Io(e.to_string()))
    }

    /// Adds or replaces a mirrored note (not persisted).
    pub(crate) fn put_note(&self, path: &str, text: &str) -> Result<(), delu_ports::PathError> {
        self.mem.put(path, text)
    }

    fn disk_path(&self, path: &VaultPath) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        path.as_str()
            .starts_with(&format!("{SIDECARS}/"))
            .then(|| root.join(path.as_str()))
    }

    fn load_sidecars(&self) {
        let Some(root) = &self.root else { return };
        // the annotation logs, and the marks of the one-time repairs (any name, a note id)
        for (dir, ext) in [("annotations", ".jsonl"), ("repairs/front-quotes", "")] {
            let Ok(entries) = delu_doc::vfs::read_dir(root.join(SIDECARS).join(dir)) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.ends_with(ext) {
                    continue;
                }
                if let Ok(text) = delu_doc::vfs::read_to_string(e.path()) {
                    // An invalid name is skipped: it cannot be a sidecar we wrote.
                    let _ = self.mem.put(&format!("{SIDECARS}/{dir}/{name}"), &text);
                }
            }
        }
    }

    async fn persist(&self, path: &VaultPath) -> Result<(), PortError> {
        let Some(disk) = self.disk_path(path) else {
            return Ok(());
        };
        if let Some(root) = &self.root {
            self.stamp(root)?;
        }
        let bytes = self.mem.read(path).await?;
        if let Some(parent) = disk.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(|e| PortError::Io(e.to_string()))?;
        }
        delu_doc::vfs::write(&disk, bytes).map_err(|e| PortError::Io(e.to_string()))
    }
}

impl Vault for SidecarVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.mem.list(prefix)
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.mem.read(path)
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(path)?;
            self.mem.write(path, bytes).await?;
            self.persist(path).await
        })
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(path)?;
            self.mem.append(path, bytes).await?;
            self.persist(path).await
        })
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(path)?;
            self.mem.remove(path).await?;
            if let Some(disk) = self.disk_path(path) {
                let _ = delu_doc::vfs::remove_file(disk);
            }
            Ok(())
        })
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(from)?;
            self.writable(to)?;
            self.mem.rename(from, to).await
        })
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

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("delu-sidecar-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn the_first_sidecar_write_stamps_the_epoch_once() {
        let dir = temp();
        let v = SidecarVault::new(Some(dir.clone()));
        assert_eq!(v.access(), Access::ReadWrite);
        assert!(!dir.join(FORMAT_PATH).exists(), "opening writes nothing");
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        drive(v.append(&p, b"{}\n")).unwrap().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\":1}\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_vault_is_read_only_and_left_byte_for_byte() {
        let dir = temp();
        std::fs::create_dir_all(dir.join(".delu/annotations")).unwrap();
        std::fs::write(dir.join(FORMAT_PATH), "{\"epoch\": 2}").unwrap();
        std::fs::write(
            dir.join(".delu/annotations/n1.jsonl"),
            "{\"type\":\"future\"}\n",
        )
        .unwrap();
        let v = SidecarVault::new(Some(dir.clone()));
        assert!(v.access().is_read_only());
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let other = VaultPath::new(".delu/annotations/n2.jsonl").unwrap();
        // It can still read the sidecars, and mirror notes.
        assert_eq!(
            drive(v.read(&p)).unwrap().unwrap(),
            b"{\"type\":\"future\"}\n"
        );
        drive(v.write(&VaultPath::new("a.md").unwrap(), b"# a"))
            .unwrap()
            .unwrap();
        // It writes, deletes and moves nothing under .delu/.
        assert!(matches!(
            drive(v.append(&p, b"{}\n")).unwrap(),
            Err(PortError::Unsupported(_))
        ));
        assert!(matches!(
            drive(v.write(&other, b"{}\n")).unwrap(),
            Err(PortError::Unsupported(_))
        ));
        assert!(matches!(
            drive(v.remove(&p)).unwrap(),
            Err(PortError::Unsupported(_))
        ));
        assert!(matches!(
            drive(v.rename(&p, &other)).unwrap(),
            Err(PortError::Unsupported(_))
        ));
        assert_eq!(
            std::fs::read_to_string(dir.join(".delu/annotations/n1.jsonl")).unwrap(),
            "{\"type\":\"future\"}\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\": 2}"
        );
        assert!(!dir.join(".delu/annotations/n2.jsonl").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_garbled_format_file_is_read_only_too() {
        let dir = temp();
        std::fs::create_dir_all(dir.join(".delu")).unwrap();
        std::fs::write(dir.join(FORMAT_PATH), "{ half").unwrap();
        assert!(SidecarVault::new(Some(dir.clone())).access().is_read_only());
        let _ = std::fs::remove_dir_all(dir);
    }
}
