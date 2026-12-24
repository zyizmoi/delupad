//! Atomic file replacement: write a temporary file beside the target, flush it, then rename it
//! over the target.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use delu_ports::Clock;

use crate::clock::{SystemClock, to_unix_ms};

/// Name prefix of temporary files. The walk skips files with this prefix, so a temporary file
/// left behind by a crash never shows up as a note.
pub(crate) const TEMP_PREFIX: &str = ".delu-tmp-";

/// How many names to try before giving up on creating a temporary file.
const NAME_ATTEMPTS: u32 = 100;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// How long after its last change a temporary file counts as left behind. A
/// write is done in seconds, and one that somehow is not only fails: its
/// target stays as it was.
const LEFTOVER_AFTER_MS: i64 = 5 * 60 * 1000;

/// Removes the file at `path` if a write of this module left it behind, such
/// as a download cut off by a quit: it holds a note's text. Only the exact
/// names `create_temp` makes, only a plain file, and never a recent one.
/// Best effort: what cannot be removed stays for the next time.
pub(crate) fn remove_leftover(path: &Path, name: &str) {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ours = name
        .strip_prefix(TEMP_PREFIX)
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(pid, n)| number(pid) && number(n));
    let old = || {
        fs::symlink_metadata(path).is_ok_and(|meta| {
            meta.is_file()
                && meta.modified().is_ok_and(|at| {
                    SystemClock.now_ms().saturating_sub(to_unix_ms(at)) >= LEFTOVER_AFTER_MS
                })
        })
    };
    if ours && old() {
        let _ = fs::remove_file(path);
    }
}

/// Replaces the file at `target` with `bytes`, all at once.
///
/// A reader sees the old content or the new content, never a mix. If anything fails, the
/// temporary file is removed and the target is left as it was. The folder of `target` must
/// already exist.
#[cfg(test)]
pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_as(target, bytes, Access::Default)
}

/// Who may read a file this module creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// The process umask decides (0644 under the usual 022), so other tools can read the
    /// file. For the user's own notes.
    Default,
    /// The owner only (0600 on Unix). For app-internal files under `.delu/`: transcripts,
    /// caches, sidecars. The per-user profile is already private on Windows.
    Private,
}

/// Writes `bytes` to `target` atomically with an explicit [`Access`]; a replaced file takes the new access.
pub(crate) fn write_atomic_as(target: &Path, bytes: &[u8], access: Access) -> io::Result<()> {
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no folder"))?;
    let (temp, file) = create_temp(dir, access)?;
    let outcome = finish(file, bytes, &temp, target, dir);
    if outcome.is_err() {
        // Best effort: the error from the failed step is the one worth reporting.
        let _ = fs::remove_file(&temp);
    }
    outcome
}

/// Writes and flushes the temporary file, then moves it over the target.
fn finish(mut file: File, bytes: &[u8], temp: &Path, target: &Path, dir: &Path) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()?;
    // Windows cannot move a file that is still open.
    drop(file);
    replace(temp, target)?;
    sync_dir(dir)
}

/// Creates a new, uniquely named temporary file in `dir`.
fn create_temp(dir: &Path, access: Access) -> io::Result<(PathBuf, File)> {
    let pid = std::process::id();
    for _ in 0..NAME_ATTEMPTS {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!("{TEMP_PREFIX}{pid}-{n}"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if access == Access::Private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = access;
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary file name",
    ))
}

/// Moves `temp` over `target`, replacing it in one step.
#[cfg(not(windows))]
fn replace(temp: &Path, target: &Path) -> io::Result<()> {
    // rename(2) replaces the target atomically.
    fs::rename(temp, target)
}

/// Moves `temp` over `target`, replacing it in one step.
#[cfg(windows)]
fn replace(temp: &Path, target: &Path) -> io::Result<()> {
    // std::fs::rename replaces an existing target on Windows too (MoveFileExW, or
    // FileRenameInfoEx on Windows 10 1607 and later). A sync tool or indexer that has the
    // target open makes the move fail with PermissionDenied for a moment, so retry briefly.
    const RETRIES: u64 = 5;
    let mut attempt = 0;
    loop {
        match fs::rename(temp, target) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && attempt < RETRIES => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(20 * attempt));
            }
            outcome => return outcome,
        }
    }
}

/// Makes the rename durable by syncing its folder.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows: `std` opens a folder and `sync_all` flushes it (this crate
/// forbids `unsafe`, so no Win32 handle of our own). Best-effort: where
/// the folder will not open or flush, the rename is left to the file
/// system as before, never failing the write over it.
#[cfg(windows)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Unix signature; errors are dropped here on purpose"
)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// No folder sync on the remaining platforms: the rename is left to the file system.
#[cfg(not(any(unix, windows)))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::time::SystemTime;

    use super::{Access, TEMP_PREFIX, create_temp, remove_leftover, write_atomic, write_atomic_as};

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("read dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_content_and_leaves_only_the_target() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("note.md");
        write_atomic(&target, b"one").expect("first write");
        write_atomic(&target, b"two").expect("second write");
        assert_eq!(fs::read(&target).expect("read"), b"two");
        assert_eq!(names(dir.path()), ["note.md"]);
    }

    #[test]
    fn a_failed_write_removes_its_temporary_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        // A folder where the file should go: the final rename must fail.
        let blocked = dir.path().join("blocked.md");
        fs::create_dir(&blocked).expect("mkdir");
        assert!(write_atomic(&blocked, b"text").is_err());
        assert_eq!(names(dir.path()), ["blocked.md"]);
        assert!(blocked.is_dir());
    }

    #[test]
    fn a_missing_folder_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("no-such-folder").join("note.md");
        let err = write_atomic(&target, b"text").expect_err("no folder");
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_owner_only_and_default_files_follow_the_umask() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |p: &std::path::Path| fs::metadata(p).expect("meta").permissions().mode() & 0o777;
        let dir = tempfile::tempdir().expect("temp dir");
        let private = dir.path().join("t.json");
        write_atomic_as(&private, b"x", Access::Private).expect("write");
        assert_eq!(mode(&private), 0o600);
        // Rewriting an older, looser file tightens it.
        fs::set_permissions(&private, fs::Permissions::from_mode(0o644)).expect("chmod");
        write_atomic_as(&private, b"y", Access::Private).expect("rewrite");
        assert_eq!(mode(&private), 0o600);
        // A note keeps the default: group/other read bits survive a normal umask.
        let note = dir.path().join("n.md");
        write_atomic(&note, b"x").expect("write");
        assert_ne!(mode(&note) & 0o600, 0);
        assert_ne!(mode(&note), 0o600, "umask 022 gives 0644 for notes");
    }

    #[test]
    fn temporary_names_are_unique_and_prefixed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, first) = create_temp(dir.path(), Access::Default).expect("first temp");
        let (b, _fb) = create_temp(dir.path(), Access::Default).expect("second temp");
        assert_ne!(a, b);
        let name = a.file_name().expect("name").to_string_lossy().into_owned();
        assert!(name.starts_with(TEMP_PREFIX));
        // The names made here are the ones the sweep removes, once old.
        drop(first);
        File::options()
            .write(true)
            .open(&a)
            .expect("open")
            .set_modified(SystemTime::UNIX_EPOCH)
            .expect("age");
        remove_leftover(&a, &name);
        assert!(!a.exists() && b.exists());
    }
}
