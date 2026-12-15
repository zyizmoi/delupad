//! Where this computer's application data lives: `<data dir>/delu-pad` (on macOS
//! `~/Library/Application Support/delu-pad`, on Windows `%LOCALAPPDATA%\delu-pad`, on Linux
//! `~/.local/share/delu-pad`).

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::vfs;
use std::path::{Path, PathBuf};

/// The application data folder's name.
pub const DIR_NAME: &str = "delu-pad";

/// The folder the platform keeps per-user application data in.
#[cfg(not(feature = "test-state-root"))]
fn base() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(vfs::temp_dir)
}

/// Test-only roots. Enabled by Delupad's bin tests as a dev-dependency feature: nothing an app
/// test resolves about this computer lands in the user's home. Each test asks for a fresh root;
/// paths are temp-dir paths and a debug assertion names any path that escapes.
#[cfg(feature = "test-state-root")]
mod test_state {
    use super::*;
    use crate::vfs::PathExt as _;
    use std::{
        cell::RefCell,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);

    /// A test thread's root, removed when the thread ends (each libtest test runs on its own
    /// thread) or a fresh root replaces it, so test runs leave nothing behind (A16-04).
    /// An adopted root (`adopt`) is borrowed, never owned: its owner's thread
    /// removes it, so a worker thread sharing another thread's root cannot
    /// delete it from under the owner when the worker ends.
    struct Root {
        path: PathBuf,
        owned: bool,
    }

    impl Drop for Root {
        fn drop(&mut self) {
            if !self.owned {
                return;
            }
            // Only a root this module named, under the temp dir.
            let ours = self.path.starts_with(std::env::temp_dir())
                && self
                    .path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("delu-pad-test-"));
            if ours {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    thread_local! {
        static ROOT: RefCell<Option<Root>> = const { RefCell::new(None) };
    }

    /// A fresh temp root, named after the test that uses it.
    pub fn reset(name: &str) -> PathBuf {
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("delu-pad-test-{}-{safe}-{n}", vfs::process_id()));
        set(root.clone());
        root
    }

    /// Use this root on this test thread, owning it (removed when this
    /// thread's root is replaced or the thread ends).
    pub fn set(root: PathBuf) {
        check(&root);
        let _ = std::fs::create_dir_all(&root);
        // The one it replaces is dropped (removed) after the borrow ends.
        let old = ROOT.with(|r| {
            r.borrow_mut().replace(Root {
                path: root,
                owned: true,
            })
        });
        drop(old);
    }

    /// Borrow another thread's root on this thread, without owning it: the
    /// owner's guard still removes it; this thread's exit leaves it be.
    /// For a worker thread a test spawns beside the owning thread.
    pub fn adopt(root: PathBuf) {
        check(&root);
        let _ = std::fs::create_dir_all(&root);
        let old = ROOT.with(|r| {
            r.borrow_mut().replace(Root {
                path: root,
                owned: false,
            })
        });
        drop(old);
    }

    /// The test thread's root, or a fresh one for a thread that never asked for one.
    pub fn root() -> PathBuf {
        ROOT.with(|r| r.borrow().as_ref().map(|r| r.path.clone()))
            .unwrap_or_else(|| reset("thread"))
    }

    /// Debug assertion: a state path outside the temp dir is a test writing the user's state.
    pub fn check(path: &Path) {
        let temp = canonical(&std::env::temp_dir());
        let got = canonical(path);
        debug_assert!(
            got.starts_with(&temp),
            "test state path outside temp dir: {}",
            path.display()
        );
    }

    fn canonical(path: &Path) -> PathBuf {
        if let Ok(p) = path.fs_canonicalize() {
            return p;
        }
        path.parent()
            .and_then(|p| p.fs_canonicalize().ok())
            .map(|p| p.join(path.file_name().unwrap_or_default()))
            .unwrap_or_else(|| path.to_path_buf())
    }
}

#[cfg(feature = "test-state-root")]
pub use test_state::{
    adopt as adopt_test_root, check, reset as reset_test_root, set as set_test_root,
};

static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The application data folder. Cached once per run in normal builds; each test gets its own temp root.
pub fn data_dir() -> PathBuf {
    #[cfg(feature = "test-state-root")]
    {
        let root = test_state::root();
        test_state::check(&root);
        root
    }
    #[cfg(not(feature = "test-state-root"))]
    DIR.get_or_init(|| base().join(DIR_NAME)).clone()
}

/// The folder for caches this computer keeps (the parsed-note list, models, and so on).
pub fn cache_dir() -> PathBuf {
    #[cfg(feature = "test-state-root")]
    {
        let dir = test_state::root().join("cache");
        test_state::check(&dir);
        dir
    }
    #[cfg(not(feature = "test-state-root"))]
    dirs::cache_dir()
        .unwrap_or_else(vfs::temp_dir)
        .join(DIR_NAME)
}

/// Uses `dir` as the data folder for this run. False when it is too late: the folder was
/// already asked for.
pub fn use_data_dir(dir: PathBuf) -> bool {
    DIR.set(dir).is_ok()
}

/// The bundle id of the macOS app, which names its sandbox container.
const MACOS_BUNDLE_ID: &str = "app.delu.pad";

/// The data folder of the sandboxed macOS app, seen from outside the sandbox (a command line
/// tool run from Terminal): `<home>/Library/Containers/app.delu.pad/Data/Library/Application
/// Support/delu-pad`, when that folder holds a folder list. None when the app has never run
/// sandboxed there.
pub fn macos_container_data_dir(home: &Path) -> Option<PathBuf> {
    let dir = home
        .join("Library/Containers")
        .join(MACOS_BUNDLE_ID)
        .join("Data/Library/Application Support")
        .join(DIR_NAME);
    vfs::PathExt::fs_exists(dir.join("folders.json").as_path()).then_some(dir)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_data_folder_is_named_for_the_app() {
        assert!(super::data_dir().ends_with(super::DIR_NAME));
    }

    #[test]
    fn the_containers_data_is_found_only_when_it_has_a_folder_list() {
        let home =
            crate::vfs::temp_dir().join(format!("delu-appdirs-{}", crate::vfs::process_id()));
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(super::macos_container_data_dir(&home), None);
        let dir =
            home.join("Library/Containers/app.delu.pad/Data/Library/Application Support/delu-pad");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::macos_container_data_dir(&home), None, "no list yet");
        std::fs::write(dir.join("folders.json"), "{}").unwrap();
        assert_eq!(super::macos_container_data_dir(&home), Some(dir));
        let _ = std::fs::remove_dir_all(&home);
    }
}
