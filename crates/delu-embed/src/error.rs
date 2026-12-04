//! Crate error type.

/// Why a model could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EmbedError {
    /// The weights file is not a usable `safetensors` file.
    #[error("bad model weights: {0}")]
    Weights(String),
    /// The vocabulary is empty or does not fit the weights.
    #[error("bad vocabulary: {0}")]
    Vocab(String),
    /// The model files could not be read or fetched (reported by the platform loader).
    #[error("model not available: {0}")]
    Unavailable(String),
}
