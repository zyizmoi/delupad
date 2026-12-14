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

impl ReaderError {
    /// What to tell the author: plain words and a next step, never an internal name or id.
    ///
    /// ```
    /// use delu_reader::ReaderError;
    /// let e = ReaderError::Llm(delu_ai::LlmError::Auth);
    /// assert!(e.friendly().contains("Settings"));
    /// assert!(!ReaderError::UnknownBlock("Index(4)".into()).friendly().contains("Index"));
    /// ```
    pub fn friendly(&self) -> String {
        match self {
            Self::Llm(e) => friendly_llm(e),
            Self::Response(_) => "The model's answer could not be read. Try again.".into(),
            Self::Engine(delu_ai::EngineError::Busy) => {
                "Delu is already reading. Stop it, or wait for it to finish.".into()
            }
            Self::Engine(delu_ai::EngineError::NothingToReview) => {
                "There is nothing to read yet. Write a paragraph first.".into()
            }
            Self::Engine(delu_ai::EngineError::NotNow(why)) => format!("Not now: {why}."),
            Self::Engine(_) => "Delu can't read right now. Try again in a moment.".into(),
            Self::Core(_) => "Delu could not use the note. Reopen it and try again.".into(),
            Self::NoteNotOpen(_) | Self::UnknownBlock(_) => {
                "Delu lost its place in the note. Try again.".into()
            }
            Self::NoSuchAnnotation(_) | Self::NotAiAnnotation(_) => {
                "That note is gone or not Delu's to change.".into()
            }
        }
    }
}

/// What to tell the author about a failed model call, with a next step.
///
/// ```
/// use delu_reader::friendly_llm;
/// assert!(friendly_llm(&delu_ai::LlmError::Auth).contains("Settings \u{203a} Delu AI"));
/// assert!(friendly_llm(&delu_ai::LlmError::ModelRefused { model: "m".into() }).contains("Pick another"));
/// let refused = friendly_llm(&delu_ai::LlmError::ProviderRefused { status: 400 });
/// assert!(refused.contains("AI service turned the request down"), "{refused}");
/// assert!(!refused.contains("answer didn't come through"), "{refused}");
/// ```
pub fn friendly_llm(e: &delu_ai::LlmError) -> String {
    use delu_ai::LlmError as E;
    match e {
        E::Auth => {
            "Delu couldn't sign in to the model. Add a key, or continue with ChatGPT, in Settings \u{203a} Delu AI.".into()
        }
        E::ModelRefused { .. } => {
            "Delu couldn't use that model with this key. Pick another in Settings \u{203a} Delu AI.".into()
        }
        E::Network(_) => {
            "Delu couldn't reach the model. Check your connection and try again.".into()
        }
        E::Unavailable { .. } => {
            "The AI service is unavailable right now. Try again in a minute.".into()
        }
        E::ProviderRefused { .. } => {
            "The AI service turned the request down. Try again, or check Settings \u{203a} Delu AI.".into()
        }
        E::QuotaExceeded(body) if body.to_ascii_lowercase().contains("subscription_sharing_usage_limit_exceeded") => {
            "ChatGPT plan limit reached. Manage usage in ChatGPT settings. The Manage usage link is in Settings \u{203a} Delu AI.".into()
        }
        E::QuotaExceeded(_) => {
            "The model's limit was reached. Check your plan in Settings \u{203a} Delu AI.".into()
        }
        E::PlanRefused(_) => {
            "ChatGPT plan usage isn't available for this account. Use your own API key in Settings \u{203a} Delu AI, or check ChatGPT Settings \u{203a} Usage.".into()
        }
        E::RateLimited { .. } => "The model asked Delu to slow down. Try again in a moment.".into(),
        E::Truncated | E::InvalidResponse(_) => {
            "The model's answer didn't come through. Try again.".into()
        }
        E::Unsupported(_) => {
            "This model can't do that. Pick another in Settings \u{203a} Delu AI.".into()
        }
        _ => "The model call failed. Try again.".into(),
    }
}
