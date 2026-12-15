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

/// The action a provider failure's one plain line offers beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureAction {
    /// Open Settings › Delu AI to pick another model (the gallery's "Change model").
    ChangeModel,
    /// Run the same request again.
    TryAgain,
}

/// One provider failure, as the UI may show it: a single short plain line (lower case, a
/// clause) and the action that helps. The provider's raw body never appears here; callers
/// log the raw error instead (without any note text). This is the one mapping every
/// surface shares: the note bar's stopped state and the Connections panel footer both
/// read their words from here, so the same reason is worded the same everywhere.
///
/// ```
/// use delu_reader::{FailureAction, plain_llm_failure};
/// let f = plain_llm_failure(&delu_ai::LlmError::Auth, 0);
/// assert_eq!(f.action, FailureAction::ChangeModel);
/// assert!(!f.line.contains('{'));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainFailure {
    /// The plain line, lower case (a UI that starts a sentence capitalises it).
    pub line: String,
    /// What to offer beside the line.
    pub action: FailureAction,
}

impl PlainFailure {
    /// The line ready to start a sentence (first letter capitalised).
    #[must_use]
    pub fn display_line(&self) -> String {
        let mut chars = self.line.chars();
        match chars.next() {
            Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
            None => String::new(),
        }
    }
}

/// The reset time a quota error body carries, when it carries one: a Unix epoch in seconds
/// or milliseconds among the body's digits. `None` when the provider gave no
/// machine-readable time. The body itself is never shown; only the time is read from it.
#[must_use]
pub fn quota_reset_ms(e: &delu_ai::LlmError, now_ms: u64) -> Option<u64> {
    let delu_ai::LlmError::QuotaExceeded(body) = e else {
        return None;
    };
    let digits: Vec<&str> = body.split(|c: char| !c.is_ascii_digit()).collect();
    for d in digits {
        if d.len() == 13
            && let Ok(v) = d.parse::<u64>()
            && (1_577_836_800_000..2_577_036_800_000).contains(&v)
        {
            return Some(v.max(now_ms));
        }
        if d.len() == 10
            && let Ok(v) = d.parse::<u64>()
            && (1_577_836_800..2_577_036_800).contains(&v)
        {
            return Some(v.saturating_mul(1_000).max(now_ms));
        }
    }
    None
}

/// "22 Dec" from Unix ms (civil from days, Howard Hinnant).
fn day_month(ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = i64::try_from(ms / 86_400_000).unwrap_or(0);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let _ = era;
    let idx = usize::try_from((m - 1).clamp(0, 11)).unwrap_or(0);
    format!("{d} {}", MONTHS[idx])
}

/// A failed model call as one short plain line and the action that helps: a used-up plan
/// says when it frees up (when the provider named a time), a refused key or model points
/// at picking another, and being offline or an unusable answer offers another try. No
/// provider body, status or internal name ever reaches the line.
#[must_use]
pub fn plain_llm_failure(e: &delu_ai::LlmError, now_ms: u64) -> PlainFailure {
    use delu_ai::LlmError as E;
    let plain = |line: &str, action: FailureAction| PlainFailure {
        line: line.to_owned(),
        action,
    };
    match e {
        E::QuotaExceeded(_) | E::PlanRefused(_) => {
            let line = match quota_reset_ms(e, now_ms) {
                Some(at) => format!("plan limit used up until {}", day_month(at)),
                None => "plan limit used up".to_owned(),
            };
            PlainFailure {
                line,
                action: FailureAction::ChangeModel,
            }
        }
        E::RateLimited { .. } => {
            plain("the model asked Delu to slow down", FailureAction::TryAgain)
        }
        E::Auth => plain("couldn't sign in to the model", FailureAction::ChangeModel),
        E::ModelRefused { .. } => plain(
            "that model was refused for this key",
            FailureAction::ChangeModel,
        ),
        E::ProviderRefused { .. } => plain(
            "the AI service turned the request down",
            FailureAction::ChangeModel,
        ),
        E::Unsupported(_) => plain("this model can't do that", FailureAction::ChangeModel),
        E::Network(_) => plain("couldn't reach the model", FailureAction::TryAgain),
        E::Unavailable { .. } => plain("the AI service is unavailable", FailureAction::TryAgain),
        E::Truncated | E::InvalidResponse(_) => plain(
            "the model's answer didn't come through",
            FailureAction::TryAgain,
        ),
        _ => plain("the model call failed", FailureAction::TryAgain),
    }
}

#[cfg(test)]
mod tests {
    use super::{FailureAction, plain_llm_failure};

    #[test]
    fn failures_are_one_plain_line_and_never_carry_the_body() {
        let body = "{\"type\":\"error\",\"message\":\"quota exceeded for plan\"}";
        let f = plain_llm_failure(&delu_ai::LlmError::QuotaExceeded(body.into()), 0);
        assert_eq!(f.line, "plan limit used up");
        assert_eq!(f.action, FailureAction::ChangeModel);
        assert!(!f.line.contains('{') && !f.line.contains("quota exceeded for plan"));
        // A reset epoch inside the body becomes a plain date, never the body.
        let body = "{\"resets_at\":1766102400000,\"error\":\"quota\"}";
        let f = plain_llm_failure(&delu_ai::LlmError::QuotaExceeded(body.into()), 0);
        assert_eq!(f.line, "plan limit used up until 19 Dec");
        assert_eq!(f.display_line(), "Plan limit used up until 19 Dec");
    }

    #[test]
    fn each_failure_kind_names_the_helping_action() {
        use delu_ai::LlmError as E;
        let cases = [
            (E::Auth, FailureAction::ChangeModel),
            (
                E::ModelRefused { model: "m".into() },
                FailureAction::ChangeModel,
            ),
            (
                E::ProviderRefused { status: 403 },
                FailureAction::ChangeModel,
            ),
            (E::Network("dns failed".into()), FailureAction::TryAgain),
            (E::Unavailable { status: 503 }, FailureAction::TryAgain),
            (E::Truncated, FailureAction::TryAgain),
            (
                E::RateLimited {
                    retry_after_ms: Some(1_000),
                },
                FailureAction::TryAgain,
            ),
        ];
        for (e, action) in cases {
            let f = plain_llm_failure(&e, 0);
            assert_eq!(f.action, action, "{e:?}");
            assert!(!f.line.contains('{'), "{e:?} leaked a body: {}", f.line);
        }
    }
}
