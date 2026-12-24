//! Annotations: W3C-style anchors, JSONL sidecar event log, re-anchoring.
//!
//! Annotations live in a per-note sidecar JSONL file and never in the Markdown.
//! All offsets are counted in Unicode scalar values (`char`s) of the note text.
//! Nothing here reads the clock, files or randomness: callers pass time and IDs.
//!
//! The crate also holds what a library's files are to a sync ([`is_synced`], [`library_gitignore`]):
//! it is what the document engine and both syncs already share.
//!
//! ```
//! use delu_annot::{Anchor, Located, locate};
//!
//! let old = "Parking mandates raise rents. Scrap them.";
//! let anchor = Anchor::from_range(old, 0, 16);
//! let new = "Intro.\n\nParking mandates raise rents. Scrap them.";
//! assert!(matches!(locate(new, &anchor), Located::Exact { start: 8, end: 24 }));
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod anchor;
mod error;
mod evidence;
mod format;
mod log;
mod model;
mod raw;
mod synced;
mod text;

pub use anchor::{
    DEFAULT_MIN_SCORE, Located, locate, locate_with, reanchor_all, reanchor_events, remap, state_on,
};
pub use error::Error;
pub use evidence::{
    EvidenceRecord, parse_evidence_index, render_evidence_index, telling_quote, text_fingerprint,
};
pub use format::{
    Access, Channel, Epoch, FORMAT_PATH, FormatError, Support, UPDATE_NOTICE, format_json,
    merge_format, parse_format,
};
pub use log::{Event, ParseError, ParseResult, fold, home_path, merge_logs, parse_jsonl, to_jsonl};
pub use model::{
    Anchor, Annotation, AnnotationId, Author, BlockId, CONTEXT_LEN, Confidence, EventId, Kind,
    NoteId, Reply, ReplyId, Severity, SourceQuote, State,
};
pub use raw::{IdField, merge_jsonl};
pub use synced::{is_synced, library_gitignore};
pub use text::{block_hash, quote_in_text, quote_spans, same_block};
