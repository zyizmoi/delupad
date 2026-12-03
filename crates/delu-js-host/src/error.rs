//! Error type of the JS host.

use delu_ai::LlmError;

/// Errors from starting or calling the embedded JS engine.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum JsHostError {
    /// The engine thread could not be started or has stopped.
    #[error("js engine unavailable: {0}")]
    Unavailable(String),
    /// A script failed to load or the harness entry point is missing.
    #[error("harness load failed: {0}")]
    Load(String),
    /// The harness threw or rejected.
    #[error("harness error: {0}")]
    Script(String),
    /// The call exceeded its deadline.
    #[error("harness call timed out")]
    Timeout,
}

impl From<JsHostError> for LlmError {
    fn from(e: JsHostError) -> Self {
        match e {
            JsHostError::Timeout => Self::Network("timed out".into()),
            other => Self::InvalidResponse(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_to_llm_error() {
        assert_eq!(
            LlmError::from(JsHostError::Timeout),
            LlmError::Network("timed out".into())
        );
        assert!(matches!(
            LlmError::from(JsHostError::Script("x".into())),
            LlmError::InvalidResponse(m) if m.contains('x')
        ));
    }
}
