//! Crate error type.

/// Errors from this crate. Merging notes never fails; only the annotation log merge can.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The annotation logs could not be merged.
    #[error("could not merge annotation logs: {0}")]
    Annotations(#[from] delu_annot::Error),
}
