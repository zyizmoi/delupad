//! What can go wrong.

/// Why a link could not be made or opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The part after `#` is missing, cut short or from a newer version.
    #[error("this link is incomplete")]
    Incomplete,
    /// Not a link id.
    #[error("this is not a link id")]
    LinkId,
    /// The page, one of its pictures or the whole link is over its size limit.
    #[error("the note is too large to share")]
    TooLarge,
    /// The locked bytes did not open, or do not say what a shared note says.
    #[error("the shared note could not be opened")]
    Unreadable,
    /// A piece the manifest names has not been handed over.
    #[error("a piece of the shared note is missing")]
    Missing,
    /// The cryptography refused.
    #[error(transparent)]
    Crypt(#[from] delu_crypt::Error),
    /// No randomness.
    #[error("no randomness available")]
    Random,
}
