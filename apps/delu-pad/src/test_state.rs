//! Test-only state isolation: every test that builds an app gets a fresh root under the temp dir.
//!
//! `delu-doc`'s `test-state-root` feature (on for bin tests only) sends preferences, window state,
//! library state, caches and the default library to this root. A test can then seed its own
//! preferences without another test on the same libtest thread seeing them.

use gpui::TestAppContext;

/// Start a test with its own state root, with no preferences or window state from earlier tests.
pub(crate) fn fresh(cx: &TestAppContext) {
    // The app reads time from the test's executor clock, which only the test moves.
    crate::clock::bind(&cx.executor());
    // A fresh test starts with the animated re-wrap off: glyph-position tests assume a still
    // layout between frames; the re-wrap's own frame walks turn it on.
    crate::design::motion::set_reflow_for_test(false);
    let name = cx.test_function_name().unwrap_or("test");
    let root = delu_doc::app_dirs::reset_test_root(name);
    crate::settings::clear_prefs_for_test();
    crate::delu_settings::clear_local_ai_override_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two sidebar render tests used to fail when the owner had closed the sidebar: a test
    /// must not inherit whatever preference a previous run, or another test, saved.
    #[gpui::test]
    fn a_saved_sidebar_preference_does_not_leak_between_test_roots(cx: &mut TestAppContext) {
        fresh(cx);
        let first = crate::store::Store::settings_dir();
        std::fs::write(first.join("preferences.json"), r#"{"sidebar_closed":true}"#).unwrap();
        crate::settings::load();
        assert!(crate::settings::prefs().sidebar_closed);

        // A fresh root on the same test thread: the saved file is out of scope again.
        fresh(cx);
        let second = crate::store::Store::settings_dir();
        assert_ne!(first, second);
        assert!(!second.join("preferences.json").exists());
        crate::settings::load();
        assert!(!crate::settings::prefs().sidebar_closed);
    }
}
