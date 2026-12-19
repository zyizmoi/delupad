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

#[cfg(test)]
thread_local! {
    static TEST_KEPT: Cell<bool> = const { Cell::new(false) };
}

/// Says whether the similar-notes files are "on this device" for one test thread.
#[cfg(test)]
pub(crate) fn set_similar_files_for_test(kept: bool) {
    TEST_KEPT.with(|c| c.set(kept));
}

#[cfg(test)]
pub(crate) fn similar_files_for_test() -> bool {
    TEST_KEPT.with(|c| c.get())
}

/// The capability from its two inputs: a forced test answer otherwise whether an
/// embedder stands ready. No build is forced desktop-only any more (slice E): with
/// no embedder every build needs the download — on the web the model lands in the
/// browser's private storage instead of the app cache.
pub(crate) fn resolve(forced: Option<MeaningSearch>, has_embedder: bool) -> MeaningSearch {
    if let Some(forced) = forced {
        return forced;
    }
    if has_embedder {
        MeaningSearch::Ready
    } else {
        MeaningSearch::NeedsDownload
    }
}

/// What this build can actually do with earlier-note search.
pub(crate) fn meaning_search(ws: &Workspace) -> MeaningSearch {
    resolve(
        TEST_CAPABILITY.with(|c| c.get()),
        ws.graph_embedder().is_some(),
    )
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

    #[test]
    fn no_embedder_is_needs_download_on_every_build() {
        // Slice E: the browser build is no longer forced desktop-only; without an
        // embedder every build answers the same.
        assert_eq!(
            resolve(None, false),
            MeaningSearch::NeedsDownload,
            "no embedder: needs download, on the web too"
        );
        assert_eq!(resolve(None, true), MeaningSearch::Ready);
        assert_eq!(
            resolve(Some(MeaningSearch::DesktopOnly), true),
            MeaningSearch::DesktopOnly,
            "the test hook still draws the browser-only state"
        );
    }
}
