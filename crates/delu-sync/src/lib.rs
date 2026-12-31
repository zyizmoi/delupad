#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap pure function; `#[must_use]` on each adds noise.
#![allow(clippy::must_use_candidate)]
//! Conflict rules for syncing a vault, as pure functions.
//!
//! No filesystem, clock, threads or randomness: callers pass the text, the device name and the
//! date. Builds for `wasm32-unknown-unknown`.
//!
//! * [`merge_markdown`]: block-aware three-way merge of a note.
//! * [`merge_annotation_logs`]: union of two annotation event logs.
//! * [`merge_format_files`]: the larger data format epoch of two `.delu/format.json` files.
//! * [`detect_conflict_copy`] recognises copies made by Syncthing, Dropbox or Delu itself.
//! * [`find_conflicts`] and [`resolve_conflict`] read and clear legacy callouts; [`find_clashes`]
//!   reads the clash pairs new merges write.
//! * [`is_synced`]: the files of a library that travel, and so which never do.
//! * [`classify`] picks the [`MergeStrategy`] for a path; [`conflict_copy_name`] names the
//!   file kept beside the original; [`gitattributes`] is the text the app writes for git.
//! * [`word_diff`] lines two texts up token by token, for history scrubbing and picking edits.
//! * [`hunks`], [`compose`] and [`render`] pick single changes between two texts, as byte
//!   ranges copied whole from one side or the other (the History picker and, later, conflicts).
//! * [`manifest`]: the §7.4 snapshot/delta manifest formats (unknown fields preserved).
//! * [`qr`]: the frozen pairing QR payload (§7.2 step 1).
//! * [`client`]: Delu Sync client ceremonies over ports — create a vault, recover with
//!   the recovery key, pair by QR or manual code, publish roster snapshots (§7.2, §7.6).
//!
//! # The clash pair
//! When both sides changed the same text in different ways, the merge keeps both versions in
//! the note between HTML-comment tokens, in device-name order, so nothing is lost and no
//! action is forced:
//!
//! ```text
//! <!-- delu-clash -->
//! Our paragraph.
//!
//! <!-- delu-clash-also -->
//! Their paragraph.
//! <!-- /delu-clash -->
//! ```
//!
//! Legacy `> [!conflict]` callouts in older notes still parse with [`find_conflicts`];
//! new merges no longer write them.
//!
//! ```
//! use delu_sync::merge_markdown;
//!
//! let base = "# Plan\n\nFirst.\n\nSecond.\n";
//! let ours = "# Plan\n\nFirst, edited.\n\nSecond.\n";
//! let theirs = "# Plan\n\nFirst.\n\nSecond, edited.\n";
//! let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
//! assert_eq!(out.text, "# Plan\n\nFirst, edited.\n\nSecond, edited.\n");
//! assert!(out.conflicts.is_empty());
//! ```
pub mod client;
mod detect;
mod diff3;
pub mod engine;
mod entry;
mod error;
mod frontmatter;
pub mod graph;
pub mod manifest;
mod markdown;
mod names;
mod own_files;
mod pick;
pub mod planner;
pub mod qr;
mod resolve;
mod rotation;
pub mod shared;
mod strategy;
mod words;
pub use delu_annot::is_synced;
pub use detect::{ConflictCopy, ConflictSource, detect_conflict_copy};
pub use diff3::merge_words;
pub use error::Error;
pub use markdown::{ConflictLocation, ConflictRegion, MergeOutcome, merge_markdown};
pub use names::fold;
pub use pick::{Grain, Hunk, HunkId, Hunks, Piece, Side, compose, hunks, render};
pub use resolve::{
    CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN, CalloutConflict, ClashAction, ClashConflict, ClashFault,
    Keep, OwnVersion, apply_clash_action, check_clash_pairs, clash_versions, find_clashes,
    find_conflicts, find_whole_clashes, has_one_divider, is_property_pair, is_property_shaped,
    leading_property_pairs, own_versions, resolve_conflict,
};
pub use strategy::{MergeStrategy, classify, conflict_copy_name, gitattributes};
pub use words::{MAX_TOKENS, WordKind, WordOp, word_diff, word_token_ranges};

/// Merges two copies of `.delu/format.json`: the larger epoch wins.
///
/// # Errors
///
/// Returns [`Error::Format`] if either copy cannot be read; keep both files then.
///
/// ```
/// assert_eq!(delu_sync::merge_format_files(r#"{"epoch":2}"#, r#"{"epoch":1}"#)?, "{\"epoch\":2}\n");
/// # Ok::<(), delu_sync::Error>(())
/// ```
pub fn merge_format_files(ours: &str, theirs: &str) -> Result<String, Error> {
    Ok(delu_annot::merge_format(ours, theirs)?)
}

/// Merges two annotation event logs (JSONL): the union of lines, deduplicated by event id.
/// Lossless: events and fields a newer version wrote are kept byte for byte.
///
/// # Errors
///
/// Returns [`Error::Annotations`] if an event cannot be re-encoded.
///
/// ```
/// assert_eq!(delu_sync::merge_annotation_logs("", "")?, "");
/// # Ok::<(), delu_sync::Error>(())
/// ```
pub fn merge_annotation_logs(a: &str, b: &str) -> Result<String, Error> {
    Ok(delu_annot::merge_logs(a, b)?)
}
