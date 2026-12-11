//! Which paths of the in-memory library changed since they were last persisted.
//!
//! The web build keeps its library in memory ([`crate::vfs`]) and saves it behind
//! the scenes to the browser's storage. Each mutation of the in-memory tree
//! records its path here; the saver later takes the set, looks at what each path
//! is *now* (a file, a folder or gone) and writes just that. Recording paths
//! rather than operations makes a burst of edits to one note a single write, and
//! a rename a pair of paths. This type has no platform code, so it is tested natively.

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Scratch space (`vfs::temp_dir`): never persisted.
const SCRATCH: &str = "/tmp";

/// A set of changed paths with a counter that moves on every new change.
///
/// ```
/// use delu_doc::vfs_journal::Journal;
/// use std::path::Path;
///
/// let mut j = Journal::default();
/// j.mark(Path::new("/Notes/a.md"));
/// j.mark(Path::new("/Notes/a.md"));
/// assert_eq!(j.take(), vec![Path::new("/Notes/a.md")]);
/// assert!(j.is_empty());
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Journal {
    dirty: BTreeSet<PathBuf>,
    generation: u64,
}

impl Journal {
    /// Records that `path` changed. Scratch paths (under `/tmp`) are ignored.
    /// Returns whether it was recorded.
    pub fn mark(&mut self, path: &Path) -> bool {
        if path.starts_with(SCRATCH) {
            return false;
        }
        self.generation = self.generation.wrapping_add(1);
        self.dirty.insert(path.to_path_buf());
        true
    }

    /// Hands out the changed paths, parents before children, and forgets them.
    pub fn take(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// Puts paths back after a failed save, without counting them as new changes.
    pub fn requeue(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.dirty.extend(paths);
    }

    /// Whether nothing waits to be saved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dirty.is_empty()
    }

    /// A number that differs after every [`Journal::mark`]: a saver that sees it unchanged
    /// for a while knows the edits have paused.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_marks_coalesce_and_order_parents_first() {
        let mut j = Journal::default();
        for p in ["/L/b.md", "/L", "/L/a.md", "/L/b.md"] {
            assert!(j.mark(Path::new(p)));
        }
        let got = j.take();
        assert_eq!(got, ["/L", "/L/a.md", "/L/b.md"].map(PathBuf::from));
        assert!(j.is_empty());
        assert!(j.take().is_empty());
    }

    #[test]
    fn scratch_is_ignored() {
        let mut j = Journal::default();
        assert!(!j.mark(Path::new("/tmp/x")));
        assert!(!j.mark(Path::new("/tmp")));
        assert!(
            j.mark(Path::new("/tmpfoo")),
            "only the folder /tmp, not names that start with it"
        );
        assert_eq!(j.generation(), 1);
    }

    #[test]
    fn generation_moves_on_marks_not_requeues() {
        let mut j = Journal::default();
        j.mark(Path::new("/a"));
        let g = j.generation();
        let taken = j.take();
        j.requeue(taken);
        assert_eq!(j.generation(), g);
        assert!(!j.is_empty());
        j.mark(Path::new("/a"));
        assert_ne!(j.generation(), g);
    }
}
