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
//! * [`detect_conflict_copy`] recognises copies made by Syncthing, Dropbox or Delu itself.
//! * [`find_conflicts`] and [`resolve_conflict`] read and clear the callouts for a merge view.
//! * [`classify`] picks the [`MergeStrategy`] for a path; [`conflict_copy_name`] names the
//!   file kept beside the original; [`gitattributes`] is the text the app writes for git.
//!
//! # The conflict callout
//!
//! When both sides changed the same text in different ways, the merge keeps both versions in
//! the note as an Obsidian callout, so nothing is lost and no tool-specific markers appear:
//!
//! ```text
//! > [!conflict] Edited on two devices
//! > Keep the version you want, then delete the other one and this callout.
//! >
//! > **This device**
//! >
//! > Our paragraph.
//! >
//! > **Other device**
//! >
//! > Their paragraph.
//! ```
//!
//! ```
//! use delu_sync::merge_markdown;
//!
//! let base = "# Plan\n\nFirst.\n\nSecond.\n";
//! let ours = "# Plan\n\nFirst, edited.\n\nSecond.\n";
//! let theirs = "# Plan\n\nFirst.\n\nSecond, edited.\n";
//! let out = merge_markdown(base, ours, theirs);
//! assert_eq!(out.text, "# Plan\n\nFirst, edited.\n\nSecond, edited.\n");
//! assert!(out.conflicts.is_empty());
//! ```

mod detect;
mod diff3;
mod error;
mod frontmatter;
mod markdown;
mod resolve;
mod strategy;

pub use detect::{ConflictCopy, ConflictSource, detect_conflict_copy};
pub use error::Error;
pub use markdown::{ConflictLocation, ConflictRegion, MergeOutcome, merge_markdown};
pub use resolve::{CalloutConflict, Keep, find_conflicts, resolve_conflict};
pub use strategy::{MergeStrategy, classify, conflict_copy_name, gitattributes};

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
