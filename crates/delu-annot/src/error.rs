//! Crate error type.

/// Errors from this crate. Parsing never errors (bad lines are reported in
/// [`ParseResult`](crate::ParseResult)); only serialising can fail.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// An event could not be serialised to JSON.
    #[error("could not serialise event: {0}")]
    Serialize(#[from] serde_json::Error),
}
