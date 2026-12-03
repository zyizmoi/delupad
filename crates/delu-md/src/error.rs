//! Error type for fallible edits.

use thiserror::Error;

/// Why an edit could not be applied.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum MdError {
    /// The block index is past the end of the document.
    #[error("no block at index {index} (document has {len} blocks)")]
    NoSuchBlock {
        /// The requested index.
        index: usize,
        /// Number of blocks in the document.
        len: usize,
    },
    /// The source text is not the text the document was parsed from.
    #[error("document is stale: block ranges do not fit the given source")]
    StaleDocument,
    /// A block id contained characters other than `A-Za-z0-9-`, or was empty.
    #[error("invalid block id {0:?}: use only A-Z, a-z, 0-9 and '-'")]
    InvalidBlockId(String),
}
