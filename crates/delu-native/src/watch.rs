//! Watching the vault folder for edits made by other programs (Obsidian, a sync tool).
//!
//! [`VaultWatcher`] reports debounced [`Change`]s as vault paths. [`apply`] feeds a batch to a
//! [`Workspace`], which re-indexes the notes and re-anchors their annotations from the old text
//! to the new text. Nothing is written to a note.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use delu_core::{Clock, Error as CoreError, IdGen, Vault, VaultPath, Workspace};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebouncedEventBatch, Debouncer, new_debouncer};

use crate::atomic::TEMP_PREFIX;
use crate::error::Error;

/// What happened to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeKind {
    /// The file was created or its content changed.
    Changed,
    /// The file is gone.
    Removed,
}

/// A file in the vault that changed on disk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    /// Where the file is, relative to the vault.
    pub path: VaultPath,
    /// What happened to it.
    pub kind: ChangeKind,
}

/// A batch from the watcher.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WatchBatch {
    /// Files that changed, each once, sorted by path.
    ///
    /// A folder (or the vault root) in a batch covers everything under it: FSEvents may coalesce
    /// a batch to an ancestor. When the batch names no file, that is reported as
    /// [`WatchBatch::Rescan`] instead, since the notes it covers cannot be known without
    /// reading them.
    Changes(Vec<Change>),
    /// The operating system dropped events (or too many arrived). Treat every file as possibly
    /// changed: [`apply`] re-reads the whole vault.
    Rescan,
    /// The stream itself is suspect: the OS dropped events or the backend reported an error.
    /// [`apply`] re-reads the whole vault, and the owner replaces the stream once (a replacement
    /// stream must never resume from a concrete event id without that full scan; see
    /// `vendor/notify/src/fsevent.rs`, the resume comment). A coalesced batch is [`Rescan`]:
    /// the stream is fine, only the paths are coarse.
    ///
    /// [`Rescan`]: WatchBatch::Rescan
    StreamLost,
}

/// The batches a watcher reports, and the one place it reads them.
///
/// [`VaultWatcher::start`] fills it from notify's debouncer; [`scripted`](Self::scripted) fills it
/// by hand. Both watchers and their tests read through this type, so a test drives the queue, the
/// empty-batch drop, [`WatchBatch::StreamLost`] and the wake rules the app runs with no OS watcher
/// and no clock. Zed's worktree tests do the same with `FakeFs` instead of the real filesystem
/// (`crates/fs/src/fs.rs`); its live watcher stays a separate smoke test
/// (`crates/fs/src/fs_watcher.rs`).
#[derive(Debug)]
pub struct WatchEventSource<B> {
    events: Receiver<Result<B, notify::Error>>,
}

impl<B> WatchEventSource<B> {
    /// A source fed by hand: returns it and the handle that sends batches.
    ///
    /// Tests use it to put the pipeline on synthetic events. A batch is taken as queued: the same
    /// `try_next`/`next_timeout` and `Rescan`/error mapping run as for the OS.
    #[must_use]
    pub fn scripted() -> (Self, ScriptedEvents<B>) {
        let (events, receiver) = mpsc::channel();
        (Self { events: receiver }, ScriptedEvents { events })
    }

    /// The next batch if one is ready, without waiting.
    #[must_use]
    pub fn try_next(&self) -> Option<Result<B, notify::Error>> {
        self.events.try_recv().ok()
    }

    /// The next batch, waiting up to `timeout` for it.
    #[must_use]
    pub fn next_timeout(&self, timeout: Duration) -> Option<Result<B, notify::Error>> {
        self.events.recv_timeout(timeout).ok()
    }
}

/// The writing half of a scripted [`WatchEventSource`].
#[derive(Debug)]
pub struct ScriptedEvents<B> {
    events: Sender<Result<B, notify::Error>>,
}

impl<B> ScriptedEvents<B> {
    /// Queues a batch for the watcher. A backend error is queued as one too: the watcher maps it
    /// to [`WatchBatch::StreamLost`].
    pub fn send(&self, batch: Result<B, notify::Error>) {
        // The receiver is gone when the watcher is dropped, as in the live handler.
        let _ = self.events.send(batch);
    }
}

/// Watches a vault folder and queues debounced batches of changes.
///
/// Edits that arrive within the debounce window are reported once. Files under `.git` and
/// temporary files from [`FsVault`](crate::FsVault) writes are never reported. Dropping the
/// watcher stops it.
///
/// ```
/// use std::time::Duration;
/// use delu_native::VaultWatcher;
///
/// let dir = tempfile::tempdir()?;
/// let watcher = VaultWatcher::start(dir.path(), Duration::from_millis(50))?;
/// assert!(watcher.try_next().is_none()); // nothing has changed yet
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct VaultWatcher {
    // Held so the watcher thread lives as long as this value. None for a scripted source.
    _debouncer: Option<Debouncer<RecommendedWatcher>>,
    events: WatchEventSource<WatchBatch>,
}

impl std::fmt::Debug for VaultWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultWatcher").finish_non_exhaustive()
    }
}

/// The vault-relative path of `path`, or `None` if it is outside `root` or inside the app's own
/// metadata (`.git`, `.delu`, temporary files). The root itself is `Some("")`: it covers the
/// whole vault. `.delu` is filtered here, not only downstream: a batch that names nothing but
/// a `.delu` directory (the graph cache flush writes its state there a minute after a build)
/// would otherwise coalesce to a directory-only batch — a [`WatchBatch::Rescan`] that re-reads
/// every note, at idle, for the app's own metadata write.
fn vault_rel(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for c in rel.components() {
        let name = c.as_os_str().to_str()?;
        if name == ".git" || name == ".delu" || name.starts_with(TEMP_PREFIX) {
            return None;
        }
        parts.push(name);
    }
    Some(parts.join("/"))
}

/// Maps an absolute path under `root` to the change it stands for, or `None` if it is not a
/// vault file we report. The batch path is [`batch_of`]; this is the single-path form its tests
/// read.
#[cfg(test)]
fn to_change(root: &Path, path: &Path) -> Option<Change> {
    let path_in_vault = VaultPath::new(vault_rel(root, path)?).ok()?;
    match fs::metadata(path) {
        Ok(m) if m.is_dir() => None,
        Ok(_) => Some(Change {
            path: path_in_vault,
            kind: ChangeKind::Changed,
        }),
        Err(_) => Some(Change {
            path: path_in_vault,
            kind: ChangeKind::Removed,
        }),
    }
}

/// The batch for the paths one debounced window reported.
///
/// FSEvents coalesces a batch to an ancestor directory instead of naming the children. A
/// directory path therefore covers its subtree, and a batch that names nothing else may stand
/// for a change filtered down to nothing: without this the app was never woken for a coalesced
/// edit. When the same batch names files too, the directory is a save's mtime event (Delu's own
/// writes are a temp file, a rename and the directory's mtime): re-reading every note after each
/// save would burn power, so the named files are the batch.
///
/// A path that is gone and has no file extension may have been a folder (trashed, moved or
/// renamed outside the app): its notes cannot be named any more, so the batch is a
/// [`WatchBatch::Rescan`] rather than one removal the app would drop as not a note.
fn batch_of(root: &Path, paths: &[PathBuf]) -> WatchBatch {
    let mut changes = Vec::new();
    let mut directory = false;
    let mut vanished_folder = false;
    for path in paths {
        let Some(rel) = vault_rel(root, path) else {
            continue;
        };
        let kind = match fs::metadata(path) {
            Ok(m) if m.is_dir() => {
                directory = true;
                continue;
            }
            Ok(_) => ChangeKind::Changed,
            Err(_) => ChangeKind::Removed,
        };
        if let Ok(path) = VaultPath::new(rel) {
            if kind == ChangeKind::Removed && path.extension().is_none() {
                vanished_folder = true;
            }
            changes.push(Change { path, kind });
        }
    }
    if vanished_folder || (directory && changes.is_empty()) {
        return WatchBatch::Rescan;
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes.dedup();
    WatchBatch::Changes(changes)
}

/// Queues one debounced window for the owner: maps the window's paths to vault changes, drops a
/// window that filtered down to nothing, and wakes the owner only for a batch worth reading.
/// notify reports dropped events (`MustScanSubDirs`, `UserDropped`, `KernelDropped`) as a
/// `Flag::Rescan` event, which the debouncer delivers as [`DebouncedEventBatch::Rescan`]; it must
/// reach the owner as [`WatchBatch::StreamLost`] so everything is read again *and* the stream is
/// replaced, even though it names no path. A window coalesced to an ancestor directory is the
/// milder [`WatchBatch::Rescan`] ([`batch_of`]).
fn queue_batch(
    root: &Path,
    res: Result<DebouncedEventBatch, notify::Error>,
    tx: &mpsc::Sender<Result<WatchBatch, notify::Error>>,
    wake: &impl Fn(),
) {
    let batch = res.map(|batch| match batch {
        DebouncedEventBatch::Events(events) => {
            let paths: Vec<PathBuf> = events.iter().map(|e| e.path.clone()).collect();
            batch_of(root, &paths)
        }
        _ => WatchBatch::StreamLost,
    });
    if matches!(&batch, Ok(WatchBatch::Changes(c)) if c.is_empty()) {
        // A calm window (Delu's own `.git` writes, say) is not a batch: nothing to queue or wake.
        return;
    }
    // The receiver is gone when the watcher is being dropped.
    if tx.send(batch).is_ok() {
        wake();
    }
}

impl VaultWatcher {
    /// Starts watching `root` and everything below it.
    ///
    /// `debounce` is how long a file must be calm before it is reported (a second or so suits
    /// editors that save in several steps).
    ///
    /// # Errors
    /// [`Error::Open`] if the folder cannot be read, or [`Error::Watch`] if the operating
    /// system cannot watch it.
    pub fn start(root: impl AsRef<Path>, debounce: Duration) -> Result<Self, Error> {
        Self::start_notifying(root, debounce, || {})
    }

    /// Like [`start`](Self::start), and calls `wake` after every batch worth reading is queued
    /// (never for a batch that filtered down to nothing). It runs on the watcher's own thread, so
    /// keep it short: send on a channel, wake a task. Between batches nothing runs at all, so a
    /// caller that waits on `wake` instead of polling [`try_next`](Self::try_next) sleeps while the
    /// folder is calm.
    ///
    /// ```
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    /// use std::sync::Arc;
    /// use std::time::Duration;
    /// use delu_native::VaultWatcher;
    ///
    /// let dir = tempfile::tempdir()?;
    /// let woken = Arc::new(AtomicUsize::new(0));
    /// let w = Arc::clone(&woken);
    /// let _watcher = VaultWatcher::start_notifying(dir.path(), Duration::from_millis(50), move || {
    ///     w.fetch_add(1, Ordering::SeqCst);
    /// })?;
    /// assert_eq!(woken.load(Ordering::SeqCst), 0); // calm folder, no wake-ups
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`start`](Self::start).
    pub fn start_notifying(
        root: impl AsRef<Path>,
        debounce: Duration,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, Error> {
        let given = root.as_ref();
        let root: PathBuf = fs::canonicalize(given).map_err(|source| Error::Open {
            path: given.to_path_buf(),
            source,
        })?;
        let (tx, events) = mpsc::channel();
        let base = root.clone();
        let mut debouncer = new_debouncer(debounce, move |res| {
            queue_batch(&base, res, &tx, &wake);
        })
        .map_err(Error::Watch)?;
        debouncer
            .watcher()
            .watch(&root, RecursiveMode::Recursive)
            .map_err(Error::Watch)?;
        Ok(Self {
            _debouncer: Some(debouncer),
            events: WatchEventSource { events },
        })
    }

    /// A watcher whose batches come from `source` rather than the OS.
    ///
    /// Tests feed it with [`WatchEventSource::scripted`]. The mapping, filtering, wake and
    /// [`WatchBatch::StreamLost`] rules are the live ones: only the source differs.
    #[must_use]
    pub fn from_source(source: WatchEventSource<WatchBatch>) -> Self {
        Self {
            _debouncer: None,
            events: source,
        }
    }

    /// The next batch if one is ready, without waiting. A batch that filtered down to nothing is
    /// skipped; a backend error is [`WatchBatch::StreamLost`].
    #[must_use]
    pub fn try_next(&self) -> Option<WatchBatch> {
        loop {
            match self.events.try_next() {
                Some(Ok(WatchBatch::Changes(c))) if c.is_empty() => {}
                Some(Err(_)) => return Some(WatchBatch::StreamLost),
                Some(Ok(batch)) => return Some(batch),
                None => return None,
            }
        }
    }

    /// The next batch, waiting up to `timeout` for it. `None` if nothing changed in that time.
    #[must_use]
    pub fn next_timeout(&self, timeout: Duration) -> Option<WatchBatch> {
        match self.events.next_timeout(timeout) {
            Some(Ok(WatchBatch::Changes(c))) if c.is_empty() => None,
            Some(Err(_)) => Some(WatchBatch::StreamLost),
            Some(Ok(batch)) => Some(batch),
            None => None,
        }
    }
}

/// A batch from [`PathWatcher`]: raw paths, with no vault mapping.
///
/// A reported path is the change itself or a directory above it: FSEvents coalesces a batch to
/// the watched root (with a must-scan-subdirs flag) instead of naming the child. Treat a path as
/// covering everything under it, and a batch as covering every change it might stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathBatch {
    /// The paths the OS reported, sorted and deduplicated. A directory event is as interesting
    /// as a file's: a new empty folder is a change too.
    Changed(Vec<PathBuf>),
    /// The operating system dropped events (or too many arrived): re-read everything.
    Rescan,
}

/// Watches arbitrary files and folders and wakes a task when they change.
///
/// This is the app's general watcher (the folders list, the theme files, each top-level folder).
/// [`VaultWatcher`] is for the library itself: it maps to vault paths and filters directories,
/// `.git` and its own temporary files. Here nothing is mapped or filtered, and each path carries
/// its own recursion flag. The `wake` callback runs on the watcher's thread, so keep it short
/// (send on a channel); between batches nothing runs.
///
/// **Idle cost.** On macOS `notify`'s FSEvents backend re-checks its run loop every 0.5 s
/// (`RUNLOOP_STOP_RECHECK_SECONDS`), so one watcher wakes about twice a second even while the
/// folders are calm; inotify and the Windows backends block. Keep one watcher per app area
/// rather than one per path, and measure before adding another.
///
/// ```
/// use std::time::Duration;
/// use delu_native::PathWatcher;
/// let dir = tempfile::tempdir()?;
/// let watcher = PathWatcher::start(&[(dir.path().to_path_buf(), false)], Duration::from_millis(50), || {})?;
/// assert!(watcher.try_next().is_none()); // nothing has changed yet
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PathWatcher {
    // Held so the watcher thread lives as long as this value. None for a scripted source.
    _debouncer: Option<Debouncer<RecommendedWatcher>>,
    events: WatchEventSource<PathBatch>,
}

impl std::fmt::Debug for PathWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PathWatcher").finish_non_exhaustive()
    }
}

/// Handles one batch from notify's debouncer: sort and dedupe its paths, drop a batch that has
/// nothing in it, and otherwise queue it and wake the owner. notify calls it on its own thread.
struct Batches<W> {
    events: mpsc::Sender<Result<PathBatch, notify::Error>>,
    wake: W,
}

impl<W: Fn()> Batches<W> {
    fn handle(&self, res: Result<DebouncedEventBatch, notify::Error>) {
        let batch = res.map(|batch| match batch {
            DebouncedEventBatch::Events(events) => {
                let mut paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
                paths.sort();
                paths.dedup();
                PathBatch::Changed(paths)
            }
            _ => PathBatch::Rescan,
        });
        // A window that coalesced down to nothing (Delu's own `.git` writes, say) is not a batch
        // worth reading: skip the queue and the wake.
        let worth = !matches!(&batch, Ok(PathBatch::Changed(paths)) if paths.is_empty());
        // The receiver is gone when the watcher is being dropped.
        if worth && self.events.send(batch).is_ok() {
            (self.wake)();
        }
    }
}

impl PathWatcher {
    /// Watches `paths`, each with its recursion flag, and calls `wake` after every batch worth
    /// reading is queued. Every path must exist: a watch on a missing path is an error.
    ///
    /// # Errors
    /// [`Error::Watch`] if the operating system cannot watch one of the paths.
    pub fn start(
        paths: &[(std::path::PathBuf, bool)],
        debounce: Duration,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, Error> {
        let (tx, events) = mpsc::channel();
        let batches = Batches { events: tx, wake };
        let mut debouncer =
            new_debouncer(debounce, move |res| batches.handle(res)).map_err(Error::Watch)?;
        // One watch per path: a folder that is both a top-level folder (recursive) and another
        // one's parent (not) is watched once, recursively.
        let mut merged: std::collections::BTreeMap<&Path, bool> = std::collections::BTreeMap::new();
        for (path, recursive) in paths {
            *merged.entry(path.as_path()).or_insert(false) |= *recursive;
        }
        for (path, recursive) in merged {
            let mode = if recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            debouncer
                .watcher()
                .watch(path, mode)
                .map_err(Error::Watch)?;
        }
        Ok(Self {
            _debouncer: Some(debouncer),
            events: WatchEventSource { events },
        })
    }

    /// A watcher whose batches come from `source` rather than the OS.
    ///
    /// Tests feed it with [`WatchEventSource::scripted`]. The sorting, deduplication, empty-batch
    /// drop and [`PathBatch::Rescan`] mapping are the live ones: only the source differs.
    #[must_use]
    pub fn from_source(source: WatchEventSource<PathBatch>) -> Self {
        Self {
            _debouncer: None,
            events: source,
        }
    }

    /// The next batch if one is ready, without waiting. A backend error is reported as
    /// [`PathBatch::Rescan`], since events may have been lost.
    #[must_use]
    pub fn try_next(&self) -> Option<PathBatch> {
        loop {
            match self.events.try_next() {
                Some(Ok(PathBatch::Changed(paths))) if paths.is_empty() => {}
                Some(Ok(batch)) => return Some(batch),
                Some(Err(_)) => return Some(PathBatch::Rescan),
                None => return None,
            }
        }
    }
}

/// Tells the workspace about files other programs changed, so its index and its annotations'
/// anchors follow the new text.
///
/// * A changed note is re-read and re-indexed, and its annotations are re-anchored from the old
///   text to the new (see [`Workspace::external_change`]). Files that are not notes are ignored.
/// * A removed note leaves the index; its annotation log stays in the vault.
/// * [`WatchBatch::Rescan`] re-reads every note and drops the ones that are gone.
///
/// Returns how many notes were updated. Writes made by Delu itself come back as changes too and
/// cost nothing: a note whose text did not change is left alone.
///
/// # Errors
/// The first failure from the vault or the workspace (a file that is not UTF-8, say). Files
/// after it are not applied; call again with the batch to retry.
pub async fn apply<V: Vault, C: Clock, I: IdGen>(
    ws: &mut Workspace<V, C, I>,
    batch: &WatchBatch,
) -> Result<usize, CoreError> {
    let mut updated = 0;
    match batch {
        WatchBatch::Changes(changes) => {
            for c in changes {
                updated += usize::from(apply_one(ws, c).await?);
            }
        }
        WatchBatch::Rescan | WatchBatch::StreamLost => {
            let listed = ws.vault().list("").await.map_err(CoreError::from)?;
            let gone: Vec<VaultPath> = ws
                .notes()
                .map(|n| n.path.clone())
                .filter(|p| !listed.contains(p))
                .collect();
            for p in &gone {
                ws.external_remove(p);
                updated += 1;
            }
            for path in listed {
                let c = Change {
                    path,
                    kind: ChangeKind::Changed,
                };
                updated += usize::from(apply_one(ws, &c).await?);
            }
        }
    }
    Ok(updated)
}

/// Applies one change; true if a note's index entry was touched.
async fn apply_one<V: Vault, C: Clock, I: IdGen>(
    ws: &mut Workspace<V, C, I>,
    change: &Change,
) -> Result<bool, CoreError> {
    let known = ws.note(&change.path).is_some();
    match change.kind {
        ChangeKind::Removed => {
            ws.external_remove(&change.path);
            Ok(known)
        }
        ChangeKind::Changed => {
            let bytes = match ws.vault().read(&change.path).await {
                Ok(b) => b,
                // Gone again before we got to it.
                Err(delu_ports::PortError::NotFound(_)) => {
                    ws.external_remove(&change.path);
                    return Ok(known);
                }
                Err(e) => return Err(e.into()),
            };
            let before = ws.text(&change.path).map(str::to_owned);
            ws.external_change(&change.path, &bytes).await?;
            Ok(ws.text(&change.path).map(str::to_owned) != before)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn files_map_to_vault_paths() {
        let dir = root();
        fs::create_dir(dir.path().join("Essays")).unwrap();
        fs::write(dir.path().join("Essays/a.md"), "x").unwrap();
        let c = to_change(dir.path(), &dir.path().join("Essays/a.md")).unwrap();
        assert_eq!(c.path.as_str(), "Essays/a.md");
        assert_eq!(c.kind, ChangeKind::Changed);
        let gone = to_change(dir.path(), &dir.path().join("Essays/b.md")).unwrap();
        assert_eq!(gone.kind, ChangeKind::Removed);
    }

    #[test]
    fn folders_git_temp_files_and_outsiders_are_skipped() {
        let dir = root();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::create_dir(dir.path().join("Essays")).unwrap();
        fs::write(dir.path().join(".git/HEAD"), "x").unwrap();
        fs::write(dir.path().join(format!("{TEMP_PREFIX}123")), "x").unwrap();
        assert_eq!(to_change(dir.path(), &dir.path().join("Essays")), None);
        assert_eq!(to_change(dir.path(), &dir.path().join(".git/HEAD")), None);
        assert_eq!(to_change(dir.path(), &dir.path().join(".git")), None);
        assert_eq!(
            to_change(dir.path(), &dir.path().join(".delu/library")),
            None
        );
        assert_eq!(
            to_change(dir.path(), &dir.path().join(format!("{TEMP_PREFIX}123"))),
            None
        );
        assert_eq!(to_change(dir.path(), Path::new("/somewhere/else.md")), None);
        assert_eq!(to_change(dir.path(), dir.path()), None);
    }

    #[test]
    fn a_batch_on_an_ancestor_covers_the_notes_below_it() {
        let dir = root();
        let file = dir.path().join("Essays/a.md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "x").unwrap();
        // FSEvents coalesces a write to the watched root, or to the folder above the file: with
        // no file named, the batch stands for everything under it.
        assert_eq!(
            batch_of(dir.path(), &[dir.path().to_path_buf()]),
            WatchBatch::Rescan
        );
        assert_eq!(
            batch_of(dir.path(), &[dir.path().join("Essays")]),
            WatchBatch::Rescan
        );
        // A file is still a file, and the app's own folders stay silent.
        assert!(matches!(
            batch_of(dir.path(), std::slice::from_ref(&file)),
            WatchBatch::Changes(changes) if changes.len() == 1
        ));
        fs::create_dir_all(dir.path().join(".git/objects")).unwrap();
        assert_eq!(
            batch_of(dir.path(), &[dir.path().join(".git/objects")]),
            WatchBatch::Changes(Vec::new())
        );
        // The app's own metadata under `.delu` (the graph cache flush writes there a minute
        // after a build) is silent the same way: a directory-only batch there is an empty
        // batch, never the `Rescan` a directory-only batch elsewhere stands for — that
        // rescan re-read every note at idle for Delu's own write.
        let delu_dir = dir.path().join(".delu/library/graph/abc");
        fs::create_dir_all(&delu_dir).unwrap();
        fs::write(delu_dir.join("checked.txt"), "x").unwrap();
        assert_eq!(
            batch_of(dir.path(), std::slice::from_ref(&delu_dir)),
            WatchBatch::Changes(Vec::new())
        );
        assert_eq!(
            batch_of(dir.path(), &[delu_dir.join("checked.txt")]),
            WatchBatch::Changes(Vec::new())
        );
        // A save by Delu itself names the note and its folder: the note is the batch, not a
        // whole-vault rescan.
        assert!(matches!(
            batch_of(dir.path(), &[dir.path().to_path_buf(), file]),
            WatchBatch::Changes(changes) if changes.len() == 1
        ));
    }

    #[test]
    fn a_folder_removed_or_renamed_outside_the_app_rescans() {
        let dir = root();
        // The folder "Trip" (with Trip/a.md) was moved to the trash: it no longer exists, so
        // its notes cannot be named.
        assert_eq!(
            batch_of(dir.path(), &[dir.path().join("Trip")]),
            WatchBatch::Rescan
        );
        // A rename names the old folder (gone) and the new one.
        fs::create_dir_all(dir.path().join("Trip 2")).unwrap();
        assert_eq!(
            batch_of(
                dir.path(),
                &[dir.path().join("Trip"), dir.path().join("Trip 2")]
            ),
            WatchBatch::Rescan
        );
        // A removed note is still just a removal.
        assert!(matches!(
            batch_of(dir.path(), &[dir.path().join("gone.md")]),
            WatchBatch::Changes(c) if c.len() == 1 && c[0].kind == ChangeKind::Removed
        ));
    }

    /// One debounced window: a change per path (however many raw saves made it), the app's own
    /// `.git` and temporary files filtered out, an empty window dropped without a wake, and a
    /// window that named only a directory reported as the milder [`WatchBatch::Rescan`]. This is
    /// the debounce contract the app reads (notify's window coalesces; this mapping is ours).
    #[test]
    fn a_window_maps_to_one_change_per_path_and_wakes_only_when_worth_reading() {
        use notify_debouncer_mini::{DebouncedEvent, DebouncedEventKind};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = root();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::create_dir_all(dir.path().join("Essays")).unwrap();
        let a = dir.path().join("Essays/a.md");
        fs::write(&a, "x").unwrap();
        let (tx, batches) = mpsc::channel();
        let woken = AtomicUsize::new(0);
        let wake = || {
            woken.fetch_add(1, Ordering::SeqCst);
        };
        // Several quick saves arrive once, and the app's own files are never reported.
        let save = DebouncedEvent::new(a.clone(), DebouncedEventKind::Any);
        let git = DebouncedEvent::new(dir.path().join(".git/HEAD"), DebouncedEventKind::Any);
        queue_batch(
            dir.path(),
            Ok(DebouncedEventBatch::Events(vec![save.clone(), save, git])),
            &tx,
            &wake,
        );
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(WatchBatch::Changes(changes)))
                    if changes
                        == vec![Change {
                            path: VaultPath::new("Essays/a.md").unwrap(),
                            kind: ChangeKind::Changed,
                        }]
            ),
            "one change for the saves, and none for .git"
        );
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        // A calm window (Delu's own `.git` writes, say) queues nothing and wakes nobody.
        queue_batch(
            dir.path(),
            Ok(DebouncedEventBatch::Events(Vec::new())),
            &tx,
            &wake,
        );
        assert!(batches.try_recv().is_err(), "an empty window is not queued");
        assert_eq!(woken.load(Ordering::SeqCst), 1, "and wakes nobody");
        // A window coalesced to an ancestor names no file: everything under it may have changed.
        let folder = DebouncedEvent::new(dir.path().join("Essays"), DebouncedEventKind::Any);
        queue_batch(
            dir.path(),
            Ok(DebouncedEventBatch::Events(vec![folder])),
            &tx,
            &wake,
        );
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(WatchBatch::Rescan))
            ),
            "a coalesced window reads the vault, not the stream"
        );
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        // A delete is a Removed change; a missing file is never a directory or an error.
        let gone = DebouncedEvent::new(dir.path().join("Essays/gone.md"), DebouncedEventKind::Any);
        queue_batch(
            dir.path(),
            Ok(DebouncedEventBatch::Events(vec![gone])),
            &tx,
            &wake,
        );
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(WatchBatch::Changes(changes)))
                    if changes
                        == vec![Change {
                            path: VaultPath::new("Essays/gone.md").unwrap(),
                            kind: ChangeKind::Removed,
                        }]
            ),
            "the delete is a Removed change"
        );
        assert_eq!(woken.load(Ordering::SeqCst), 3);
    }

    /// A dropped batch is not a coalesced one: `notify` flags `MustScanSubDirs`, `UserDropped`
    /// and `KernelDropped` as `Flag::Rescan`, the debouncer turns that into
    /// [`DebouncedEventBatch::Rescan`], and it must reach the owner as
    /// [`WatchBatch::StreamLost`] (a full re-read plus a stream replacement) and wake it.
    #[test]
    fn a_notify_drop_flag_reaches_the_owner_as_a_lost_stream() {
        use notify::event::{EventKind, Flag};
        let dir = root();
        let event = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert!(
            event.need_rescan(),
            "the flag is what the debouncer keys on"
        );
        let (tx, batches) = mpsc::channel();
        let woken = std::sync::atomic::AtomicUsize::new(0);
        queue_batch(dir.path(), Ok(DebouncedEventBatch::Rescan), &tx, &|| {
            woken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(WatchBatch::StreamLost))
            ),
            "the drop is queued as a lost stream"
        );
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// The read side, driven through the injected source: no OS watcher, no sleeps, no deadline.
    /// An empty batch is skipped, a backend error becomes [`WatchBatch::StreamLost`], and a
    /// dropped watcher stops the source.
    #[test]
    fn a_scripted_source_feeds_the_read_side() {
        let (source, scripted) = WatchEventSource::scripted();
        let watcher = VaultWatcher::from_source(source);
        assert_eq!(watcher.try_next(), None, "a calm source reports nothing");
        scripted.send(Ok(WatchBatch::Changes(Vec::new())));
        scripted.send(Ok(WatchBatch::Changes(vec![Change {
            path: VaultPath::new("a.md").unwrap(),
            kind: ChangeKind::Removed,
        }])));
        assert!(
            matches!(
                watcher.try_next(),
                Some(WatchBatch::Changes(c)) if c.len() == 1
            ),
            "the empty batch is skipped and the change is delivered"
        );
        assert_eq!(watcher.try_next(), None);
        scripted.send(Err(notify::Error::generic("backend failed")));
        assert_eq!(watcher.try_next(), Some(WatchBatch::StreamLost));
        scripted.send(Ok(WatchBatch::Rescan));
        assert_eq!(
            watcher.next_timeout(Duration::from_secs(5)),
            Some(WatchBatch::Rescan)
        );
        drop(scripted);
        assert_eq!(watcher.next_timeout(Duration::from_secs(5)), None);
    }

    /// The path watcher's read side through the same source: an empty batch is skipped, a backend
    /// error is a rescan, and a dropped watcher stops.
    #[test]
    fn a_scripted_path_source_maps_errors_to_a_rescan() {
        let (source, scripted) = WatchEventSource::<PathBatch>::scripted();
        let watcher = PathWatcher::from_source(source);
        assert_eq!(watcher.try_next(), None);
        let path = PathBuf::from("/notes/a.md");
        scripted.send(Ok(PathBatch::Changed(Vec::new())));
        scripted.send(Ok(PathBatch::Changed(vec![path.clone()])));
        assert_eq!(watcher.try_next(), Some(PathBatch::Changed(vec![path])));
        scripted.send(Err(notify::Error::generic("backend failed")));
        assert_eq!(watcher.try_next(), Some(PathBatch::Rescan));
        drop(scripted);
        assert_eq!(watcher.try_next(), None);
    }

    /// The wake contract, driven at the seam notify calls: the OS may deliver a batch at any time
    /// (FSEvents has stalled for over a minute on a loaded machine), so a test that creates a real
    /// folder and waits for the OS to report it is a test of fseventsd's schedule, not of this
    /// code. The live stream is `tests/watch_live.rs`; the app's watcher tests drive this seam.
    #[test]
    fn a_path_watcher_wakes_for_a_change_and_says_nothing_when_calm() {
        use notify_debouncer_mini::{DebouncedEvent, DebouncedEventKind};
        use std::sync::mpsc;
        let dir = root();
        let (tx, batches) = mpsc::channel();
        let (wake_tx, woken) = mpsc::channel();
        let queued = Batches {
            events: tx,
            wake: move || {
                let _ = wake_tx.send(());
            },
        };
        // A calm folder: no debounced batch at all, and a window that expired with no path in it
        // (an empty batch) is dropped: nothing queued, nobody woken.
        assert!(woken.try_recv().is_err(), "a calm folder reports nothing");
        queued.handle(Ok(DebouncedEventBatch::Events(vec![])));
        assert!(
            batches.try_recv().is_err(),
            "an empty batch is not queued for reading"
        );
        assert!(woken.try_recv().is_err(), "an empty batch wakes nobody");
        // A change: one batch with the path deduplicated and sorted, and exactly one wake.
        let new = dir.path().join("New");
        let event = DebouncedEvent::new(new.clone(), DebouncedEventKind::Any);
        queued.handle(Ok(DebouncedEventBatch::Events(vec![event.clone(), event])));
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(PathBatch::Changed(paths))) if paths == vec![new.clone()]
            ),
            "the change is queued once"
        );
        assert!(woken.try_recv().is_ok(), "the change wakes the owner");
        assert!(woken.try_recv().is_err(), "one wake per batch");
        // A rescan is always worth reading: the paths it covers are unknown.
        queued.handle(Ok(DebouncedEventBatch::Rescan));
        assert!(
            matches!(
                batches.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(PathBatch::Rescan))
            ),
            "the rescan is queued"
        );
        assert!(woken.try_recv().is_ok(), "a rescan wakes the owner");
        // A backend error may have lost events: queued and woken like a rescan.
        queued.handle(Err(notify::Error::generic("test")));
        assert!(
            matches!(batches.recv_timeout(Duration::from_secs(5)), Ok(Err(_))),
            "the backend error is queued"
        );
        assert!(woken.try_recv().is_ok(), "an error wakes the owner");
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let err = VaultWatcher::start("/no/such/vault", Duration::from_millis(10)).unwrap_err();
        assert!(matches!(err, Error::Open { .. }), "{err}");
    }
}
