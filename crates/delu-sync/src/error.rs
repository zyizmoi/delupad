//! Crate error type.

/// Errors from this crate. Merging notes never fails; the annotation log and format file merges can.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The annotation logs could not be merged.
    #[error("could not merge annotation logs: {0}")]
    Annotations(#[from] delu_annot::Error),
    /// A `.delu/format.json` could not be read.
    #[error(transparent)]
    Format(#[from] delu_annot::FormatError),
}
