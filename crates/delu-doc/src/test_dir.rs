//! Test folders that remove themselves.
//!
//! A test that needs files on disk takes its folder from [`test_dir`]; `cargo xtask guard temp-dirs`
//! fails on a temp folder made another way. Behind the `test-dir` feature, which only
//! dev-dependencies turn on.

#![allow(
    clippy::expect_used,
    reason = "test support: a test cannot go on without its folder"
)]

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

/// A folder under the temp folder, removed with all it holds when dropped.
struct TestDir(tempfile::TempDir);

impl Drop for TestDir {
    fn drop(&mut self) {
        // A test may leave a folder read-only, which would stop the removal that follows
        // (`TempDir` removes the tree; a link in it is removed, never followed).
        make_removable(self.0.path());
    }
}

thread_local! {
    static KEPT: RefCell<Vec<TestDir>> = const { RefCell::new(Vec::new()) };
}

/// A new, empty folder for this test, its name starting with `name`.
///
/// It lasts as long as the calling thread. The test runner gives each test a thread of its own,
/// so the folder outlives everything the test made (an app that writes once more as it quits)
/// and goes after a failed test too. A process that is killed leaves it behind.
///
/// # Panics
/// When the folder cannot be made.
///
/// # Examples
/// ```ignore
/// let dir = delu_doc::test_dir::test_dir("delu-example");
/// std::fs::write(dir.join("Note.md"), "one")?;
/// ```
#[must_use]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = tempfile::Builder::new()
        .prefix(&format!("{name}-"))
        .tempdir()
        .expect("a test folder");
    let path = dir.path().to_path_buf();
    KEPT.with(|kept| kept.borrow_mut().push(TestDir(dir)));
    path
}

/// Every folder [`test_dir`] has made on this thread, so a test can look through all it wrote.
#[must_use]
pub fn made() -> Vec<PathBuf> {
    KEPT.with(|kept| {
        kept.borrow()
            .iter()
            .map(|dir| dir.0.path().to_path_buf())
            .collect()
    })
}

/// Owner-writable again, all the way down. Never follows a link: its target may be a folder
/// outside the test's own.
fn make_removable(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = std::fs::symlink_metadata(dir) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let add = if meta.is_dir() { 0o700 } else { 0o200 };
        let _ = std::fs::set_permissions(
            dir,
            std::fs::Permissions::from_mode(meta.permissions().mode() | add),
        );
        if meta.is_dir()
            && let Ok(entries) = std::fs::read_dir(dir)
        {
            for entry in entries.flatten() {
                make_removable(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_folder_is_gone_after_a_passing_and_a_failing_test() {
        for fails in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            let ended = std::thread::spawn(move || {
                let dir = test_dir("delu-test-dir");
                std::fs::create_dir_all(dir.join("a/b")).expect("a tree");
                std::fs::write(dir.join("a/b/note.md"), "x").expect("a note");
                tx.send(dir).expect("sent");
                assert!(!fails, "a failing test");
            })
            .join();
            assert_eq!(ended.is_err(), fails);
            let dir = rx.recv().expect("the folder");
            assert!(!dir.exists(), "{} is left", dir.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn removing_a_test_folder_touches_nothing_outside_it() {
        use std::os::unix::fs::PermissionsExt;
        let outside = test_dir("delu-test-dir-outside");
        let note = outside.join("note.md");
        std::fs::write(&note, "mine").expect("a file outside");
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o400)).expect("frozen");
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o500)).expect("frozen");
        let linked = outside.clone();
        let inside = std::thread::spawn(move || {
            let dir = test_dir("delu-test-dir-inside");
            std::os::unix::fs::symlink(&linked, dir.join("link")).expect("a link out");
            // a folder the test left frozen still goes
            std::fs::create_dir(dir.join("frozen")).expect("a folder");
            std::fs::write(dir.join("frozen/note.md"), "x").expect("a note");
            std::fs::set_permissions(dir.join("frozen"), std::fs::Permissions::from_mode(0o500))
                .expect("frozen");
            dir
        })
        .join()
        .expect("the test thread");
        assert!(!inside.exists(), "{} is left", inside.display());
        assert_eq!(std::fs::read_to_string(&note).expect("still there"), "mine");
        for (path, mode) in [(&outside, 0o500), (&note, 0o400)] {
            let got = std::fs::metadata(path).expect("there").permissions().mode() & 0o777;
            assert_eq!(got, mode, "{path:?} keeps its mode");
        }
    }
}
