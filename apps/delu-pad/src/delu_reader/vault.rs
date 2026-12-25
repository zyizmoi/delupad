//! The vault the reader works over: an in-memory mirror of the library's Markdown, plus
//! write-through of the `.delu/` sidecars to the library folder on native.

use std::path::PathBuf;
use std::sync::Arc;

use delu_annot::{Access, Channel, Epoch, FORMAT_PATH, Support, format_json, parse_format};
use delu_doc::vfs::PathExt as _;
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

/// What this vault remembers about settling: `dirty` paths failed their
/// last persist (the error went to the writer; the next write retries the
/// whole memory text — an event is never silently dropped), `settled`
/// remembers per note id the (end top, source log length) last settled
/// into, and `records` caches this top's move records by file length.
/// Writers themselves never look anything up: they append to this top's
/// own log; settle (here after a write, and in the store at open) is the
/// only thing that carries events across.
#[derive(Debug, Default)]
pub(crate) struct RecordFollow {
    dirty: std::collections::HashSet<String>,
    settled: std::collections::HashMap<String, (PathBuf, u64, String)>,
    records: Option<(u64, String, Vec<delu_doc::store::MoveRecord>)>,
}

/// What the append path did, counted for tests. Milliseconds multiply with
/// machine load; these counts do not, so a test can assert the work is one
/// write and one read-back per append whatever the machine is doing.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorkCounts {
    /// `write_all` calls on an annotation log (one per append batch).
    pub(crate) append_writes: u64,
    /// Bytes those writes put on disk.
    pub(crate) bytes_written: u64,
    /// Parses of `.delu/move-records.jsonl` (length-cached between them).
    pub(crate) records_reads: u64,
    /// Read-backs of the log after an append (one per append).
    pub(crate) log_reads: u64,
    /// Reads of a source log in settle (at most one per settle unit).
    pub(crate) settle_source_reads: u64,
}

/// A [`MemoryVault`] whose `.delu/` files are also kept in `root/.delu/` when `root` is set.
/// The notes themselves are never written to disk from here.
#[derive(Debug, Clone)]
pub(crate) struct SidecarVault {
    mem: MemoryVault,
    root: Option<PathBuf>,
    /// What this build may do with the vault's sidecars (the data format epoch).
    access: Access,
    /// Roots whose `.delu/format.json` this vault has checked (or written).
    stamped: Arc<std::sync::Mutex<std::collections::HashSet<PathBuf>>>,
    follow: Arc<std::sync::Mutex<RecordFollow>>,
    /// Work done, for tests only (zero size and no cost in a release).
    #[cfg(test)]
    work: Arc<std::sync::Mutex<WorkCounts>>,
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

/// (length, mtime) of a file, empty stamp when unreadable.
fn file_stamp(p: &std::path::Path) -> (u64, String) {
    match delu_doc::vfs::metadata(p) {
        Ok(m) => (
            m.len(),
            m.modified().map(|t| format!("{t:?}")).unwrap_or_default(),
        ),
        Err(_) => (0, String::new()),
    }
}

/// Settles `src_text` into the log at `dst`: appends only the lines the
/// target lacks (by event id), then verifies every source event id is
/// there. Mirrors the store's settle; the target's top must exist
/// (callers check) so nothing is created for a missing top.
fn settle_file(dst: &std::path::Path, src_text: &str) -> Result<(), PortError> {
    let io = |e: std::io::Error| PortError::Io(e.to_string());
    let dst_text = delu_doc::vfs::read_to_string(dst).unwrap_or_default();
    let ids_of = |text: &str| -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        let mut rest = text;
        while let Some(i) = rest.find("\"event_id\":\"") {
            rest = &rest[i + 12..];
            if let Some(j) = rest.find('"') {
                out.insert(rest[..j].to_string());
            }
        }
        out
    };
    let have = ids_of(&dst_text);
    let mut missing = String::new();
    for line in src_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let ev = line.find("\"event_id\":\"").and_then(|i| {
            let rest = &line[i + 12..];
            rest.find('"').map(|j| rest[..j].to_string())
        });
        let already = match &ev {
            Some(id) => have.contains(id),
            None => dst_text.contains(line),
        };
        if !already {
            missing.push_str(line);
            missing.push('\n');
        }
    }
    if !missing.is_empty() {
        if !dst_text.is_empty() && !dst_text.ends_with('\n') {
            missing.insert(0, '\n');
        }
        if let Some(parent) = dst.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(io)?;
        }
        use std::io::Write as _;
        let mut f = delu_doc::vfs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dst)
            .map_err(io)?;
        f.write_all(missing.as_bytes()).map_err(io)?;
    }
    let landed = delu_doc::vfs::read_to_string(dst).map_err(io)?;
    if ids_of(src_text).is_subset(&ids_of(&landed)) {
        Ok(())
    } else {
        Err(PortError::Io("settled comments did not verify".into()))
    }
}

/// Union of a sidecar's memory and disk texts: logs merge by event id,
/// other sidecars prefer memory (the writer's latest whole text), falling
/// back to disk when memory is empty.
fn union_sidecar(path: &str, mem: &[u8], disk: &[u8]) -> Vec<u8> {
    if path.starts_with(".delu/annotations/") {
        let (Ok(m), Ok(d)) = (std::str::from_utf8(mem), std::str::from_utf8(disk)) else {
            return mem.to_vec();
        };
        return delu_annot::merge_logs(m, d)
            .unwrap_or_else(|_| m.to_string())
            .into_bytes();
    }
    if mem.is_empty() {
        disk.to_vec()
    } else {
        mem.to_vec()
    }
}

/// The numbers on the notes' cards follow a comment log that is gone.
fn count_again(path: &VaultPath) {
    if path.as_str().starts_with(".delu/annotations/") {
        crate::comment_counts::log_changed();
    }
}

impl SidecarVault {
    /// The library root this vault persists sidecars under, if any.
    pub(crate) fn root(&self) -> Option<&std::path::Path> {
        self.root.as_deref()
    }

    #[cfg(test)]
    fn count(&self, f: impl FnOnce(&mut WorkCounts)) {
        if let Ok(mut g) = self.work.lock() {
            f(&mut g);
        }
    }

    /// A snapshot of the work counters (tests: load-independent, unlike ms).
    #[cfg(test)]
    pub(crate) fn work_counts(&self) -> WorkCounts {
        self.work.lock().map(|g| *g).unwrap_or_default()
    }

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
            stamped: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
            follow: Arc::new(std::sync::Mutex::new(RecordFollow::default())),
            #[cfg(test)]
            work: Arc::new(std::sync::Mutex::new(WorkCounts::default())),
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
        if let Ok(mut done) = self.stamped.lock()
            && !done.insert(root.to_path_buf())
        {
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
        let root = self.root.as_ref()?;
        path.as_str()
            .starts_with(&format!("{SIDECARS}/"))
            .then(|| root.join(path.as_str()))
    }

    fn mark_dirty(&self, path: &VaultPath, dirty: bool) {
        if let Ok(mut g) = self.follow.lock() {
            if dirty {
                g.dirty.insert(path.as_str().to_string());
            } else {
                g.dirty.remove(path.as_str());
            }
        }
    }

    fn is_dirty(&self, path: &VaultPath) -> bool {
        self.follow
            .lock()
            .map(|g| g.dirty.contains(path.as_str()))
            .unwrap_or(false)
    }

    /// This top's move records, re-read only when the file's (length,
    /// mtime) stamp changed (an equal-length replacement is not missed).
    fn cached_records(&self, root: &std::path::Path) -> Vec<delu_doc::store::MoveRecord> {
        let stamp = file_stamp(&root.join(".delu/move-records.jsonl"));
        if let Ok(mut g) = self.follow.lock() {
            if let Some((clen, cmt, records)) = &g.records
                && *clen == stamp.0
                && *cmt == stamp.1
            {
                return records.clone();
            }
            #[cfg(test)]
            self.count(|c| c.records_reads += 1);
            let records = delu_doc::store::read_move_records(root);
            g.records = Some((stamp.0, stamp.1, records.clone()));
            return records;
        }
        #[cfg(test)]
        self.count(|c| c.records_reads += 1);
        delu_doc::store::read_move_records(root)
    }

    /// After a successful write to an annotation log whose note has move
    /// records here: settle this id at once into the top its records point
    /// to (read-first: only missing events are appended there; an unchanged
    /// source length for the same end skips the read). A missing end top
    /// is left alone — settle there creates nothing. Errors are left for
    /// the next write or open to retry (the length memory only advances
    /// on success).
    fn settle_after_write(&self, path: &VaultPath) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(did) = sidecar_id(path.as_str()) else {
            return;
        };
        if !path.as_str().starts_with(".delu/annotations/") {
            return;
        }
        crate::comment_counts::log_changed();
        if !self.cached_records(&root).iter().any(|r| r.did == did) {
            return;
        }
        let (end, as_did) = delu_doc::store::resolve_move_chain(&root, &did);
        if end == root || !end.fs_is_dir() {
            return;
        }
        let src_log = root.join(path.as_str());
        let stamp = file_stamp(&src_log);
        if stamp.0 == 0 && !src_log.fs_exists() {
            return;
        }
        if self
            .follow
            .lock()
            .map(|g| g.settled.get(&did) == Some(&(end.clone(), stamp.0, stamp.1.clone())))
            .unwrap_or(false)
        {
            return;
        }
        #[cfg(test)]
        self.count(|c| c.settle_source_reads += 1);
        let Ok(text) = delu_doc::vfs::read_to_string(&src_log) else {
            return;
        };
        let dst_log = end.join(format!("{SIDECARS}/annotations/{as_did}.jsonl"));
        if settle_file(
            &dst_log,
            &delu_doc::store::carried_log(&text, as_did != did),
        )
        .is_ok()
            && let Ok(mut g) = self.follow.lock()
        {
            g.settled.insert(did, (end, stamp.0, stamp.1));
        }
    }

    /// Takes `id`'s log from this vault's own disk copy into memory (a
    /// settle landed events here while this bridge stood parked).
    pub(crate) fn ingest_disk_log(&self, id: &str) {
        let Ok(vp) = VaultPath::new(format!("{SIDECARS}/annotations/{id}.jsonl")) else {
            return;
        };
        let Some(disk) = self.disk_path(&vp) else {
            return;
        };
        if let Ok(text) = delu_doc::vfs::read_to_string(&disk) {
            let _ = crate::delu_reader::bridge::drive(self.mem.write(&vp, text.as_bytes()));
            crate::comment_counts::log_changed();
        }
    }

    /// Merges what another window wrote to `id`'s comment log into memory, keeping any event
    /// only this vault holds.
    pub(crate) fn merge_disk_log(&self, id: &str) {
        let Ok(vp) = VaultPath::new(format!("{SIDECARS}/annotations/{id}.jsonl")) else {
            return;
        };
        let Some(Ok(disk)) = self.disk_path(&vp).map(delu_doc::vfs::read) else {
            return;
        };
        let mem = crate::delu_reader::bridge::drive(self.mem.read(&vp))
            .and_then(Result::ok)
            .unwrap_or_default();
        let both = union_sidecar(vp.as_str(), &mem, &disk);
        if both != mem {
            crate::comment_counts::log_changed();
        }
        let _ = crate::delu_reader::bridge::drive(self.mem.write(&vp, &both));
    }

    fn load_sidecars(&self) {
        let Some(root) = &self.root else { return };
        // the annotation logs, and the marks of the one-time repairs (any name, a note id)
        for (dir, ext) in [
            ("annotations", ".jsonl"),
            ("repairs/front-quotes", ""),
            ("pending", ".txt"),
            ("drafts", ".json"),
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

    /// `path` as it is now: from disk when there is one (another window may
    /// have written since this vault was loaded), else from memory.
    pub(crate) fn read_current(&self, path: &VaultPath) -> Option<Vec<u8>> {
        match self.disk_path(path) {
            Some(disk) => delu_doc::vfs::read(disk).ok(),
            None => crate::delu_reader::bridge::drive(self.mem.read(path)).and_then(Result::ok),
        }
    }

    /// True when there is no file at `path`: one that is there and cannot be
    /// read is not absent.
    pub(crate) fn is_absent(&self, path: &VaultPath) -> bool {
        match self.disk_path(path) {
            Some(disk) => delu_doc::vfs::metadata(disk)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            None => matches!(
                crate::delu_reader::bridge::drive(self.mem.read(path)),
                Some(Err(PortError::NotFound(_)))
            ),
        }
    }

    /// Removes `path` from disk and memory, whether or not this vault had
    /// loaded it.
    pub(crate) fn drop_file(&self, path: &VaultPath) -> Result<(), PortError> {
        self.writable(path)?;
        if let Some(Err(e)) = crate::delu_reader::bridge::drive(self.mem.remove(path))
            && !matches!(e, PortError::NotFound(_))
        {
            return Err(e);
        }
        self.mark_dirty(path, false);
        count_again(path);
        match self.disk_path(path).map(delu_doc::vfs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(PortError::Io(e.to_string()))
            }
            _ => Ok(()),
        }
    }

    /// Writes the whole of `path` from memory to disk, replacing the file
    /// in one step. For annotations the memory text is first unioned with
    /// what is on disk (another window may have appended since).
    async fn persist(&self, path: &VaultPath) -> Result<(), PortError> {
        let Some(disk) = self.disk_path(path) else {
            return Ok(());
        };
        if let Some(root) = &self.root {
            self.stamp(root)?;
        }
        let mem_bytes = self.mem.read(path).await?;
        let disk_bytes = delu_doc::vfs::read(&disk).unwrap_or_default();
        let bytes = union_sidecar(path.as_str(), &mem_bytes, &disk_bytes);
        if bytes != mem_bytes {
            self.mem.write(path, &bytes).await?;
        }
        if let Some(parent) = disk.parent() {
            delu_doc::vfs::create_dir_all(parent).map_err(|e| PortError::Io(e.to_string()))?;
        }
        write_atomic(&disk, &bytes).map_err(|e| PortError::Io(e.to_string()))
    }

    /// Appends `bytes` to `path` on disk in one write at the end of the
    /// file (A09-02), then takes the disk copy back into memory. This is
    /// the normal append path: its cost does not depend on the log's size
    /// or on how many moves ever happened. `None` when there is no disk
    /// copy (no root, or not a sidecar).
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
            use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
            let mut f = delu_doc::vfs::OpenOptions::new()
                .create(true)
                .append(true)
                .read(true)
                .open(&disk)
                .map_err(io)?;
            // If the file does not end with a line break (a torn piece of
            // an earlier failed append, or another writer mid-line), this
            // append starts with one — in the same single write, so
            // nothing is ever shortened and another writer's bytes between
            // this check and the write stay intact. The reader skips the
            // torn line.
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let needs_nl = if len > 0 {
                f.seek(SeekFrom::Start(len - 1)).map_err(io)?;
                let mut last = [0u8; 1];
                f.read_exact(&mut last).map_err(io)?;
                last[0] != b'\n'
            } else {
                false
            };
            f.seek(SeekFrom::End(0)).map_err(io)?;
            let mut buf = Vec::with_capacity(bytes.len() + 1);
            if needs_nl {
                buf.push(b'\n');
            }
            buf.extend_from_slice(bytes);
            // one write call for the whole batch of lines, so another
            // window's append cannot land between two of them
            f.write_all(&buf).map_err(io)?;
            #[cfg(test)]
            self.count(|c| {
                c.append_writes += 1;
                c.bytes_written += buf.len() as u64;
            });
        }
        // The write landed; a failed read-back must not turn it into a
        // reported failure (a retry would write the comment twice).
        // Memory appends locally instead (the Ok(None) path).
        #[cfg(test)]
        self.count(|c| c.log_reads += 1);
        Ok(delu_doc::vfs::read(&disk).ok())
    }

    /// Persists `path` (whole memory text unioned to its own-top disk copy);
    /// a failure marks the path dirty and is returned, never ignored —
    /// the next write to the path retries the whole text.
    async fn persist_or_dirty(&self, path: &VaultPath) -> Result<(), PortError> {
        match self.persist(path).await {
            Ok(()) => {
                self.mark_dirty(path, false);
                Ok(())
            }
            Err(e) => {
                self.mark_dirty(path, true);
                Err(e)
            }
        }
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

/// How long an epoch backup is kept (30 days).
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
            // Memory takes the new text only if disk takes it too: on a
            // failed persist the prior text (unioned with what disk still
            // holds) is restored, so the change never shows as saved
            // while every later read disagrees. The caller still holds
            // the words and retries the whole text.
            let prior = self.mem.read(path).await.unwrap_or_default();
            self.mem.write(path, bytes).await?;
            if let Err(e) = self.persist_or_dirty(path).await {
                let disk = self
                    .disk_path(path)
                    .and_then(|d| delu_doc::vfs::read(&d).ok())
                    .unwrap_or_default();
                let restored = union_sidecar(path.as_str(), &prior, &disk);
                let _ = self.mem.write(path, &restored).await;
                return Err(e);
            }
            self.settle_after_write(path);
            Ok(())
        })
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(path)?;
            // A real append: one write at the end of this top's log file,
            // then memory takes the disk copy back (another window's
            // events included). After a failed whole-text persist the
            // path is dirty: memory is first re-unioned with disk, only
            // then appended to. A failure is returned with memory
            // untouched — the caller still holds the words and retries.
            if self.is_dirty(path) {
                self.persist_or_dirty(path).await?;
            }
            match self.append_disk(path, bytes) {
                Ok(Some(now)) => self.mem.write(path, &now).await?,
                Ok(None) => self.mem.append(path, bytes).await?,
                // Nothing was written, so memory must not gain the event
                // either: the card would show as saved while every later
                // read (and a relaunch) disagrees, and a retry would put
                // the same words in twice. The caller keeps the words in
                // its field and retries the submit, which writes the
                // comment exactly once. (A torn piece of a mid-write
                // failure stays on disk; the reader skips that line.)
                Err(e) => return Err(e),
            }
            self.settle_after_write(path);
            Ok(())
        })
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.writable(path)?;
            self.mem.remove(path).await?;
            self.mark_dirty(path, false);
            count_again(path);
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
        let dir = delu_doc::test_dir::test_dir("delu-sidecar");
        let v = SidecarVault::new(Some(dir.clone()));
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let note = VaultPath::new("a.md").unwrap();
        drive(v.append(&p, b"{}\n")).unwrap().unwrap();
        drive(v.write(&note, b"# a")).unwrap().unwrap();
        assert!(dir.join(".delu/annotations/n1.jsonl").exists());
        assert!(!dir.join("a.md").exists());
        let again = SidecarVault::new(Some(dir.clone()));
        assert_eq!(drive(again.read(&p)).unwrap().unwrap(), b"{}\n");
    }

    /// A torn piece (a failed append's partial line, no line break) is
    /// never shortened or removed: the next append from any writer starts
    /// with a line break in the same single write, so writer B's event
    /// appended after A's torn piece is intact and readable, and A's
    /// retry after it is readable too.
    #[test]
    fn a_torn_append_is_left_and_the_next_append_starts_a_new_line() {
        let dir = temp();
        let a = SidecarVault::new(Some(dir.clone()));
        let b = SidecarVault::new(Some(dir.clone()));
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let line = |ev: &str| {
            format!(
                "{{\"type\":\"created\",\"event_id\":\"{ev}\",\"at\":1,\"annotation\":{{\"id\":\"{ev}Q\",\"note_id\":\"n1\",\"kind\":\"comment\",\"by\":\"user\",\"anchor\":{{\"exact\":\"x\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":1}},\"title\":\"t\",\"body\":\"b\",\"confidence\":\"high\",\"severity\":\"low\",\"at\":1}}}}\n"
            )
        };
        drive(a.append(&p, line("EVA").as_bytes()))
            .unwrap()
            .unwrap();
        // A's next append fails torn (partial bytes, no line break) —
        // simulated directly, as a full disk would leave it.
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(dir.join(".delu/annotations/n1.jsonl"))
                .unwrap();
            f.write_all(b"{\"type\":\"created\",\"event_id\":\"EVTORN\"")
                .unwrap();
        }
        // Writer B appends after the torn piece.
        drive(b.append(&p, line("EVB").as_bytes()))
            .unwrap()
            .unwrap();
        let text = std::fs::read_to_string(dir.join(".delu/annotations/n1.jsonl")).unwrap();
        assert!(
            text.contains("EVTORN{\"type\"") || text.contains("\"EVTORN\"\n"),
            "the torn piece is still there, on its own line: {text}"
        );
        let evs: Vec<String> = delu_annot::parse_jsonl(&text)
            .events
            .iter()
            .map(|e| e.event_id().to_string())
            .collect();
        assert_eq!(evs, vec!["EVA", "EVB"], "B's event readable after the tear");
        // A's retry (its event again, whole) lands readable too.
        drive(a.append(&p, line("EVA2").as_bytes()))
            .unwrap()
            .unwrap();
        let text = std::fs::read_to_string(dir.join(".delu/annotations/n1.jsonl")).unwrap();
        let evs: Vec<String> = delu_annot::parse_jsonl(&text)
            .events
            .iter()
            .map(|e| e.event_id().to_string())
            .collect();
        assert_eq!(
            evs,
            vec!["EVA", "EVB", "EVA2"],
            "the retry is readable: {text}"
        );
    }

    fn temp() -> PathBuf {
        delu_doc::test_dir::test_dir("delu-sidecar")
    }

    fn event_line(ev: &str) -> String {
        format!(
            "{{\"type\":\"created\",\"event_id\":\"{ev}\",\"at\":1,\"annotation\":{{\"id\":\"{ev}Q\",\"note_id\":\"n1\",\"kind\":\"comment\",\"by\":\"user\",\"anchor\":{{\"exact\":\"x\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":1}},\"title\":\"t\",\"body\":\"b\",\"confidence\":\"high\",\"severity\":\"low\",\"at\":1}}}}\n"
        )
    }

    /// A failed append (disk blocked) changes nothing anywhere: memory
    /// does not gain the event, so the card never shows as saved; two
    /// failures and one success after the thaw still leave exactly one
    /// event in the file; a relaunch after a failure shows none.
    #[test]
    fn a_failed_append_writes_nothing_and_the_retry_writes_once() {
        let dir = temp();
        let v = SidecarVault::new(Some(dir.clone()));
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let disk = dir.join(".delu/annotations/n1.jsonl");
        // Block the log with a directory (what a frozen folder does).
        std::fs::create_dir_all(&disk).unwrap();
        let line = event_line("EV1");
        assert!(
            drive(v.append(&p, line.as_bytes())).unwrap().is_err(),
            "first try fails"
        );
        assert!(
            drive(v.append(&p, line.as_bytes())).unwrap().is_err(),
            "second try fails"
        );
        assert_eq!(
            drive(v.read(&p)).unwrap().unwrap_or_default(),
            Vec::<u8>::new(),
            "memory holds nothing: the comment does not show as saved"
        );
        // A relaunch here (quit after the failure) finds no event.
        let relaunched = SidecarVault::new(Some(dir.clone()));
        assert_eq!(
            drive(relaunched.read(&p)).unwrap().unwrap_or_default(),
            Vec::<u8>::new(),
            "after a relaunch there is none, never a phantom"
        );
        drop(relaunched);
        // Thaw: the retry lands exactly once.
        std::fs::remove_dir_all(&disk).unwrap();
        drive(v.append(&p, line.as_bytes())).unwrap().unwrap();
        let text = std::fs::read_to_string(&disk).unwrap();
        let evs: Vec<String> = delu_annot::parse_jsonl(&text)
            .events
            .iter()
            .map(|e| e.event_id().to_string())
            .collect();
        assert_eq!(
            evs,
            vec!["EV1"],
            "exactly one event after fail, fail, success"
        );
        assert_eq!(
            drive(v.read(&p)).unwrap().unwrap(),
            text.as_bytes(),
            "memory and disk agree"
        );
    }

    /// A failed whole-text write restores the prior text in memory: the
    /// edit never shows as saved, and the retry replaces the file once.
    #[test]
    fn a_failed_write_restores_the_prior_text() {
        let dir = temp();
        let v = SidecarVault::new(Some(dir.clone()));
        let p = VaultPath::new(".delu/annotations/n1.jsonl").unwrap();
        let disk = dir.join(".delu/annotations/n1.jsonl");
        drive(v.write(&p, event_line("EV1").as_bytes()))
            .unwrap()
            .unwrap();
        // Block the target: a directory where the file goes (the atomic
        // rename onto it fails).
        std::fs::remove_file(&disk).unwrap();
        std::fs::create_dir_all(&disk).unwrap();
        assert!(
            drive(v.write(&p, event_line("EV2").as_bytes()))
                .unwrap()
                .is_err(),
            "the write fails"
        );
        assert_eq!(
            drive(v.read(&p)).unwrap().unwrap(),
            event_line("EV1").as_bytes(),
            "memory restored to the prior text: the edit does not show as saved"
        );
        std::fs::remove_dir_all(&disk).unwrap();
        drive(v.write(&p, event_line("EV2").as_bytes()))
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&disk).unwrap(),
            event_line("EV2"),
            "the retry replaced the file once"
        );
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
    }

    #[test]
    fn a_garbled_format_file_is_read_only_too() {
        let dir = temp();
        std::fs::create_dir_all(dir.join(".delu")).unwrap();
        std::fs::write(dir.join(FORMAT_PATH), "{ half").unwrap();
        assert!(SidecarVault::new(Some(dir.clone())).access().is_read_only());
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
    }

    #[test]
    fn a_prerelease_never_raises_and_a_failed_backup_blocks_the_raise() {
        let dir = temp();
        // nothing there yet: below, a file takes its place
        let backups = temp().join("backups");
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
    }
}
