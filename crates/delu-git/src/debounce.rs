//! When to commit: after a calm spell, and on quit.
//!
//! The type lives in `delu-ports` (slice 6) so the web build's shared
//! Delu Sync debounce can use it without linking this crate; re-exported
//! here so existing callers are unchanged.

pub use delu_ports::{COMMIT_IDLE_MS, CommitDebounce};
