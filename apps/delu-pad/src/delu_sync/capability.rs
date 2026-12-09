//! One answer to "can this build search earlier notes by meaning?", shared by Settings and the graph.
//!
//! The saved preference is never changed here. Settings and the graph show the effective state of
//! this build; a test hook lets the render tests draw the browser state on native.

use std::cell::Cell;

use crate::app::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeaningSearch {
    /// A model, or the dev demo's stand-in, is available now.
    Ready,
    /// This platform can fetch the model, but it is not on or not ready.
    NeedsDownload,
    /// This build cannot fetch or run it.
    DesktopOnly,
}

thread_local! {
    static TEST_CAPABILITY: Cell<Option<MeaningSearch>> = const { Cell::new(None) };
}

/// Overrides the capability for one render test. None restores the platform answer.
#[cfg(test)]
pub(crate) fn set_for_test(value: Option<MeaningSearch>) {
    TEST_CAPABILITY.with(|c| c.set(value));
}

/// The contradiction row's sub-line: the browser compares shared words, not embeddings.
pub(crate) fn contradiction_copy() -> &'static str {
    if cfg!(target_family = "wasm") {
        "Compares shared words in the browser. The desktop app can compare by meaning."
    } else {
        ""
    }
}

/// What this build can actually do with earlier-note search.
pub(crate) fn meaning_search(ws: &Workspace) -> MeaningSearch {
    if let Some(forced) = TEST_CAPABILITY.with(|c| c.get()) {
        return forced;
    }
    if ws.graph_embedder().is_some() {
        return MeaningSearch::Ready;
    }
    if cfg!(target_family = "wasm") {
        MeaningSearch::DesktopOnly
    } else {
        MeaningSearch::NeedsDownload
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_hook_lets_a_native_test_draw_the_web_capability() {
        set_for_test(Some(MeaningSearch::DesktopOnly));
        assert_eq!(
            TEST_CAPABILITY.with(|c| c.get()),
            Some(MeaningSearch::DesktopOnly)
        );
        set_for_test(None);
        assert_eq!(TEST_CAPABILITY.with(|c| c.get()), None);
    }
}
