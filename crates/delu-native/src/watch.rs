//! Watching the vault folder for edits made by other programs (Obsidian, a sync tool).
//!
//! [`VaultWatcher`] reports debounced [`Change`]s as vault paths. [`apply`] feeds a batch to a
//! [`Workspace`], which re-indexes the notes and re-anchors their annotations from the old text
//! to the new text. Nothing is written to a note.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use delu_core::{Clock, Error as CoreError, IdGen, Vault, VaultPath, Workspace};
use notify::{PollWatcher, RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{
    Config as DebounceConfig, DebouncedEventBatch, Debouncer, new_debouncer, new_debouncer_opt,
};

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
}

/// The watcher thread feeding the debouncer: the operating system's event backend, or the poll
/// fallback [`VaultWatcher::start_polling`] uses where that backend delivers nothing.
enum DebouncerKind {
    Os(Debouncer<RecommendedWatcher>),
    Poll(Debouncer<PollWatcher>),
}

impl DebouncerKind {
    fn watcher(&mut self) -> &mut dyn notify::Watcher {
        match self {
            Self::Os(debouncer) => debouncer.watcher(),
            Self::Poll(debouncer) => debouncer.watcher(),
        }
    }
}

/// Watches a vault folder and queues debounced batches of changes.
///
/// Edits that arrive within the debounce window are reported once. Files under `.git` and
/// temporary files from [`FsVault`](crate::FsVault) writes are never reported. Dropping the
/// watcher stops it.
///
/// [`start`](Self::start) uses the operating system's event service (FSEvents on macOS). For a
/// machine where that service delivers nothing at all, [`start_polling`](Self::start_polling) is
/// the documented fallback: it scans the folder instead, at a stated cost in wake-ups.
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
    // Held so the watcher thread lives as long as this value.
    _debouncer: DebouncerKind,
    events: Receiver<Result<WatchBatch, notify::Error>>,
}

impl std::fmt::Debug for VaultWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultWatcher").finish_non_exhaustive()
    }
}

/// The vault-relative path of `path`, or `None` if it is outside `root` or inside the app's own
/// metadata (`.git`, temporary files). The root itself is `Some("")`: it covers the whole vault.
fn vault_rel(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for c in rel.components() {
        let name = c.as_os_str().to_str()?;
        if name == ".git" || name.starts_with(TEMP_PREFIX) {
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
fn batch_of(root: &Path, paths: &[PathBuf]) -> WatchBatch {
    let mut changes = Vec::new();
    let mut directory = false;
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
            changes.push(Change { path, kind });
        }
    }
    if directory && changes.is_empty() {
        return WatchBatch::Rescan;
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes.dedup();
    WatchBatch::Changes(changes)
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
        Self::start_with(root, debounce, wake, None)
    }

    /// Starts watching `root` with notify's polling backend instead of the operating system's
    /// event service, waking `wake` after every batch worth reading.
    ///
    /// This is the documented fallback for a machine whose OS event service delivers nothing: on
    /// macOS `fseventsd` can be saturated by heavy file change churn and then hand a fresh stream
    /// no events at all, for far longer than any waiting budget. Polling scans the folder every
    /// `interval`, so it wakes the CPU while nothing changes and is not for the app; tests use it
    /// only after a raw watcher shows the OS is not delivering, so they check the debounce and the
    /// vault mapping rather than the OS's schedule.
    ///
    /// # Errors
    /// As [`start`](Self::start).
    #[doc(hidden)]
    pub fn start_polling(
        root: impl AsRef<Path>,
        debounce: Duration,
        interval: Duration,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, Error> {
        Self::start_with(root, debounce, wake, Some(interval))
    }

    fn start_with(
        root: impl AsRef<Path>,
        debounce: Duration,
        wake: impl Fn() + Send + 'static,
        poll_interval: Option<Duration>,
    ) -> Result<Self, Error> {
        let given = root.as_ref();
        let root: PathBuf = fs::canonicalize(given).map_err(|source| Error::Open {
            path: given.to_path_buf(),
            source,
        })?;
        let (tx, events) = mpsc::channel();
        let base = root.clone();
        let handler = move |res: Result<DebouncedEventBatch, notify::Error>| {
            let batch = res.map(|batch| match batch {
                DebouncedEventBatch::Events(events) => {
                    let paths: Vec<PathBuf> = events.iter().map(|e| e.path.clone()).collect();
                    batch_of(&base, &paths)
                }
                _ => WatchBatch::Rescan,
            });
            let worth = !matches!(&batch, Ok(WatchBatch::Changes(c)) if c.is_empty());
            // The receiver is gone when the watcher is being dropped.
            if tx.send(batch).is_ok() && worth {
                wake();
            }
        };
        let mut debouncer = match poll_interval {
            None => DebouncerKind::Os(new_debouncer(debounce, handler).map_err(Error::Watch)?),
            Some(interval) => {
                let config = DebounceConfig::default()
                    .with_timeout(debounce)
                    .with_notify_config(notify::Config::default().with_poll_interval(interval));
                DebouncerKind::Poll(
                    new_debouncer_opt::<_, PollWatcher>(config, handler).map_err(Error::Watch)?,
                )
            }
        };
        debouncer
            .watcher()
            .watch(&root, RecursiveMode::Recursive)
            .map_err(Error::Watch)?;
        Ok(Self {
            _debouncer: debouncer,
            events,
        })
    }

    fn unwrap_batch(
        got: Result<Result<WatchBatch, notify::Error>, impl Sized>,
    ) -> Option<WatchBatch> {
        match got {
            Ok(Ok(WatchBatch::Changes(c))) if c.is_empty() => None,
            Ok(Ok(batch)) => Some(batch),
            // A backend error means events may have been lost.
            Ok(Err(_)) => Some(WatchBatch::Rescan),
            Err(_) => None,
        }
    }

    /// The next batch if one is ready, without waiting.
    #[must_use]
    pub fn try_next(&self) -> Option<WatchBatch> {
        loop {
            match self.events.try_recv() {
                Ok(Ok(WatchBatch::Changes(c))) if c.is_empty() => {}
                other => return Self::unwrap_batch(other),
            }
        }
    }

    /// The next batch, waiting up to `timeout` for it. `None` if nothing changed in that time.
    #[must_use]
    pub fn next_timeout(&self, timeout: Duration) -> Option<WatchBatch> {
        match self.events.recv_timeout(timeout) {
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
            other => Self::unwrap_batch(other),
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
    // Held so the watcher thread lives as long as this value.
    _debouncer: Debouncer<RecommendedWatcher>,
    events: Receiver<Result<PathBatch, notify::Error>>,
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
            _debouncer: debouncer,
            events,
        })
    }

    /// The next batch if one is ready, without waiting. A backend error is reported as
    /// [`PathBatch::Rescan`], since events may have been lost.
    #[must_use]
    pub fn try_next(&self) -> Option<PathBatch> {
        loop {
            match self.events.try_recv() {
                Ok(Ok(PathBatch::Changed(paths))) if paths.is_empty() => {}
                Ok(Ok(batch)) => return Some(batch),
                Ok(Err(_)) => return Some(PathBatch::Rescan),
                Err(_) => return None,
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
        WatchBatch::Rescan => {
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
        // A save by Delu itself names the note and its folder: the note is the batch, not a
        // whole-vault rescan.
        assert!(matches!(
            batch_of(dir.path(), &[dir.path().to_path_buf(), file]),
            WatchBatch::Changes(changes) if changes.len() == 1
        ));
    }

    /// The poll fallback runs the same debounce and vault mapping as the OS backend, so a machine
    /// whose OS event service delivers nothing can still check them: a written file is reported,
    /// and a calm folder stays silent. `tests/watch.rs` takes this path when its raw canary hears
    /// nothing.
    #[test]
    fn a_poll_watcher_reports_a_change_and_stays_calm() {
        let dir = root();
        let watcher = VaultWatcher::start_polling(
            dir.path(),
            Duration::from_millis(50),
            Duration::from_millis(20),
            || {},
        )
        .unwrap();
        assert!(
            watcher.try_next().is_none(),
            "a calm folder reports nothing"
        );
        let file = dir.path().join("a.md");
        let mut heard = false;
        for _ in 0..50 {
            fs::write(&file, "x").unwrap();
            match watcher.next_timeout(Duration::from_millis(100)) {
                Some(WatchBatch::Changes(changes))
                    if changes.iter().any(|c| c.path.as_str() == "a.md") =>
                {
                    heard = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(heard, "the poll watcher reports the written file");
    }

    /// The wake contract, driven at the seam notify calls: the OS may deliver a batch at any time
    /// (FSEvents has stalled for over a minute on a loaded machine), so a test that creates a real
    /// folder and waits for the OS to report it is a test of fseventsd's schedule, not of this
    /// code. The real stream is covered by `tests/watch.rs` and the app's watcher tests.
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
