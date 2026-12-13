//! Whether sync may run in this build at all.
//!
//! Two build-time decisions switch sync off, and nothing else can:
//!
//! * the `beta` Cargo feature (closed desktop beta: sync is “Coming soon” —
//!   no rounds, no network to a sync host, no hitched rows in Settings), and
//! * the web build (`wasm32`), where Delu Sync stays off until the
//!   browser-held-key rewrite (no rounds, no secret saved in the browser).
//!
//! The gate is consulted at every sync round-starter (git sync's root, Delu
//! Sync's effective root — and with them quit and focus flushes — the
//! palette's merge review and the epoch-raise prompt) and by the Settings
//! rows, which draw greyed-out “Coming soon” rows instead of live controls
//! while it holds.
//! Saved preferences are never rewritten here: a build with the gate on over
//! sync-on preferences simply never starts a round, and a later build with
//! the gate off resumes them.
//!
//! Earlier-note search is not sync and is not gated: the library watcher
//! (which also refreshes the editor on outside edits) and the embedding
//! model tick keep running in beta builds.

use std::cell::Cell;

thread_local! {
    /// Test-only override, so render tests can draw either state on any
    /// build (the same pattern as `capability::set_for_test`).
    static TEST_FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Overrides the gate for one render test. None restores the build answer.
#[cfg(test)]
pub(crate) fn set_for_test(value: Option<bool>) {
    TEST_FORCE.with(|c| c.set(value));
}

/// True when this build must not run any sync: beta feature on, or wasm.
pub(crate) fn sync_off() -> bool {
    #[cfg(test)]
    if let Some(forced) = TEST_FORCE.with(|c| c.get()) {
        return forced;
    }
    cfg!(feature = "beta") || cfg!(target_family = "wasm")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_hook_overrides_the_build_answer() {
        let build = cfg!(feature = "beta") || cfg!(target_family = "wasm");
        set_for_test(Some(!build));
        assert_eq!(sync_off(), !build);
        set_for_test(None);
        assert_eq!(sync_off(), build);
    }

    /// The web build's answer is off no matter how the test hook is left:
    /// with no force, wasm32 builds gate Delu Sync until the browser-held-key
    /// rewrite. (On native non-beta builds this asserts the live answer.)
    #[test]
    fn the_gate_matches_the_build_features() {
        set_for_test(None);
        assert_eq!(
            sync_off(),
            cfg!(feature = "beta") || cfg!(target_family = "wasm")
        );
    }
}
