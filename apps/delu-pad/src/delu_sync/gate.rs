//! Whether sync may run in this build at all. The one place that decides it.
//!
//! Only build-time facts switch sync off:
//!
//! * the web build (`wasm32`): both kinds, until the browser-held-key rewrite (no rounds,
//!   no secret saved in the browser);
//! * the `beta` Cargo feature (every 0.x release): git sync (“Send to a git host”) always,
//!   and Delu Sync only on the systems in [`DSYNC_CLOSED_IN_BETA`].
//!
//! The gate is consulted at every sync round-starter (git sync's root, Delu Sync's effective
//! root, and with them quit and focus flushes, the palette's merge review and the
//! epoch-raise prompt) and by the Sync page, which draws a greyed-out “Coming soon” row in
//! place of the live controls of whichever kind is off.
//! Saved preferences are never rewritten here: a build with a gate on over sync-on
//! preferences never starts a round of that kind, and a later build with the gate off
//! resumes it.
//!
//! Earlier-note search is not sync and is not gated: the library watcher
//! (which also refreshes the editor on outside edits) and the embedding
//! model tick keep running in every build.

use std::cell::Cell;

/// The systems ([`std::env::consts::OS`] names) where a beta keeps Delu Sync off, because it
/// has not been tried there. Closing or opening one is a change to this line alone.
const DSYNC_CLOSED_IN_BETA: &[&str] = &["windows"];

thread_local! {
    /// Test-only override, so render tests can draw either state on any
    /// build (the same pattern as `capability::set_for_test`).
    static TEST_FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Overrides both gates for one render test (true: off). None restores the build answer.
#[cfg(test)]
pub(crate) fn set_for_test(value: Option<bool>) {
    TEST_FORCE.with(|c| c.set(value));
}

fn forced() -> Option<bool> {
    if cfg!(test) {
        TEST_FORCE.with(Cell::get)
    } else {
        None
    }
}

/// Delu Sync's answer for a build: `os` is a [`std::env::consts::OS`] name.
fn dsync_off_in(beta: bool, web: bool, os: &str) -> bool {
    web || (beta && DSYNC_CLOSED_IN_BETA.contains(&os))
}

/// Git sync's answer for a build.
fn git_off_in(beta: bool, web: bool) -> bool {
    beta || web
}

/// True when this build must not run Delu Sync.
pub(crate) fn dsync_off() -> bool {
    forced().unwrap_or_else(|| {
        dsync_off_in(
            cfg!(feature = "beta"),
            cfg!(target_family = "wasm"),
            std::env::consts::OS,
        )
    })
}

/// True when this build must not run git sync.
pub(crate) fn git_off() -> bool {
    forced().unwrap_or_else(|| git_off_in(cfg!(feature = "beta"), cfg!(target_family = "wasm")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beta_may_sync_with_delu_sync_and_not_with_git() {
        for os in ["macos", "linux", "android"] {
            assert!(!dsync_off_in(true, false, os), "{os}");
        }
        assert!(dsync_off_in(true, false, "windows"));
        assert!(git_off_in(true, false));
        assert!(!dsync_off_in(false, false, "windows"));
        assert!(!git_off_in(false, false));
    }

    #[test]
    fn the_web_may_not_sync() {
        for beta in [false, true] {
            assert!(dsync_off_in(beta, true, ""));
            assert!(git_off_in(beta, true));
        }
    }

    #[test]
    fn the_test_hook_overrides_the_build_answers() {
        set_for_test(None);
        let build = (dsync_off(), git_off());
        for off in [true, false] {
            set_for_test(Some(off));
            assert_eq!((dsync_off(), git_off()), (off, off));
        }
        set_for_test(None);
        assert_eq!((dsync_off(), git_off()), build);
    }
}
