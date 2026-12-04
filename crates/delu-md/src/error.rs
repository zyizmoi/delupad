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
    /// A frontmatter key must be non-empty and use only A-Z, a-z, 0-9, '_' and '-'.
    #[error("invalid frontmatter key {0:?}: use only A-Z, a-z, 0-9, '_' and '-'")]
    InvalidFrontmatterKey(String),
    /// A link target must not hold control characters or any of `"\[]|#^`, nor outer blanks.
    #[error("invalid link target {0:?}")]
    InvalidLinkTarget(String),
    /// The key holds a value this writer will not rewrite (a block scalar, a mapping, or a
    /// flow list with comments inside).
    #[error("frontmatter key {0:?} holds a value that cannot be edited safely")]
    UnsupportedFrontmatterValue(String),
    /// The text is not the text the edit was made against.
    #[error("the text no longer matches the edit")]
    EditMismatch,
}
