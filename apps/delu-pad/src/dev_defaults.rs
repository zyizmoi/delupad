//! What a debug (dev) build opens when nothing says otherwise: a scratch library under the
//! repo's `target/` and keys kept in memory, so `cargo run -p delu-pad` can never touch a real
//! library or the real keychain. Release, beta and `personal` builds keep their normal
//! behaviour exactly.
//!
//! This follows Zed's Dev channel, read at zed-industries/zed commit 424843ec7fd8:
//! - keys: a Dev build gets a development credentials provider that skips the keychain unless
//!   `ZED_DEVELOPMENT_USE_KEYCHAIN` opts back in
//!   <https://github.com/zed-industries/zed/blob/424843ec7fd80495be12ed3d7daaa4f4dbc4dacf/crates/zed_credentials_provider/src/zed_credentials_provider.rs#L14-L59>
//! - data: Zed's `paths::data_dir` is one place that `set_custom_data_dir` (`--user-data-dir`)
//!   moves; it has no scratch default for Dev
//!   <https://github.com/zed-industries/zed/blob/424843ec7fd80495be12ed3d7daaa4f4dbc4dacf/crates/paths/src/paths.rs#L103-L144>
//!
//! Departures, by the owner's decision (21 Dec): a dev build also defaults the library to a
//! scratch folder, and there is no opt-in to the real library (AGENTS.md: never touch one).
//!
//! `DELU_HOME` and `DELU_IN_MEMORY_SECRETS` stay explicit overrides: `DELU_HOME` names any
//! library, and `DELU_IN_MEMORY_SECRETS=1` forces memory keys in every build.
//!
//! The scratch library is `DELU_HOME` set for the process, so the app runs in the same fixed
//! single-folder mode as a scripted run: one top-level folder, nothing remembered. It is kept
//! between runs; `rm -r target/dev-home` or `cargo clean` starts it again.
#![allow(
    unsafe_code,
    reason = "std::env::set_var is unsafe in edition 2024; apply() runs first in main, before any thread exists"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The folder under `target/` of the scratch library, beside the demo's `demo-home`.
const SCRATCH_DIR: &str = "target/dev-home";

/// The environment variable that fixes the library (see `top_folders`).
const HOME_ENV: &str = "DELU_HOME";

/// Whether the scratch default is what this run opened (the window title says so).
static SCRATCH: AtomicBool = AtomicBool::new(false);

/// Which library the run opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Library {
    /// `DELU_HOME` names it.
    Explicit,
    /// A debug build's default: the throwaway folder under `target/`.
    DevScratch(PathBuf),
    /// The person's own library, found the usual way.
    Usual,
}

/// Where API keys live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keys {
    /// For the session only.
    Memory,
    /// The system keychain.
    Keychain,
}

/// The two choices of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) library: Library,
    pub(crate) keys: Keys,
}

/// The choice for a build channel. `dev` is a debug build without the `personal` feature;
/// `home_set` is `DELU_HOME` being set; `memory_forced` is `DELU_IN_MEMORY_SECRETS=1`;
/// `repo` is the checkout the binary was built from.
pub(crate) fn choose(dev: bool, home_set: bool, memory_forced: bool, repo: &Path) -> Choice {
    let library = if home_set {
        Library::Explicit
    } else if dev {
        Library::DevScratch(repo.join(SCRATCH_DIR))
    } else {
        Library::Usual
    };
    let keys = if crate::delu_settings::session_only_for(dev, memory_forced) {
        Keys::Memory
    } else {
        Keys::Keychain
    };
    Choice { library, keys }
}

/// The checkout this binary was built from: the app's manifest is `<repo>/apps/delu-pad`. Only a dev (debug)
/// build uses it, so only a debug build has it: a release binary carries no build-machine path.
#[cfg(any(debug_assertions, test))]
fn repo_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .unwrap_or(manifest)
        .to_path_buf()
}

/// A release, beta or personal build never opens the dev scratch library, so it has no checkout to name (and
/// `env!("CARGO_MANIFEST_DIR")` is the one path that path remapping cannot reach: it is text, not a source location).
#[cfg(not(any(debug_assertions, test)))]
fn repo_root() -> PathBuf {
    PathBuf::new()
}

/// Makes the choice real: in a dev build with no `DELU_HOME`, points it at the scratch
/// library. Call it first in `main`, while the process has one thread.
pub(crate) fn apply() {
    let home_set = std::env::var_os(HOME_ENV).is_some();
    let choice = choose(
        crate::delu_settings::SESSION_ONLY_DEV,
        home_set,
        crate::delu_settings::secrets_forced_memory(),
        &repo_root(),
    );
    if let Library::DevScratch(dir) = choice.library {
        // A failure here is not fatal: the store reports it when it opens the folder.
        let _ = std::fs::create_dir_all(&dir);
        // SAFETY: the only thread is the main one, and nothing has read the environment yet.
        unsafe { std::env::set_var(HOME_ENV, dir) };
        SCRATCH.store(true, Ordering::Relaxed);
    }
}

/// Whether this run opened the dev scratch library by default.
pub(crate) fn scratch_active() -> bool {
    SCRATCH.load(Ordering::Relaxed)
}

/// The log line of a dev run, with no path in it (a folder can be named for private things).
pub(crate) fn log_choice() {
    if scratch_active() {
        crate::logging::write(
            "dev build: scratch library, keys in memory (set DELU_HOME to change)",
        );
    }
}

/// The main window's title: a dev run on its scratch library says so.
pub(crate) fn window_title() -> &'static str {
    if scratch_active() {
        "Delupad (dev scratch)"
    } else {
        "Delupad"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        PathBuf::from("/work/delupad")
    }

    #[test]
    fn a_dev_build_defaults_to_a_scratch_library_and_memory_keys() {
        let c = choose(true, false, false, &repo());
        assert_eq!(
            c.library,
            Library::DevScratch(PathBuf::from("/work/delupad/target/dev-home"))
        );
        assert_eq!(c.keys, Keys::Memory);
    }

    #[test]
    fn a_dev_build_obeys_an_explicit_delu_home() {
        let c = choose(true, true, false, &repo());
        assert_eq!(c.library, Library::Explicit);
        assert_eq!(c.keys, Keys::Memory);
    }

    #[test]
    fn a_release_or_personal_build_keeps_the_usual_library_and_the_keychain() {
        // `dev` is false for a release, a beta and a `personal` build alike.
        let c = choose(false, false, false, &repo());
        assert_eq!(c.library, Library::Usual);
        assert_eq!(c.keys, Keys::Keychain);
    }

    #[test]
    fn a_release_build_obeys_the_two_overrides() {
        let c = choose(false, true, false, &repo());
        assert_eq!(c.library, Library::Explicit);
        assert_eq!(c.keys, Keys::Keychain);
        let c = choose(false, false, true, &repo());
        assert_eq!(c.library, Library::Usual);
        assert_eq!(
            c.keys,
            Keys::Memory,
            "the switch can only turn the keychain off"
        );
    }

    #[test]
    fn the_scratch_library_is_under_this_checkouts_target_folder() {
        let root = repo_root();
        assert!(
            root.join("Cargo.toml").is_file(),
            "{root:?} is the workspace root"
        );
        let Library::DevScratch(dir) = choose(true, false, false, &root).library else {
            panic!("a dev build has a scratch default");
        };
        assert!(dir.starts_with(root.join("target")));
    }

    #[test]
    fn this_builds_channel_matches_the_secret_store_it_opens() {
        // The same inputs the app reads: the choice and `session_only()` cannot drift.
        let c = choose(
            crate::delu_settings::SESSION_ONLY_DEV,
            false,
            crate::delu_settings::secrets_forced_memory(),
            &repo(),
        );
        assert_eq!(c.keys == Keys::Memory, crate::delu_settings::session_only());
        assert_eq!(
            matches!(c.library, Library::DevScratch(_)),
            cfg!(all(debug_assertions, not(feature = "personal")))
        );
    }
}
