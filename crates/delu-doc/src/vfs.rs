//! File access for the engine and the app. Desktop builds use the real file
//! system (`std::fs` re-exported as is); the web build (wasm32, the site's
//! live demo) keeps a library in memory, seeded from a bundle at startup, and
//! forgets edits on reload.
//!
//! Path queries go through [`PathExt`] (`p.fs_exists()` for `p.exists()`, and
//! so on) and kinds through [`KindExt`], since `Path`'s own methods always ask
//! the real file system.

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
pub use std::fs::*;

#[cfg(target_family = "wasm")]
pub use mem::*;

/// Replaces the file at `p` with `contents` in one step, for any file a user would miss if a crash
/// left it empty or half written (notes, conflict choices, logs): a temporary file beside it is
/// written, synced to the disk and renamed over it, then the folder is synced. The file keeps its mode
/// (and on Apple systems its extended attributes); a sync tool holding it on Windows is waited out
/// briefly. The library's own writer, public so app code stops hand-writing its own (X03-06, X03-13).
/// For app-internal files that should be owner-only, use [`write_private`].
///
/// # Errors
/// Whatever creating, writing, syncing or renaming the file reports; the old file is then as it was.
///
/// # Examples
/// ```
/// let dir = delu_doc::vfs::temp_dir().join(format!("delu-doc-write-atomic-{}", delu_doc::vfs::process_id()));
/// delu_doc::vfs::create_dir_all(&dir).unwrap();
/// let note = dir.join("note.md");
/// delu_doc::vfs::write_atomic(&note, "one").unwrap();
/// delu_doc::vfs::write_atomic(&note, "two").unwrap();
/// assert_eq!(delu_doc::vfs::read_to_string(&note).unwrap(), "two");
/// # delu_doc::vfs::remove_dir_all(&dir).unwrap();
/// ```
pub fn write_atomic<P: AsRef<Path>, C: AsRef<[u8]>>(p: P, contents: C) -> io::Result<()> {
    crate::store::write_atomic(p.as_ref(), contents.as_ref()).map_err(|e| {
        match e.downcast::<io::Error>() {
            Ok(io) => io,
            Err(e) => io::Error::other(e),
        }
    })
}

/// Renames `from` to `to` only while nothing is at `to`: a file a sync service or another app put
/// there after the name was found free is never replaced (C04-13). Where the system can refuse in
/// the rename itself (`renamex_np` with `RENAME_EXCL` on Apple systems, `renameat2` with
/// `RENAME_NOREPLACE` on Linux, `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` on Windows) it
/// does; elsewhere, or on a disk that cannot, the name is checked just before a plain rename. Still a
/// rename either way, so sync services see a move.
///
/// # Errors
/// `AlreadyExists` when something is at `to`; otherwise whatever the rename reports.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match no_replace::rename(from, to) {
        Some(Err(e)) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
        Some(Ok(())) => return Ok(()),
        // Not supported here (the call, or this disk): the checked rename below. Any other error
        // is reported by that rename too.
        _ => {}
    }
    if symlink_metadata(to).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists", to.display()),
        ));
    }
    rename(from, to)
}

/// The systems' renames that refuse to replace: `None` where there is none, or when the disk
/// does not support it (the caller falls back).
#[allow(
    unsafe_code,
    reason = "no-replace renames have no std equivalent; each call carries a SAFETY note"
)]
mod no_replace {
    use std::io;
    use std::path::Path;

    #[cfg(any(target_vendor = "apple", all(target_os = "linux", target_env = "gnu")))]
    fn c_path(p: &Path) -> io::Result<std::ffi::CString> {
        use std::os::unix::ffi::OsStrExt as _;
        std::ffi::CString::new(p.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
    }

    /// Errors that mean "this disk or system cannot do it", not "it failed".
    #[cfg(any(target_vendor = "apple", all(target_os = "linux", target_env = "gnu")))]
    fn unsupported(e: &io::Error) -> bool {
        // ENOTSUP / EOPNOTSUPP (45 / 102 on Apple systems, 95 on Linux), EINVAL, ENOSYS.
        matches!(e.raw_os_error(), Some(22 | 38 | 45 | 78 | 95 | 102))
    }

    #[cfg(target_vendor = "apple")]
    pub(super) fn rename(from: &Path, to: &Path) -> Option<io::Result<()>> {
        unsafe extern "C" {
            fn renamex_np(
                from: *const std::ffi::c_char,
                to: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }
        const RENAME_EXCL: u32 = 0x0000_0004;
        let (a, b) = match (c_path(from), c_path(to)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
        };
        // SAFETY: two NUL-terminated paths that live across the call.
        if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), RENAME_EXCL) } == 0 {
            return Some(Ok(()));
        }
        let e = io::Error::last_os_error();
        (!unsupported(&e)).then_some(Err(e))
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pub(super) fn rename(from: &Path, to: &Path) -> Option<io::Result<()>> {
        unsafe extern "C" {
            fn renameat2(
                olddirfd: i32,
                old: *const std::ffi::c_char,
                newdirfd: i32,
                new: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }
        const AT_FDCWD: i32 = -100;
        const RENAME_NOREPLACE: u32 = 1;
        let (a, b) = match (c_path(from), c_path(to)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
        };
        // SAFETY: two NUL-terminated paths that live across the call, relative to the working folder.
        if unsafe { renameat2(AT_FDCWD, a.as_ptr(), AT_FDCWD, b.as_ptr(), RENAME_NOREPLACE) } == 0 {
            return Some(Ok(()));
        }
        let e = io::Error::last_os_error();
        (!unsupported(&e)).then_some(Err(e))
    }

    #[cfg(windows)]
    pub(super) fn rename(from: &Path, to: &Path) -> Option<io::Result<()>> {
        use std::os::windows::ffi::OsStrExt as _;
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
        let (a, b) = (wide(from), wide(to));
        // SAFETY: two NUL-terminated wide paths that live across the call; without
        // MOVEFILE_REPLACE_EXISTING the move fails when `to` exists.
        if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_WRITE_THROUGH) } != 0 {
            return Some(Ok(()));
        }
        let e = io::Error::last_os_error();
        // ERROR_FILE_EXISTS (80), ERROR_ALREADY_EXISTS (183).
        Some(match e.raw_os_error() {
            Some(80 | 183) => Err(io::Error::new(io::ErrorKind::AlreadyExists, e)),
            _ => Err(e),
        })
    }

    #[cfg(not(any(
        target_vendor = "apple",
        all(target_os = "linux", target_env = "gnu"),
        windows
    )))]
    pub(super) fn rename(_: &Path, _: &Path) -> Option<io::Result<()>> {
        None
    }
}

/// Writes `contents` to `p` for the owner only: 0600 on Unix, replaced in one step (a temporary
/// file beside it, synced, then renamed), so a reader never sees half a file and a file an older
/// build wrote with the default mode is tightened. For app-internal files (voice transcripts,
/// caches, preferences), never a note or a picture the user sees, which keep the default umask so
/// other tools work on them. Windows keeps the profile folder's own rules; the web build writes
/// in memory as usual.
///
/// # Errors
/// Whatever creating, writing or renaming the file reports.
pub fn write_private<P: AsRef<Path>, C: AsRef<[u8]>>(p: P, contents: C) -> io::Result<()> {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::io::Write;
        let p = p.as_ref();
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = p.with_file_name(format!(".{name}.private-tmp"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let result = (|| {
            let mut f = options.open(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
            f.write_all(contents.as_ref())?;
            crate::store::sync_file(&f, crate::store::Flush::Full)?;
            drop(f);
            std::fs::rename(&tmp, p)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
    #[cfg(target_family = "wasm")]
    {
        write(p, contents)
    }
}

/// [`create_dir_all`] whose new folders are for the owner only (0700 on Unix). Folders that
/// exist keep their mode.
///
/// # Errors
/// Whatever creating a folder reports.
pub fn create_private_dir_all<P: AsRef<Path>>(p: P) -> io::Result<()> {
    #[cfg(all(unix, not(target_family = "wasm")))]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(p)
    }
    #[cfg(not(all(unix, not(target_family = "wasm"))))]
    {
        create_dir_all(p)
    }
}

/// The file identity of `path`: `(device, file number, creation time in
/// nanoseconds since the Unix epoch)` — together they name one file
/// (file numbers alone are reused by the system). `None` where the
/// platform has no such identity (web, unknown files).
pub fn file_identity(path: &Path) -> Option<(u64, u64, u64)> {
    #[cfg(all(unix, not(target_family = "wasm")))]
    {
        use std::os::unix::fs::MetadataExt as _;
        let m = metadata(path).ok()?;
        let created = m
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(0));
        Some((m.dev(), m.ino(), created))
    }
    #[cfg(all(windows, not(target_family = "wasm")))]
    {
        use std::os::windows::fs::MetadataExt as _;
        let m = metadata(path).ok()?;
        let created = m
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(0));
        Some((
            m.volume_serial_number() as u64,
            m.file_index() as u64,
            created,
        ))
    }
    #[cfg(not(any(
        all(unix, not(target_family = "wasm")),
        all(windows, not(target_family = "wasm"))
    )))]
    {
        let _ = path;
        None
    }
}

/// Whether `path` is a placeholder whose contents are still only in the
/// cloud (iCloud's optimized storage, #406): reading it blocks until it is
/// downloaded, so nothing reads one on the main thread or in a background
/// scan; stat and listing a folder don't download. macOS: the stat flag
/// `SF_DATALESS`; false elsewhere. The one place that decides it (sync 1d
/// may ask the file provider instead, and Windows' RECALL_ON_DATA_ACCESS).
pub fn is_dataless(path: &Path) -> bool {
    #[cfg(test)]
    if DATALESS.with(|d| d.borrow().iter().any(|p| p == path)) {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
thread_local! {
    /// Files this test treats as cloud-only placeholders.
    static DATALESS: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Treat `path` as a cloud-only placeholder in this test thread (or no longer).
#[cfg(test)]
pub fn set_dataless(path: &Path, on: bool) {
    DATALESS.with(|d| {
        let mut d = d.borrow_mut();
        d.retain(|p| p != path);
        if on {
            d.push(path.to_path_buf());
        }
    });
}

pub trait PathExt {
    fn fs_exists(&self) -> bool;
    fn fs_try_exists(&self) -> io::Result<bool>;
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
    fn fs_metadata(&self) -> io::Result<Metadata>;
    fn fs_symlink_metadata(&self) -> io::Result<Metadata>;
    fn fs_canonicalize(&self) -> io::Result<PathBuf>;
    fn fs_read_dir(&self) -> io::Result<ReadDir>;
    /// `is_absolute()`, which is false for every path on wasm32-unknown-unknown.
    fn fs_is_absolute(&self) -> bool;
}

impl PathExt for Path {
    fn fs_exists(&self) -> bool {
        metadata(self).is_ok()
    }
    fn fs_try_exists(&self) -> io::Result<bool> {
        match metadata(self) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn fs_is_dir(&self) -> bool {
        metadata(self).map(|m| m.is_dir()).unwrap_or(false)
    }
    fn fs_is_file(&self) -> bool {
        metadata(self).map(|m| m.is_file()).unwrap_or(false)
    }
    fn fs_metadata(&self) -> io::Result<Metadata> {
        metadata(self)
    }
    fn fs_symlink_metadata(&self) -> io::Result<Metadata> {
        symlink_metadata(self)
    }
    fn fs_canonicalize(&self) -> io::Result<PathBuf> {
        canonicalize(self)
    }
    fn fs_read_dir(&self) -> io::Result<ReadDir> {
        read_dir(self)
    }
    fn fs_is_absolute(&self) -> bool {
        if cfg!(target_family = "wasm") {
            self.has_root()
        } else {
            self.is_absolute()
        }
    }
}

/// `is_dir` / `is_file` on metadata and entry kinds, named like [`PathExt`]'s
/// so one rename covers both.
pub trait KindExt {
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
}
impl KindExt for Metadata {
    fn fs_is_dir(&self) -> bool {
        self.is_dir()
    }
    fn fs_is_file(&self) -> bool {
        self.is_file()
    }
}
impl KindExt for FileType {
    fn fs_is_dir(&self) -> bool {
        self.is_dir()
    }
    fn fs_is_file(&self) -> bool {
        self.is_file()
    }
}

/// `std::env::temp_dir()`; the web build has `/tmp` in memory (std panics there).
pub fn temp_dir() -> PathBuf {
    #[cfg(not(target_family = "wasm"))]
    {
        std::env::temp_dir()
    }
    #[cfg(target_family = "wasm")]
    {
        PathBuf::from("/tmp")
    }
}

/// `std::process::id()`, which panics in the browser.
pub fn process_id() -> u32 {
    #[cfg(not(target_family = "wasm"))]
    {
        std::process::id()
    }
    #[cfg(target_family = "wasm")]
    {
        1
    }
}

/// When the file at `path` was made and last changed, in unix seconds, for
/// an import to keep. Made: its creation time where the system keeps one
/// (macOS, Windows; Linux on file systems with statx), else the change time,
/// and never later than that (a copied file is made after its last change).
/// None in the web build, or when neither can be read.
pub fn file_times(path: &Path) -> Option<(u64, u64)> {
    #[cfg(not(target_family = "wasm"))]
    {
        let m = std::fs::metadata(path).ok()?;
        let secs = |t: std::time::SystemTime| {
            t.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs())
        };
        let modified = m.modified().ok().and_then(secs)?;
        let made = m
            .created()
            .ok()
            .and_then(secs)
            .unwrap_or(modified)
            .min(modified);
        Some((made, modified))
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        None
    }
}

/// When the file or folder at `path` was made, in unix seconds, where the
/// system keeps that (macOS, Windows; Linux on file systems with statx).
pub fn made_time(path: &Path) -> Option<u64> {
    #[cfg(not(target_family = "wasm"))]
    {
        std::fs::metadata(path)
            .ok()?
            .created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        None
    }
}

/// Set the change time of the file at `path` to unix second `secs`, as a
/// copy that keeps it (the web build keeps no times).
pub fn set_modified(path: &Path, secs: u64) -> io::Result<()> {
    #[cfg(not(target_family = "wasm"))]
    {
        std::fs::File::options()
            .write(true)
            .open(path)?
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (path, secs);
        Ok(())
    }
}

/// Whether `path` is a lazy file still being fetched (web build): the UI shows
/// it as loading, not missing. Always false on the desktop.
pub fn pending(path: &Path) -> bool {
    #[cfg(target_family = "wasm")]
    {
        mem::pending(path)
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = path;
        false
    }
}

/// Whether `path` is a lazy file not fetched yet (web build), without starting
/// the fetch: a file that will be there once something shows it. Always false
/// on the desktop.
pub fn lazy(path: &Path) -> bool {
    #[cfg(target_family = "wasm")]
    {
        mem::lazy(path)
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = path;
        false
    }
}

#[cfg(target_family = "wasm")]
pub use mem::{
    Change, add_lazy, calmly, has_changes, journal_generation, requeue_changes, set_fetcher,
    snapshot, take_changes,
};

/// Puts a file into the in-memory library (web build), creating its folders. A seeded
/// file is the library as it was given (the bundle, a lazy picture, a saved file read
/// back), so it is not a change for the saver to write out.
#[cfg(target_family = "wasm")]
pub fn seed(path: &Path, bytes: Vec<u8>) {
    mem::calmly(|| {
        if let Some(dir) = path.parent() {
            let _ = create_dir_all(dir);
        }
        let _ = write(path, bytes);
    });
}

/// `seed`, keeping the file's last-changed time (unix milliseconds) from where it was saved. That
/// time is also kept as the file's time on disk ([`disk_modified_ms`]), for the saver to compare
/// before it writes over the file there.
#[cfg(target_family = "wasm")]
pub fn seed_with_time(path: &Path, bytes: Vec<u8>, modified_ms: f64) {
    seed(path, bytes);
    mem::set_modified_ms(path, modified_ms);
    mem::set_disk_modified_ms(path, modified_ms);
}

/// The last-changed time (unix milliseconds) the file at `path` had where it is saved (a linked
/// folder), as last read or written there: a file there with another time was changed by someone
/// else since, and is not written over (A08-07). None when unknown (a file made here).
#[cfg(target_family = "wasm")]
pub fn disk_modified_ms(path: &Path) -> Option<f64> {
    mem::disk_modified_ms(path)
}

/// Records the time the file at `path` has where it is saved, after the saver wrote it there.
#[cfg(target_family = "wasm")]
pub fn set_disk_modified_ms(path: &Path, modified_ms: f64) {
    mem::set_disk_modified_ms(path, modified_ms);
}

/// Calls `f` whenever the library changes in a way the saver must write out (each path the
/// journal records), so the saver can arm one timer instead of polling (X04-07). `f` runs while
/// the library is locked: it must only schedule work (a timer, a flag), never read or write files.
#[cfg(target_family = "wasm")]
pub fn on_change(f: fn()) {
    mem::set_on_change(f);
}

/// Gives a file its last-changed time (unix milliseconds) without writing it: a restored
/// library's `.web/times` (a parity library's virtual clock) is applied again on every visit.
#[cfg(target_family = "wasm")]
pub fn set_modified_ms(path: &Path, modified_ms: f64) {
    mem::set_modified_ms(path, modified_ms);
}

/// Makes the folder `path` (and its parents) in the in-memory library without it counting as a change.
#[cfg(target_family = "wasm")]
pub fn seed_dir(path: &Path) {
    mem::calmly(|| {
        let _ = create_dir_all(path);
    });
}

#[cfg(target_family = "wasm")]
mod mem {
    use crate::vfs_journal::Journal;
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::io::{self, Read, Seek, SeekFrom, Write};
    use std::path::{Component, Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, LazyLock, Mutex, PoisonError};
    use web_time::SystemTime;

    enum Node {
        Dir(SystemTime),
        File(Arc<Mutex<Vec<u8>>>, SystemTime),
    }

    static NODES: LazyLock<Mutex<BTreeMap<PathBuf, Node>>> = LazyLock::new(|| {
        Mutex::new(BTreeMap::from([(
            PathBuf::from("/"),
            Node::Dir(SystemTime::now()),
        )]))
    });

    // What changed since the saver last looked (see `take_changes`). Lock order: NODES, then JOURNAL.
    static JOURNAL: LazyLock<Mutex<Journal>> = LazyLock::new(Default::default);
    /// Set while loading saved files in: they are not changes.
    static CALM: AtomicBool = AtomicBool::new(false);
    fn journal<R>(f: impl FnOnce(&mut Journal) -> R) -> R {
        f(&mut JOURNAL.lock().unwrap_or_else(PoisonError::into_inner))
    }
    fn touch(p: &Path) {
        if !CALM.load(Ordering::Relaxed) {
            journal(|j| {
                j.mark(p);
            });
            if let Some(f) = *ON_CHANGE.lock().unwrap_or_else(PoisonError::into_inner) {
                f()
            }
        }
    }

    /// Who is told of a change (`vfs::on_change`).
    static ON_CHANGE: Mutex<Option<fn()>> = Mutex::new(None);
    pub fn set_on_change(f: fn()) {
        *ON_CHANGE.lock().unwrap_or_else(PoisonError::into_inner) = Some(f);
    }

    /// Each file's time where it is saved (`vfs::disk_modified_ms`).
    static DISK_MS: LazyLock<Mutex<BTreeMap<PathBuf, f64>>> = LazyLock::new(Default::default);
    pub fn disk_modified_ms(p: &Path) -> Option<f64> {
        DISK_MS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&norm(p))
            .copied()
    }
    pub fn set_disk_modified_ms(p: &Path, ms: f64) {
        DISK_MS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(norm(p), ms);
    }

    /// Runs `f` with its changes to the library left out of the journal.
    pub fn calmly<R>(f: impl FnOnce() -> R) -> R {
        let was = CALM.swap(true, Ordering::Relaxed);
        let out = f();
        CALM.store(was, Ordering::Relaxed);
        out
    }

    /// A change to persist, as it is now: what each recorded path is at the moment it is taken.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Change {
        /// The path is gone (a file, or a folder with everything in it).
        Remove(PathBuf),
        /// The path is a folder.
        Dir(PathBuf),
        /// The path is a file with these contents.
        File { path: PathBuf, bytes: Vec<u8> },
    }
    impl Change {
        /// The path this change is about.
        pub fn path(&self) -> &Path {
            match self {
                Change::Remove(p) | Change::Dir(p) | Change::File { path: p, .. } => p,
            }
        }
    }

    /// A number that differs after every change to the library, for a saver to tell that edits paused.
    pub fn journal_generation() -> u64 {
        journal(|j| j.generation())
    }
    /// Whether changes wait to be taken.
    pub fn has_changes() -> bool {
        journal(|j| !j.is_empty())
    }
    /// Takes the changes recorded since the last call: removals first, then folders and files,
    /// parents before children.
    pub fn take_changes() -> Vec<Change> {
        let paths = journal(Journal::take);
        let (mut gone, mut present) = (Vec::new(), Vec::new());
        with(|m| {
            for p in paths {
                match m.get(&p) {
                    None => gone.push(Change::Remove(p)),
                    Some(Node::Dir(_)) => present.push(Change::Dir(p)),
                    Some(Node::File(d, _)) => {
                        let bytes = d.lock().unwrap_or_else(PoisonError::into_inner).clone();
                        present.push(Change::File { path: p, bytes })
                    }
                }
            }
        });
        gone.extend(present);
        gone
    }
    /// Puts changes back after a failed save.
    pub fn requeue_changes(paths: impl IntoIterator<Item = PathBuf>) {
        journal(|j| j.requeue(paths))
    }
    /// Every folder and file except the root and scratch space, parents first: what a first save writes.
    pub fn snapshot() -> Vec<Change> {
        with(|m| {
            m.iter()
                .filter(|(k, _)| k.as_path() != Path::new("/") && !k.starts_with("/tmp"))
                .map(|(k, n)| match n {
                    Node::Dir(_) => Change::Dir(k.clone()),
                    Node::File(d, _) => Change::File {
                        path: k.clone(),
                        bytes: d.lock().unwrap_or_else(PoisonError::into_inner).clone(),
                    },
                })
                .collect()
        })
    }
    /// Sets when the file at `p` was last changed, in unix milliseconds (a loaded file keeps its saved time).
    pub fn set_modified_ms(p: &Path, ms: f64) {
        if !ms.is_finite() || ms < 0. {
            return;
        }
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64);
        with(|m| {
            if let Some(Node::File(_, at)) = m.get_mut(&norm(p)) {
                *at = t
            }
        });
    }

    fn norm(p: &Path) -> PathBuf {
        let mut out = PathBuf::from("/");
        for c in p.components() {
            match c {
                Component::Normal(s) => out.push(s),
                Component::ParentDir => {
                    out.pop();
                }
                _ => {}
            }
        }
        out
    }
    fn not_found(p: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: not found", p.display()),
        )
    }
    fn with<R>(f: impl FnOnce(&mut BTreeMap<PathBuf, Node>) -> R) -> R {
        f(&mut NODES.lock().unwrap_or_else(PoisonError::into_inner))
    }
    fn parent_is_dir(m: &BTreeMap<PathBuf, Node>, p: &Path) -> bool {
        p.parent()
            .is_none_or(|d| matches!(m.get(d), Some(Node::Dir(_))))
    }
    fn children<'a>(
        m: &'a BTreeMap<PathBuf, Node>,
        dir: &'a Path,
    ) -> impl Iterator<Item = &'a PathBuf> + 'a {
        m.range(dir.to_path_buf()..)
            .skip(1)
            .take_while(move |(k, _)| k.starts_with(dir))
            .map(|(k, _)| k)
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FileType {
        dir: bool,
    }
    impl FileType {
        pub fn is_dir(&self) -> bool {
            self.dir
        }
        pub fn is_file(&self) -> bool {
            !self.dir
        }
        pub fn is_symlink(&self) -> bool {
            false
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Permissions {
        readonly: bool,
    }
    impl Permissions {
        pub fn readonly(&self) -> bool {
            self.readonly
        }
        pub fn set_readonly(&mut self, readonly: bool) {
            self.readonly = readonly
        }
    }

    #[derive(Clone, Debug)]
    pub struct Metadata {
        kind: FileType,
        len: u64,
        modified: SystemTime,
    }
    impl Metadata {
        pub fn is_dir(&self) -> bool {
            self.kind.dir
        }
        pub fn is_file(&self) -> bool {
            !self.kind.dir
        }
        pub fn is_symlink(&self) -> bool {
            false
        }
        pub fn file_type(&self) -> FileType {
            self.kind
        }
        #[allow(
            clippy::len_without_is_empty,
            reason = "a file's size in bytes, not a collection"
        )]
        pub fn len(&self) -> u64 {
            self.len
        }
        pub fn modified(&self) -> io::Result<SystemTime> {
            Ok(self.modified)
        }
        pub fn created(&self) -> io::Result<SystemTime> {
            Ok(self.modified)
        }
        pub fn accessed(&self) -> io::Result<SystemTime> {
            Ok(self.modified)
        }
        pub fn permissions(&self) -> Permissions {
            Permissions { readonly: false }
        }
    }

    // Lazy files (pictures): known by path, fetched the first time something
    // asks about them. Until they arrive they don't exist (`pending` is true).
    enum Lazy {
        Remote(String),
        Loading,
    }
    static LAZY: LazyLock<Mutex<BTreeMap<PathBuf, Lazy>>> = LazyLock::new(Default::default);
    static FETCHER: Mutex<Option<fn(PathBuf, String)>> = Mutex::new(None);

    /// `path` will be fetched from `url` on first use, by the fetcher.
    pub fn add_lazy(path: &Path, url: String) {
        LAZY.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(norm(path), Lazy::Remote(url));
    }
    /// Fetches a lazy file; it calls `super::seed` with the bytes when they arrive.
    pub fn set_fetcher(f: fn(PathBuf, String)) {
        *FETCHER.lock().unwrap_or_else(PoisonError::into_inner) = Some(f);
    }
    pub(super) fn pending(p: &Path) -> bool {
        let p = norm(p);
        let mut lazy = LAZY.lock().unwrap_or_else(PoisonError::into_inner);
        let start = match lazy.get_mut(&p) {
            Some(l @ Lazy::Remote(_)) => match std::mem::replace(l, Lazy::Loading) {
                Lazy::Remote(url) => Some(url),
                Lazy::Loading => None,
            },
            Some(Lazy::Loading) => None,
            None => return false,
        };
        drop(lazy);
        if let (Some(url), Some(fetch)) = (
            start,
            *FETCHER.lock().unwrap_or_else(PoisonError::into_inner),
        ) {
            fetch(p, url)
        }
        true
    }
    pub(super) fn lazy(p: &Path) -> bool {
        LAZY.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&norm(p))
    }
    fn arrived(p: &Path) {
        LAZY.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(p);
    }

    pub fn metadata<P: AsRef<Path>>(p: P) -> io::Result<Metadata> {
        let p = norm(p.as_ref());
        with(|m| match m.get(&p) {
            Some(Node::Dir(t)) => Ok(Metadata {
                kind: FileType { dir: true },
                len: 0,
                modified: *t,
            }),
            Some(Node::File(d, t)) => Ok(Metadata {
                kind: FileType { dir: false },
                len: d.lock().unwrap_or_else(PoisonError::into_inner).len() as u64,
                modified: *t,
            }),
            None => Err(not_found(&p)),
        })
    }
    pub fn symlink_metadata<P: AsRef<Path>>(p: P) -> io::Result<Metadata> {
        metadata(p)
    }
    pub fn exists<P: AsRef<Path>>(p: P) -> io::Result<bool> {
        Ok(metadata(p).is_ok())
    }
    pub fn canonicalize<P: AsRef<Path>>(p: P) -> io::Result<PathBuf> {
        let p = norm(p.as_ref());
        metadata(&p).map(|_| p)
    }

    pub fn read<P: AsRef<Path>>(p: P) -> io::Result<Vec<u8>> {
        let p = norm(p.as_ref());
        with(|m| match m.get(&p) {
            Some(Node::File(d, _)) => Ok(d.lock().unwrap_or_else(PoisonError::into_inner).clone()),
            Some(Node::Dir(_)) => Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "is a directory",
            )),
            None => Err(not_found(&p)),
        })
    }
    pub fn read_to_string<P: AsRef<Path>>(p: P) -> io::Result<String> {
        String::from_utf8(read(p)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
    pub fn write<P: AsRef<Path>, C: AsRef<[u8]>>(p: P, contents: C) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| {
            if !parent_is_dir(m, &p) {
                return Err(not_found(p.parent().unwrap_or(&p)));
            }
            if matches!(m.get(&p), Some(Node::Dir(_))) {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    "is a directory",
                ));
            }
            m.insert(
                p.clone(),
                Node::File(
                    Arc::new(Mutex::new(contents.as_ref().to_vec())),
                    SystemTime::now(),
                ),
            );
            touch(&p);
            arrived(&p);
            Ok(())
        })
    }
    pub fn create_dir<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| {
            if m.contains_key(&p) {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"));
            }
            if !parent_is_dir(m, &p) {
                return Err(not_found(&p));
            }
            touch(&p);
            m.insert(p, Node::Dir(SystemTime::now()));
            Ok(())
        })
    }
    pub fn create_dir_all<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| {
            for a in p.ancestors().collect::<Vec<_>>().into_iter().rev() {
                match m.get(a) {
                    Some(Node::Dir(_)) => {}
                    Some(Node::File(..)) => {
                        return Err(io::Error::new(
                            io::ErrorKind::NotADirectory,
                            "not a directory",
                        ));
                    }
                    None => {
                        touch(a);
                        m.insert(a.to_path_buf(), Node::Dir(SystemTime::now()));
                    }
                }
            }
            Ok(())
        })
    }
    pub fn remove_file<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| match m.get(&p) {
            Some(Node::File(..)) => {
                m.remove(&p);
                touch(&p);
                Ok(())
            }
            Some(Node::Dir(_)) => Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "is a directory",
            )),
            None => Err(not_found(&p)),
        })
    }
    pub fn remove_dir<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| {
            if !matches!(m.get(&p), Some(Node::Dir(_))) {
                return Err(not_found(&p));
            }
            if children(m, &p).next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::DirectoryNotEmpty,
                    "not empty",
                ));
            }
            m.remove(&p);
            touch(&p);
            Ok(())
        })
    }
    pub fn remove_dir_all<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let p = norm(p.as_ref());
        with(|m| {
            if !m.contains_key(&p) {
                return Err(not_found(&p));
            }
            let gone: Vec<PathBuf> = children(m, &p).cloned().collect();
            for k in gone {
                m.remove(&k);
            }
            m.remove(&p);
            touch(&p);
            Ok(())
        })
    }
    pub fn rename<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
        let (from, to) = (norm(from.as_ref()), norm(to.as_ref()));
        if from == to {
            return metadata(&from).map(|_| ());
        }
        with(|m| {
            let from_dir = match m.get(&from) {
                None => return Err(not_found(&from)),
                Some(n) => matches!(n, Node::Dir(_)),
            };
            if !parent_is_dir(m, &to) {
                return Err(not_found(&to));
            }
            // As std does (C04-07): a folder never goes inside itself, a file never replaces a
            // folder, and a folder replaces only an empty one; nothing at the destination is lost.
            if from_dir && to.starts_with(&from) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "cannot move a folder into itself",
                ));
            }
            match m.get(&to) {
                Some(Node::Dir(_)) if !from_dir => {
                    return Err(io::Error::new(
                        io::ErrorKind::IsADirectory,
                        "is a directory",
                    ));
                }
                Some(Node::Dir(_)) if children(m, &to).next().is_some() => {
                    return Err(io::Error::new(
                        io::ErrorKind::DirectoryNotEmpty,
                        "not empty",
                    ));
                }
                Some(Node::File(..)) if from_dir => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotADirectory,
                        "not a directory",
                    ));
                }
                _ => {}
            }
            touch(&from);
            let mut moved: Vec<(PathBuf, Node)> = Vec::new();
            let keys: Vec<PathBuf> = std::iter::once(from.clone())
                .chain(children(m, &from).cloned())
                .collect();
            for k in keys {
                let (Some(node), Ok(rest)) = (m.remove(&k), k.strip_prefix(&from)) else {
                    continue;
                };
                moved.push((
                    if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    },
                    node,
                ));
            }
            for (k, n) in moved {
                touch(&k);
                m.insert(k, n);
            }
            Ok(())
        })
    }
    pub fn copy<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<u64> {
        let data = read(from)?;
        let n = data.len() as u64;
        write(to, data)?;
        Ok(n)
    }
    pub fn hard_link<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
        copy(from, to).map(|_| ())
    }
    pub fn set_permissions<P: AsRef<Path>>(p: P, _: Permissions) -> io::Result<()> {
        metadata(p).map(|_| ())
    }

    pub struct DirEntry {
        path: PathBuf,
        kind: FileType,
    }
    impl DirEntry {
        pub fn path(&self) -> PathBuf {
            self.path.clone()
        }
        pub fn file_name(&self) -> OsString {
            self.path.file_name().unwrap_or_default().to_owned()
        }
        pub fn file_type(&self) -> io::Result<FileType> {
            Ok(self.kind)
        }
        pub fn metadata(&self) -> io::Result<Metadata> {
            metadata(&self.path)
        }
    }
    pub struct ReadDir(std::vec::IntoIter<DirEntry>);
    impl Iterator for ReadDir {
        type Item = io::Result<DirEntry>;
        fn next(&mut self) -> Option<Self::Item> {
            self.0.next().map(Ok)
        }
    }
    pub fn read_dir<P: AsRef<Path>>(p: P) -> io::Result<ReadDir> {
        let p = norm(p.as_ref());
        with(|m| {
            if !matches!(m.get(&p), Some(Node::Dir(_))) {
                return Err(not_found(&p));
            }
            let depth = p.components().count() + 1;
            let list = children(m, &p)
                .filter(|k| k.components().count() == depth)
                .map(|k| DirEntry {
                    path: k.clone(),
                    kind: FileType {
                        dir: matches!(m.get(k), Some(Node::Dir(_))),
                    },
                })
                .collect::<Vec<_>>();
            Ok(ReadDir(list.into_iter()))
        })
    }

    #[derive(Clone, Debug, Default)]
    pub struct OpenOptions {
        read: bool,
        write: bool,
        append: bool,
        truncate: bool,
        create: bool,
        create_new: bool,
    }
    impl OpenOptions {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn read(&mut self, v: bool) -> &mut Self {
            self.read = v;
            self
        }
        pub fn write(&mut self, v: bool) -> &mut Self {
            self.write = v;
            self
        }
        pub fn append(&mut self, v: bool) -> &mut Self {
            self.append = v;
            self
        }
        pub fn truncate(&mut self, v: bool) -> &mut Self {
            self.truncate = v;
            self
        }
        pub fn create(&mut self, v: bool) -> &mut Self {
            self.create = v;
            self
        }
        pub fn create_new(&mut self, v: bool) -> &mut Self {
            self.create_new = v;
            self
        }
        pub fn open<P: AsRef<Path>>(&self, p: P) -> io::Result<File> {
            let p = norm(p.as_ref());
            let data = with(|m| -> io::Result<Arc<Mutex<Vec<u8>>>> {
                match m.get(&p) {
                    Some(Node::File(d, _)) => {
                        if self.create_new {
                            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"));
                        }
                        if self.truncate {
                            d.lock().unwrap_or_else(PoisonError::into_inner).clear();
                            touch(&p)
                        }
                        Ok(d.clone())
                    }
                    Some(Node::Dir(_)) => Err(io::Error::new(
                        io::ErrorKind::IsADirectory,
                        "is a directory",
                    )),
                    None if (self.create || self.create_new) && parent_is_dir(m, &p) => {
                        let d = Arc::new(Mutex::new(Vec::new()));
                        m.insert(p.clone(), Node::File(d.clone(), SystemTime::now()));
                        touch(&p);
                        Ok(d)
                    }
                    None => Err(not_found(&p)),
                }
            })?;
            let pos = if self.append {
                data.lock().unwrap_or_else(PoisonError::into_inner).len() as u64
            } else {
                0
            };
            Ok(File {
                data,
                pos,
                append: self.append,
                path: p,
            })
        }
    }

    pub struct File {
        data: Arc<Mutex<Vec<u8>>>,
        pos: u64,
        append: bool,
        path: PathBuf,
    }
    impl File {
        pub fn open<P: AsRef<Path>>(p: P) -> io::Result<File> {
            OpenOptions::new().read(true).open(p)
        }
        pub fn create<P: AsRef<Path>>(p: P) -> io::Result<File> {
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(p)
        }
        pub fn options() -> OpenOptions {
            OpenOptions::new()
        }
        pub fn lock(&self) -> io::Result<()> {
            Ok(())
        }
        pub fn lock_shared(&self) -> io::Result<()> {
            Ok(())
        }
        pub fn try_lock(&self) -> Result<(), std::fs::TryLockError> {
            Ok(())
        }
        pub fn unlock(&self) -> io::Result<()> {
            Ok(())
        }
        pub fn sync_all(&self) -> io::Result<()> {
            Ok(())
        }
        pub fn sync_data(&self) -> io::Result<()> {
            Ok(())
        }
        pub fn set_len(&self, n: u64) -> io::Result<()> {
            self.data
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .resize(n as usize, 0);
            touch(&self.path);
            Ok(())
        }
        pub fn metadata(&self) -> io::Result<Metadata> {
            Ok(Metadata {
                kind: FileType { dir: false },
                len: self
                    .data
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .len() as u64,
                modified: SystemTime::now(),
            })
        }
    }
    impl Read for File {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let d = self.data.lock().unwrap_or_else(PoisonError::into_inner);
            let start = (self.pos as usize).min(d.len());
            let n = buf.len().min(d.len() - start);
            buf[..n].copy_from_slice(&d[start..start + n]);
            self.pos += n as u64;
            Ok(n)
        }
    }
    impl Write for File {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut d = self.data.lock().unwrap_or_else(PoisonError::into_inner);
            if self.append {
                self.pos = d.len() as u64
            }
            let start = self.pos as usize;
            if d.len() < start + buf.len() {
                d.resize(start + buf.len(), 0)
            }
            d[start..start + buf.len()].copy_from_slice(buf);
            self.pos += buf.len() as u64;
            touch(&self.path);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Seek for File {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            let len = self
                .data
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len() as i64;
            let at = match to {
                SeekFrom::Start(n) => n as i64,
                SeekFrom::End(n) => len + n,
                SeekFrom::Current(n) => self.pos as i64 + n,
            };
            if at < 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "seek before start",
                ));
            }
            self.pos = at as u64;
            Ok(self.pos)
        }
    }
}

#[cfg(all(test, unix))]
mod private_tests {
    use super::{create_private_dir_all, write_private};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn private_writes_are_owner_only_and_replace_loose_files() {
        let dir = std::env::temp_dir().join(format!("delu-vfs-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sub = dir.join("a/b");
        create_private_dir_all(&sub).expect("dirs");
        let mode =
            |p: &std::path::Path| std::fs::metadata(p).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode(&sub), 0o700);
        let f = sub.join("t.json");
        std::fs::write(&f, "old").expect("old file");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        write_private(&f, b"new").expect("write");
        assert_eq!(std::fs::read(&f).expect("read"), b"new");
        assert_eq!(mode(&f), 0o600);
        assert_eq!(
            std::fs::read_dir(&sub).expect("list").count(),
            1,
            "no temp file left"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod rename_new_tests {
    use super::rename_new;

    /// C04-13: a name taken after it was found free is never replaced, for files and folders.
    #[test]
    fn rename_new_never_replaces() {
        let dir = std::env::temp_dir().join(format!("delu-vfs-rename-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let (a, b, c) = (dir.join("a.md"), dir.join("b.md"), dir.join("c.md"));
        std::fs::write(&a, "a").expect("a");
        std::fs::write(&b, "b").expect("b");
        let err = rename_new(&a, &b).expect_err("taken");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&b).expect("b"), "b");
        assert_eq!(std::fs::read_to_string(&a).expect("a"), "a");
        rename_new(&a, &c).expect("free");
        assert!(!a.exists());
        assert_eq!(std::fs::read_to_string(&c).expect("c"), "a");
        let (d, e) = (dir.join("d"), dir.join("e"));
        std::fs::create_dir_all(d.join("x")).expect("d");
        std::fs::create_dir_all(e.join("y")).expect("e");
        assert!(rename_new(&d, &e).is_err());
        assert!(e.join("y").is_dir() && d.join("x").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
