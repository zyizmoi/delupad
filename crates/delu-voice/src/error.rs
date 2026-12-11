//! The crate's error type.

use thiserror::Error;

/// Why a voice operation failed. Library code returns this instead of panicking.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum VoiceError {
    /// The engine heard no words.
    #[error("no speech was heard")]
    NoSpeech,
    /// A title was refused, with the reason.
    #[error("that title cannot be used: {0}")]
    BadTitle(&'static str),
    /// The title is a device name Windows refuses (`CON`, `NUL`, `COM1`…), with any extension.
    #[error("that title is a reserved name on Windows")]
    ReservedTitle,
    /// An id was empty or held characters a file name cannot.
    #[error("not a valid voice note id")]
    BadId,
    /// The note's text is not the text the spot was found in.
    #[error("the note changed; pick the spot again")]
    StaleSpot,
    /// The inserted text was edited since, so it cannot be taken back automatically.
    #[error("you've changed this since, so delete it by hand")]
    ChangedSince,
    /// A Markdown splice failed.
    #[error("could not edit the note: {0}")]
    Markdown(String),
    /// A cloud speech request field that would corrupt the multipart body (`"language"` or
    /// `"boundary"`).
    #[error("bad speech request field: {0}")]
    BadSttRequest(&'static str),
    /// A title that Delu proposed was about to be used without the user's tap.
    #[error("a suggested title needs the user's tap")]
    TitleNotAdopted,
}

impl From<delu_md::MdError> for VoiceError {
    fn from(e: delu_md::MdError) -> Self {
        Self::Markdown(e.to_string())
    }
}
