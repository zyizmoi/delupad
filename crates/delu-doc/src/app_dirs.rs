//! Where this computer's application data lives: `<data dir>/delu-pad` (on macOS
//! `~/Library/Application Support/delu-pad`, on Windows `%LOCALAPPDATA%\delu-pad`, on Linux
//! `~/.local/share/delu-pad`).

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::vfs;
use std::path::{Path, PathBuf};

/// The application data folder's name.
pub const DIR_NAME: &str = "delu-pad";

/// Where a build people run keeps its data: [`DIR_NAME`] under the folder the platform keeps
/// per-user application data in.
#[cfg(any(test, not(feature = "test-state-root")))]
fn real_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(vfs::temp_dir)
        .join(DIR_NAME)
}

/// Test-only roots. Enabled by Delupad's bin tests as a dev-dependency feature: nothing an app
/// test resolves about this computer lands in the user's home. Each test asks for a fresh root;
/// paths are temp-dir paths and a debug assertion names any path that escapes.
#[cfg(any(test, feature = "test-state-root"))]
mod test_state {
    use super::*;
    use crate::vfs::PathExt as _;
    use std::cell::RefCell;

    thread_local! {
        static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    /// A fresh temp root, named after the test that uses it. The root it replaces stays until the
    /// test ends ([`crate::test_dir::test_dir`]): an app still holding it writes there as it quits.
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
        let root = crate::test_dir::test_dir(&format!("delu-pad-test-{safe}"));
        adopt(root.clone());
        root
    }

    /// Use another thread's root on this thread: the thread that made it removes it.
    /// For a worker thread a test spawns beside the owning thread.
    pub fn adopt(root: PathBuf) {
        check(&root);
        ROOT.with(|r| *r.borrow_mut() = Some(root));
    }

    /// The test thread's root, or a fresh one for a thread that never asked for one.
    pub fn root() -> PathBuf {
        ROOT.with(|r| r.borrow().clone())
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

#[cfg(any(test, feature = "test-state-root"))]
pub use test_state::{adopt as adopt_test_root, check, reset as reset_test_root};

static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The application data folder. Cached once per run in normal builds; each test gets its own temp root.
pub fn data_dir() -> PathBuf {
    #[cfg(any(test, feature = "test-state-root"))]
    {
        let root = test_state::root();
        test_state::check(&root);
        root
    }
    #[cfg(not(any(test, feature = "test-state-root")))]
    DIR.get_or_init(real_data_dir).clone()
}

/// The folder for caches this computer keeps (the parsed-note list, models, and so on).
pub fn cache_dir() -> PathBuf {
    #[cfg(any(test, feature = "test-state-root"))]
    {
        let dir = test_state::root().join("cache");
        test_state::check(&dir);
        dir
    }
    #[cfg(not(any(test, feature = "test-state-root")))]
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
    /// Tests use a folder of their own, so the rule a real build follows is held here: any other
    /// answer would leave behind what people already have. Only the path is worked out.
    #[test]
    fn the_real_data_folder_is_the_platforms_own_delu_pad() {
        let var = |name| std::env::var_os(name).map(std::path::PathBuf::from);
        let home = || var("HOME").expect("a home folder");
        let platform = if cfg!(target_os = "macos") {
            home().join("Library/Application Support")
        } else if cfg!(windows) {
            var("LOCALAPPDATA").expect("the local data folder")
        } else {
            var("XDG_DATA_HOME")
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| home().join(".local/share"))
        };
        assert_eq!(super::real_data_dir(), platform.join("delu-pad"));
    }

    #[test]
    fn the_containers_data_is_found_only_when_it_has_a_folder_list() {
        let home = crate::test_dir::test_dir("delu-appdirs");
        assert_eq!(super::macos_container_data_dir(&home), None);
        let dir =
            home.join("Library/Containers/app.delu.pad/Data/Library/Application Support/delu-pad");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::macos_container_data_dir(&home), None, "no list yet");
        std::fs::write(dir.join("folders.json"), "{}").unwrap();
        assert_eq!(super::macos_container_data_dir(&home), Some(dir));
    }
}
