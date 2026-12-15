//! The vault the reader works over: an in-memory mirror of the library's Markdown, plus
//! write-through of the `.delu/` sidecars to the library folder on native.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use delu_annot::{Access, Channel, Epoch, FORMAT_PATH, Support, format_json, parse_format};
use delu_ports::{MemoryVault, Meta, PortError, PortFuture, Vault, VaultPath};

/// Sidecar folder inside the library (never inside a note).
const SIDECARS: &str = ".delu";

// The support table override below is thread-local, like the sync prefs:
// tests set it so a raise can be exercised before any release ships an
// epoch above 1.
#[cfg(test)]
thread_local! {
    static SUPPORT_OVERRIDE: std::cell::Cell<Option<Support>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_support_for_test(support: Option<Support>) {
    SUPPORT_OVERRIDE.with(|c| c.set(support));
}

pub(crate) fn support() -> Support {
    #[cfg(test)]
    {
        if let Some(s) = SUPPORT_OVERRIDE.with(std::cell::Cell::get) {
            return s;
        }
    }
    Support::CURRENT
}

/// The one place that decides where an append to a note's log goes: while an
/// id is moving between top-level folders its writes are held (memory only,
/// so the comments still show) and flushed, merged, to where the note ended
/// up — the destination on a landed move, here on a failed one. A landed
/// move leaves a redirect behind, so a check finishing afterwards still
/// appends to the new top's log through this vault.
#[derive(Debug, Default)]
pub(crate) struct AppendGate {
    /// Note ids whose move is running (writes deferred, not persisted).
    held: std::collections::HashSet<String>,
    /// Vault path -> latest memory text not yet on any disk.
    deferred: std::collections::HashMap<String, String>,
    /// Note id -> the top-level folder its log lives in now (after a move).
    redirect: std::collections::HashMap<String, PathBuf>,
}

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
    gate: Arc<std::sync::Mutex<AppendGate>>,
}

/// The note id a `.delu/` sidecar path belongs to, if it is one of the three
/// kinds (annotation log, pending reads, check-done mark).
fn sidecar_id(path: &str) -> Option<String> {
    for (dir, ext) in [
        (".delu/annotations/", ".jsonl"),
        (".delu/pending/", ".txt"),
        (".delu/repairs/front-quotes/", ""),
    ] {
        if let Some(rest) = path.strip_prefix(dir)
            && let Some(id) = rest.strip_suffix(ext)
            && !id.is_empty()
            && !id.contains('/')
        {
            return Some(id.to_string());
        }
    }
    None
}

/// Writes one deferred sidecar text to `root` (merge for logs, line-union for
/// pending reads, plain write otherwise), verified by re-reading logs.
fn flush_deferred(root: &std::path::Path, rel: &str, text: &str) {
    let disk = root.join(rel);
    if rel.starts_with(".delu/annotations/") {
        let prior = delu_doc::vfs::read_to_string(&disk).ok();
        let merged = delu_annot::merge_logs(text, prior.as_deref().unwrap_or(""))
            .unwrap_or_else(|_| text.to_string());
        if let Some(parent) = disk.parent() {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let _ = write_atomic(&disk, merged.as_bytes());
    } else if rel.starts_with(".delu/pending/") {
        let mut lines: Vec<String> = vec![];
        if let Ok(old) = delu_doc::vfs::read_to_string(&disk) {
            lines.extend(old.lines().map(str::to_owned));
        }
        for l in text.lines() {
            if !lines.iter().any(|x| x == l) {
                lines.push(l.to_string());
            }
        }
        if let Some(parent) = disk.parent() {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let _ = write_atomic(&disk, lines.join("\n").as_bytes());
    } else {
        if let Some(parent) = disk.parent() {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let _ = write_atomic(&disk, text.as_bytes());
    }
}

impl SidecarVault {
    /// An empty mirror; with `root`, existing sidecars are loaded and later changes persist there.
    pub(crate) fn new(root: Option<PathBuf>) -> Self {
        let access = root.as_ref().map_or(Access::ReadWrite, |r| {
            match read_format(r) {
                Ok(text) => support().access(text.as_deref()),
                // Present but unreadable is not missing (C08-04): read like a garbled file, so
                // nothing is written into a vault whose epoch this build could not check.
                Err(_) => support().access(Some("")),
            }
        });
        let v = Self {
            mem: MemoryVault::new(),
            root,
            access,
            stamped: Arc::new(AtomicBool::new(false)),
            gate: Arc::new(std::sync::Mutex::new(AppendGate::default())),
        };
        v.load_sidecars();
        v
    }

    /// Whether a newer Delupad has changed this vault's format: then nothing under `.delu/` is written.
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
        let Some(text) = support().stamp(existing.as_deref(), crate::buildinfo::format_channel())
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
        let root = self.effective_root(path)?;
        path.as_str()
            .starts_with(&format!("{SIDECARS}/"))
            .then(|| root.join(path.as_str()))
    }

    /// Where this sidecar's disk copy lives now: its note id's redirect (a
    /// landed move) or this vault's own root.
    fn effective_root(&self, path: &VaultPath) -> Option<PathBuf> {
        if let Some(id) = sidecar_id(path.as_str())
            && let Ok(g) = self.gate.lock()
            && let Some(root) = g.redirect.get(&id)
        {
            return Some(root.clone());
        }
        self.root.clone()
    }

    /// Whether writes to `path` are held (its note id is moving).
    fn is_held(&self, path: &VaultPath) -> bool {
        sidecar_id(path.as_str()).is_some_and(|id| {
            self.gate
                .lock()
                .map(|g| g.held.contains(&id))
                .unwrap_or(false)
        })
    }

    /// Whether `id`'s appends land in another top (a landed move).
    pub(crate) fn has_redirect(&self, id: &str) -> bool {
        self.gate
            .lock()
            .map(|g| g.redirect.contains_key(id))
            .unwrap_or(false)
    }

    /// Hold `id`'s appends in memory until `release_id`.
    pub(crate) fn gate_id(&self, id: &str) {
        if let Ok(mut g) = self.gate.lock() {
            g.held.insert(id.to_string());
        }
    }

    /// Let `id`'s appends go to disk again: merged into `dest` when the move
    /// landed there (and remembered there for later appends through this
    /// vault), or back to this vault's own root when it failed. Deferred
    /// writes leave this vault's memory when they land elsewhere.
    pub(crate) fn release_id(&self, id: &str, dest: Option<PathBuf>) {
        let deferred: Vec<(String, String)> = {
            let Ok(mut g) = self.gate.lock() else { return };
            g.held.remove(id);
            if let Some(root) = &dest {
                g.redirect.insert(id.to_string(), root.clone());
            }
            g.deferred
                .extract_if(|p, _| sidecar_id(p).as_deref() == Some(id))
                .collect()
        };
        let Some(root) = dest.clone().or_else(|| self.root.clone()) else {
            return;
        };
        for (path, text) in deferred {
            flush_deferred(&root, &path, &text);
            if dest.is_some()
                && let Ok(vp) = VaultPath::new(&path)
            {
                let _ = crate::delu_reader::bridge::drive(self.mem.remove(&vp));
            }
        }
    }

    fn load_sidecars(&self) {
        let Some(root) = &self.root else { return };
        // the annotation logs, and the marks of the one-time repairs (any name, a note id)
        for (dir, ext) in [
            ("annotations", ".jsonl"),
            ("repairs/front-quotes", ""),
            ("pending", ".txt"),
        ] {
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
        if let Some(root) = self.effective_root(path) {
            self.stamp(&root)?;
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
        if let Some(root) = self.effective_root(path) {
            self.stamp(&root)?;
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

/// How long an epoch backup is kept (VERSIONING.md 6.3.1: 30 days).
const EPOCH_BACKUP_DAYS_MS: u64 = 30 * 86_400_000;

/// The epoch `root`'s vault stands at: a missing `format.json` is epoch 1.
pub(crate) fn vault_epoch(root: &std::path::Path) -> Result<Epoch, String> {
    match read_format(root).map_err(|e| e.to_string())? {
        None => Ok(Epoch::FIRST),
        Some(text) => parse_format(&text).map_err(|e| e.to_string()),
    }
}

/// Raises `root`'s vault epoch: first copies the synced sidecars it would
/// change into `backup_root` (local app data, never the vault — sync would
/// spread the copy; kept 30 days), then writes the new `format.json`.
/// A backup failure raises nothing. Returns the new epoch, or `None` when
/// no raise was due. No sidecar is rewritten by the raise itself: nothing
/// above epoch 1 exists yet, so the format migration a real epoch 2 needs
/// hooks in between the backup and the write when it ships.
pub(crate) fn raise_epoch(
    root: &std::path::Path,
    backup_root: &std::path::Path,
    support: Support,
    channel: Channel,
    now_ms: u64,
) -> Result<Option<Epoch>, String> {
    let epoch = vault_epoch(root)?;
    let Some(target) = support.raise_to(epoch, channel) else {
        return Ok(None);
    };
    backup_sidecars(root, backup_root, epoch, now_ms)?;
    write_atomic(&root.join(FORMAT_PATH), format_json(target).as_bytes())
        .map_err(|e| e.to_string())?;
    prune_epoch_backups(backup_root, now_ms);
    Ok(Some(target))
}

/// Copies `format.json` and every `.delu/annotations` + `.delu/graph` log
/// into `before-format-<from>-<now_ms>/` under `backup_root`, mirroring the
/// vault-relative paths.
fn backup_sidecars(
    root: &std::path::Path,
    backup_root: &std::path::Path,
    from: Epoch,
    now_ms: u64,
) -> Result<(), String> {
    let dst = backup_root.join(format!("before-format-{from}-{now_ms}"));
    let copy = |rel: &std::path::Path| -> Result<(), String> {
        match delu_doc::vfs::read(root.join(rel)) {
            Ok(bytes) => {
                let to = dst.join(rel);
                if let Some(parent) = to.parent() {
                    delu_doc::vfs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                delu_doc::vfs::write(&to, bytes).map_err(|e| e.to_string())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    };
    copy(std::path::Path::new(FORMAT_PATH))?;
    for dir in ["annotations", "graph"] {
        let Ok(entries) = delu_doc::vfs::read_dir(root.join(SIDECARS).join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".jsonl") || name.starts_with('.') {
                continue;
            }
            copy(&std::path::Path::new(SIDECARS).join(dir).join(&name))?;
        }
    }
    Ok(())
}

/// Drops epoch backups older than the retention window (best-effort: a
/// leftover folder costs disk, never data).
fn prune_epoch_backups(backup_root: &std::path::Path, now_ms: u64) {
    let Ok(entries) = delu_doc::vfs::read_dir(backup_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(ms) = name
            .strip_prefix("before-format-")
            .and_then(|rest| rest.rsplit('-').next())
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if now_ms.saturating_sub(ms) > EPOCH_BACKUP_DAYS_MS {
            let _ = delu_doc::vfs::remove_dir_all(entry.path());
        }
    }
}

/// Quitting (or dropping the bridge) flushes held writes to this vault's own
/// root: nothing appended in memory is lost with the process. A move still
/// running at quit resolves from its journal at the next open instead.
impl Drop for SidecarVault {
    fn drop(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let Ok(mut g) = self.gate.lock() else {
            return;
        };
        for (path, text) in std::mem::take(&mut g.deferred) {
            flush_deferred(&root, &path, &text);
        }
        g.held.clear();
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
            if self.is_held(path) {
                if let Ok(text) = String::from_utf8(bytes.to_vec())
                    && let Ok(mut g) = self.gate.lock()
                {
                    g.deferred.insert(path.as_str().to_owned(), text);
                }
                return Ok(());
            }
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
            if self.is_held(path) {
                // Moving: memory only (the comment still shows), disk at release.
                self.mem.append(path, bytes).await?;
                let now = self.mem.read(path).await.unwrap_or_default();
                if let Ok(text) = String::from_utf8(now)
                    && let Ok(mut g) = self.gate.lock()
                {
                    g.deferred.insert(path.as_str().to_owned(), text);
                }
                return Ok(());
            }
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
            if self.is_held(path) {
                // The move owns the disk files until it lands or rolls back.
                if let Ok(mut g) = self.gate.lock() {
                    g.deferred.remove(path.as_str());
                }
                return Ok(());
            }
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

    fn support2() -> Support {
        Support::new(Epoch::new(2).unwrap(), Epoch::new(2).unwrap(), Epoch::FIRST)
            .expect("epoch-2 table")
    }

    #[test]
    fn a_raise_backs_up_sidecars_outside_the_vault_then_writes() {
        let dir = temp();
        let backups = temp();
        std::fs::create_dir_all(dir.join(".delu/annotations")).unwrap();
        std::fs::create_dir_all(dir.join(".delu/graph")).unwrap();
        std::fs::write(dir.join(FORMAT_PATH), "{\"epoch\":1}\n").unwrap();
        std::fs::write(dir.join(".delu/annotations/n1.jsonl"), "{}\n").unwrap();
        std::fs::write(dir.join(".delu/graph/relations.jsonl"), "{}\n").unwrap();
        std::fs::write(dir.join(".delu/annotations/.hidden.jsonl"), "x").unwrap();
        let now = 1_800_000_000_000u64;
        assert_eq!(
            support2().raise_to(vault_epoch(&dir).unwrap(), Channel::Stable),
            Epoch::new(2)
        );
        assert_eq!(
            raise_epoch(&dir, &backups, support2(), Channel::Stable, now).unwrap(),
            Epoch::new(2)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\":2}\n"
        );
        let kept = backups.join(format!("before-format-1-{now}"));
        assert_eq!(
            std::fs::read_to_string(kept.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\":1}\n"
        );
        assert!(kept.join(".delu/annotations/n1.jsonl").exists());
        assert!(kept.join(".delu/graph/relations.jsonl").exists());
        assert!(
            !kept.join(".delu/annotations/.hidden.jsonl").exists(),
            "dotfiles are not sidecars"
        );
        // Raising again is a no-op.
        assert_eq!(
            raise_epoch(&dir, &backups, support2(), Channel::Stable, now + 1).unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&backups);
    }

    #[test]
    fn a_prerelease_never_raises_and_a_failed_backup_blocks_the_raise() {
        let dir = temp();
        let backups = temp();
        std::fs::create_dir_all(dir.join(".delu")).unwrap();
        std::fs::write(dir.join(FORMAT_PATH), "{\"epoch\":1}\n").unwrap();
        assert_eq!(
            raise_epoch(&dir, &backups, support2(), Channel::Prerelease, 7).unwrap(),
            None
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\":1}\n"
        );
        // The backup root is a file: copying fails, nothing is raised.
        std::fs::write(&backups, "not a dir").unwrap();
        assert!(
            raise_epoch(&dir, &backups, support2(), Channel::Stable, 7).is_err(),
            "no backup, no raise"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(FORMAT_PATH)).unwrap(),
            "{\"epoch\":1}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&backups);
    }

    #[test]
    fn old_epoch_backups_are_pruned() {
        let backups = temp();
        // Names carry their creation ms; 31 days past the window is dropped.
        let old = backups.join("before-format-1-1000");
        let fresh = backups.join("before-format-1-2900000000");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        prune_epoch_backups(&backups, 3_000_000_000);
        assert!(!old.exists(), "31 days past is dropped");
        assert!(fresh.exists(), "inside the window is kept");
        let _ = std::fs::remove_dir_all(&backups);
    }
}
