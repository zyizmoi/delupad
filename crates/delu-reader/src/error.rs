//! Crate error type.

/// Why a [`ReaderSession`](crate::ReaderSession) call failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReaderError {
    /// The workspace refused a read or write.
    #[error(transparent)]
    Core(#[from] delu_core::Error),
    /// The reader engine refused a manual request.
    #[error(transparent)]
    Engine(#[from] delu_ai::EngineError),
    /// The model call failed.
    #[error("model call failed: {0}")]
    Llm(#[from] delu_ai::LlmError),
    /// The model reply could not be read at all.
    #[error("model reply unusable: {0}")]
    Response(#[from] delu_ai::ProcessError),
    /// The note has not been opened in this session.
    #[error("note is not open: {0}")]
    NoteNotOpen(String),
    /// The block reference matches no block of the note.
    #[error("no such block: {0}")]
    UnknownBlock(String),
    /// The note has no annotation with this id.
    #[error("no such annotation: {0}")]
    NoSuchAnnotation(String),
    /// Feedback actions apply to AI annotations only.
    #[error("not an AI annotation: {0}")]
    NotAiAnnotation(String),
}
