//! File access for the engine and the app. Desktop builds use the real file
//! system (`std::fs` re-exported as is); the web build (wasm32, the site's
//! live demo) keeps a library in memory, seeded from a bundle at startup, and
//! forgets edits on reload.
//!
//! Path queries go through [`PathExt`] (`p.fs_exists()` for `p.exists()`, and
//! so on) and kinds through [`KindExt`], since `Path`'s own methods always ask
//! the real file system.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
pub use std::fs::*;

#[cfg(target_family = "wasm")]
pub use mem::*;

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
            f.sync_all()?;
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

/// `seed`, keeping the file's last-changed time (unix milliseconds) from where it was saved.
#[cfg(target_family = "wasm")]
pub fn seed_with_time(path: &Path, bytes: Vec<u8>, modified_ms: f64) {
    seed(path, bytes);
    mem::set_modified_ms(path, modified_ms);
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
            })
        }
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
        f(&mut NODES.lock().unwrap())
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
        LAZY.lock().unwrap().insert(norm(path), Lazy::Remote(url));
    }
    /// Fetches a lazy file; it calls `super::seed` with the bytes when they arrive.
    pub fn set_fetcher(f: fn(PathBuf, String)) {
        *FETCHER.lock().unwrap() = Some(f);
    }
    pub(super) fn pending(p: &Path) -> bool {
        let p = norm(p);
        let mut lazy = LAZY.lock().unwrap();
        let start = match lazy.get_mut(&p) {
            Some(l @ Lazy::Remote(_)) => match std::mem::replace(l, Lazy::Loading) {
                Lazy::Remote(url) => Some(url),
                Lazy::Loading => None,
            },
            Some(Lazy::Loading) => None,
            None => return false,
        };
        drop(lazy);
        if let (Some(url), Some(fetch)) = (start, *FETCHER.lock().unwrap()) {
            fetch(p, url)
        }
        true
    }
    pub(super) fn lazy(p: &Path) -> bool {
        LAZY.lock().unwrap().contains_key(&norm(p))
    }
    fn arrived(p: &Path) {
        LAZY.lock().unwrap().remove(p);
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
                len: d.lock().unwrap().len() as u64,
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
            Some(Node::File(d, _)) => Ok(d.lock().unwrap().clone()),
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
            if !m.contains_key(&from) {
                return Err(not_found(&from));
            }
            if !parent_is_dir(m, &to) {
                return Err(not_found(&to));
            }
            touch(&from);
            let mut moved: Vec<(PathBuf, Node)> = Vec::new();
            let keys: Vec<PathBuf> = std::iter::once(from.clone())
                .chain(children(m, &from).cloned())
                .collect();
            for k in keys {
                let node = m.remove(&k).unwrap();
                let rest = k.strip_prefix(&from).unwrap();
                moved.push((
                    if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    },
                    node,
                ));
            }
            if let Some(Node::Dir(_)) = m.get(&to) {
                let gone: Vec<PathBuf> = children(m, &to).cloned().collect();
                for k in gone {
                    touch(&k);
                    m.remove(&k);
                }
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
                            d.lock().unwrap().clear();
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
                data.lock().unwrap().len() as u64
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
            self.data.lock().unwrap().resize(n as usize, 0);
            touch(&self.path);
            Ok(())
        }
        pub fn metadata(&self) -> io::Result<Metadata> {
            Ok(Metadata {
                kind: FileType { dir: false },
                len: self.data.lock().unwrap().len() as u64,
                modified: SystemTime::now(),
            })
        }
    }
    impl Read for File {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let d = self.data.lock().unwrap();
            let start = (self.pos as usize).min(d.len());
            let n = buf.len().min(d.len() - start);
            buf[..n].copy_from_slice(&d[start..start + n]);
            self.pos += n as u64;
            Ok(n)
        }
    }
    impl Write for File {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut d = self.data.lock().unwrap();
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
            let len = self.data.lock().unwrap().len() as i64;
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
