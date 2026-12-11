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
            match read_format(r) {
                Ok(text) => Support::CURRENT.access(text.as_deref()),
                // Present but unreadable is not missing (C08-04): read like a garbled file, so
                // nothing is written into a vault whose epoch this build could not check.
                Err(_) => Support::CURRENT.access(Some("")),
            }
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
        let existing = read_format(root).map_err(|e| PortError::Io(e.to_string()))?;
        let Some(text) =
            Support::CURRENT.stamp(existing.as_deref(), crate::buildinfo::format_channel())
        else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(|e| PortError::Io(e.to_string()))?;
        }
        write_atomic(&file, text.as_bytes()).map_err(|e| PortError::Io(e.to_string()))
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
                // a leading dot is a temporary file of an interrupted write, never a sidecar
                if !name.ends_with(ext) || name.starts_with('.') {
                    continue;
                }
                if let Ok(text) = delu_doc::vfs::read_to_string(e.path()) {
                    // An invalid name is skipped: it cannot be a sidecar we wrote.
                    let _ = self.mem.put(&format!("{SIDECARS}/{dir}/{name}"), &text);
                }
            }
        }
    }

    /// Writes the whole of `path` from memory to disk, replacing the file in one step.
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
        write_atomic(&disk, &bytes).map_err(|e| PortError::Io(e.to_string()))
    }

    /// Appends `bytes` to `path` on disk, then takes the disk copy back into memory.
    ///
    /// The annotation logs are append-only on disk (A09-02): every window on a library has its own
    /// vault, and writing a window's in-memory snapshot over the file dropped the events another
    /// window had appended since it opened (a highlight, a margin note). Appending only the new
    /// lines keeps both, and reading the file back shows this window the other's events.
    /// Returns the file as it is now, or `None` when there is no disk copy (no root, or not a sidecar).
    fn append_disk(&self, path: &VaultPath, bytes: &[u8]) -> Result<Option<Vec<u8>>, PortError> {
        let Some(disk) = self.disk_path(path) else {
            return Ok(None);
        };
        if let Some(root) = &self.root {
            self.stamp(root)?;
        }
        let io = |e: std::io::Error| PortError::Io(e.to_string());
        if let Some(parent) = disk.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(io)?;
        }
        {
            use std::io::Write as _;
            let mut f = delu_doc::vfs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&disk)
                .map_err(io)?;
            // one write call for the whole batch of lines, so another window's append cannot land
            // between two of them
            f.write_all(bytes).map_err(io)?;
        }
        delu_doc::vfs::read(&disk).map(Some).map_err(io)
    }
}

/// The text of `root/.delu/format.json`: `None` when there is none, an error when it is there but
/// could not be read.
fn read_format(root: &std::path::Path) -> std::io::Result<Option<String>> {
    match delu_doc::vfs::read_to_string(root.join(FORMAT_PATH)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Replaces `file` in one step: a temporary file beside it, then a rename, so a crash or a sync
/// tool's read never sees a half-written sidecar (X03-06).
fn write_atomic(file: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = file.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        delu_doc::vfs::process_id(),
        uuid::Uuid::new_v4().simple()
    ));
    if let Err(e) = delu_doc::vfs::write(&tmp, bytes) {
        let _ = delu_doc::vfs::remove_file(&tmp);
        return Err(e);
    }
    delu_doc::vfs::rename(&tmp, file).inspect_err(|_| {
        let _ = delu_doc::vfs::remove_file(&tmp);
    })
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
            match self.append_disk(path, bytes)? {
                Some(now) => self.mem.write(path, &now).await,
                None => self.mem.append(path, bytes).await,
            }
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

    /// A09-02: two windows on one library each hold a vault over the same sidecars. Each one's
    /// events must survive the other's later append (the log is append-only on disk).
    #[test]
    fn two_vaults_on_one_library_keep_each_others_events() {
        let dir = temp();
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let one = SidecarVault::new(Some(dir.clone()));
        let two = SidecarVault::new(Some(dir.clone()));
        drive(one.append(&p, b"{\"from\":1}\n")).unwrap().unwrap();
        drive(two.append(&p, b"{\"from\":2}\n")).unwrap().unwrap();
        drive(one.append(&p, b"{\"from\":3}\n")).unwrap().unwrap();
        let disk = std::fs::read_to_string(dir.join(".delu/annotations/n1.jsonl")).unwrap();
        assert_eq!(disk, "{\"from\":1}\n{\"from\":2}\n{\"from\":3}\n");
        // the window that wrote last also reads what the other one added
        assert_eq!(
            drive(one.read(&p)).unwrap().unwrap(),
            disk.as_bytes(),
            "the vault sees the other window's event after its own append"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// C08-04: a format file that exists but cannot be read is not "missing": the vault opens read
    /// only and nothing stamps over it.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_format_file_is_read_only() {
        let dir = temp();
        // a directory where the file should be: reading it fails with something other than NotFound
        std::fs::create_dir_all(dir.join(FORMAT_PATH)).unwrap();
        let v = SidecarVault::new(Some(dir.clone()));
        assert!(v.access().is_read_only());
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
