//! The voice note's record in the library: `.delu/voice/notes/<id>.json` (voice-capture §12.2).
//!
//! Written once when the text exists, so nothing is lost from then on; rewritten only on the
//! user's edit. Delu's title proposal lives here, as a suggestion with the model that wrote it.

use serde::{Deserialize, Serialize};

use crate::error::VoiceError;
use crate::transcript::Transcript;

/// The folder of voice records, relative to the library root.
pub const VOICE_DIR: &str = ".delu/voice";

/// A voice note's id: a ULID or any short, file-safe token.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VoiceNoteId(String);

impl VoiceNoteId {
    /// An id from the injected id source.
    ///
    /// # Errors
    /// [`VoiceError::BadId`] when it is empty, long, or holds anything but letters, digits, `-` and `_`.
    pub fn new(id: &str) -> Result<Self, VoiceError> {
        let ok = !id.is_empty()
            && id.len() <= 40
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok {
            Ok(Self(id.to_owned()))
        } else {
            Err(VoiceError::BadId)
        }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The record's path: `.delu/voice/notes/<id>.json`.
    pub fn record_path(&self) -> String {
        format!("{VOICE_DIR}/notes/{}.json", self.0)
    }
}

/// The log's path.
pub const LOG_PATH: &str = ".delu/voice/log.jsonl";

/// Delu's proposed title, as stored: a suggestion, never the note's title until taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredProposal {
    /// The proposed words.
    pub text: String,
    /// The model that wrote them.
    pub model: String,
}

/// The saved voice note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRecord {
    /// Its id.
    pub id: VoiceNoteId,
    /// When it was captured, milliseconds since the epoch.
    pub created_ms: i64,
    /// The words.
    pub transcript: Transcript,
    /// Delu's title proposal, once asked (one per voice note, so the card never asks twice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_proposal: Option<StoredProposal>,
    /// True once a proposal was asked for and nothing passed the checks.
    #[serde(default)]
    pub title_asked: bool,
}

impl VoiceRecord {
    /// A record for a fresh voice note.
    pub fn new(id: VoiceNoteId, created_ms: i64, transcript: Transcript) -> Self {
        Self {
            id,
            created_ms,
            transcript,
            title_proposal: None,
            title_asked: false,
        }
    }

    /// The JSON to write.
    ///
    /// # Errors
    /// Never in practice; kept as a `Result` so a host does not unwrap.
    pub fn to_json(&self) -> Result<String, VoiceError> {
        serde_json::to_string(self).map_err(|e| VoiceError::Markdown(e.to_string()))
    }

    /// Reads a record.
    ///
    /// # Errors
    /// [`VoiceError::Markdown`] when the text is not a record.
    pub fn from_json(text: &str) -> Result<Self, VoiceError> {
        serde_json::from_str(text).map_err(|e| VoiceError::Markdown(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_file_safe() {
        assert!(VoiceNoteId::new("01JH-abc_9").is_ok());
        for bad in ["", "a/b", "..", "a b", &"x".repeat(41)] {
            assert_eq!(VoiceNoteId::new(bad), Err(VoiceError::BadId));
        }
        assert_eq!(
            VoiceNoteId::new("v1").unwrap().record_path(),
            ".delu/voice/notes/v1.json"
        );
    }
}
