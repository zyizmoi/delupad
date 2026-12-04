//! When to commit: after a quiet spell, and on quit.

/// How long edits must stop before they are committed: 2 minutes (BRIEF §4.4).
pub const COMMIT_IDLE_MS: u64 = 120_000;

/// Decides when edits should be committed. Time comes in as arguments (Unix ms).
///
/// Every edit pushes the commit back by the idle time, so a long writing session makes one
/// commit after it ends, not one every two minutes.
///
/// ```
/// use delu_git::CommitDebounce;
///
/// let mut d = CommitDebounce::new(1_000);
/// assert!(!d.due(0));           // nothing edited
/// d.edited(10);
/// d.edited(900);                // still typing
/// assert!(!d.due(1_800));
/// assert!(d.due(1_900));        // quiet for a full second
/// d.committed();
/// assert!(!d.due(9_999));
/// d.edited(10_000);
/// assert!(d.pending());         // quit now: commit right away
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitDebounce {
    idle_ms: u64,
    last_edit_ms: Option<u64>,
}

impl Default for CommitDebounce {
    fn default() -> Self {
        Self::new(COMMIT_IDLE_MS)
    }
}

impl CommitDebounce {
    /// A debounce that waits `idle_ms` of quiet.
    pub fn new(idle_ms: u64) -> Self {
        Self {
            idle_ms,
            last_edit_ms: None,
        }
    }

    /// Records an edit (a save, or a change reported by the watcher) at `now_ms`.
    pub fn edited(&mut self, now_ms: u64) {
        self.last_edit_ms = Some(self.last_edit_ms.map_or(now_ms, |t| t.max(now_ms)));
    }

    /// True if something is waiting to be committed, whatever the time. Check this on quit.
    pub fn pending(&self) -> bool {
        self.last_edit_ms.is_some()
    }

    /// True once edits have been quiet for the idle time.
    pub fn due(&self, now_ms: u64) -> bool {
        self.last_edit_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= self.idle_ms)
    }

    /// Milliseconds until [`due`](Self::due) turns true, or `None` if nothing is pending.
    /// Use it to set a timer.
    pub fn wait_ms(&self, now_ms: u64) -> Option<u64> {
        self.last_edit_ms
            .map(|t| (t + self.idle_ms).saturating_sub(now_ms))
    }

    /// Call after a commit so the next edit starts a new wait.
    pub fn committed(&mut self) {
        self.last_edit_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_two_minutes() {
        let mut d = CommitDebounce::default();
        d.edited(0);
        assert!(!d.due(119_999));
        assert!(d.due(120_000));
        assert_eq!(d.wait_ms(100_000), Some(20_000));
        assert_eq!(d.wait_ms(500_000), Some(0));
    }

    #[test]
    fn an_old_timestamp_never_moves_the_edit_back() {
        let mut d = CommitDebounce::new(10);
        d.edited(100);
        d.edited(50);
        assert!(!d.due(105));
        assert!(d.due(110));
    }

    #[test]
    fn idle_state_has_no_wait() {
        let d = CommitDebounce::new(10);
        assert_eq!(d.wait_ms(5), None);
        assert!(!d.pending());
    }
}
