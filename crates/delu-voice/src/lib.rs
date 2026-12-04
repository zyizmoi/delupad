#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap getter or constructor; `#[must_use]` on each is noise.
#![allow(clippy::must_use_candidate, clippy::module_name_repetitions)]
// Reason: scores and counts are small; the casts between them cannot lose anything that matters.
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(test, allow(clippy::assert_is_empty, clippy::single_range_in_vec_init))]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
//! Voice capture: the user speaks, the app writes down what they said, and Delu helps choose where
//! it goes. Specified in `docs/spec/specs/voice-capture.md`.
//!
//! The rules the crate holds in its types (§13.4):
//!
//! * A [`Transcript`] comes only from a speech engine's [`EngineOutput`], a fixed filler removal,
//!   or the user's own edit. No function takes text from a model.
//! * [`file_voice_note`] takes a [`Transcript`] and a [`Spot`]: indexes and enums chosen by the app.
//!   Every byte of the note outside the inserted range is unchanged, and [`take_back`] restores the
//!   original bytes exactly.
//! * The only model string on a voice path is a title proposal. A [`delu_ai::TitleAnswer`] becomes a
//!   [`TitleProposal`] only through [`TitleProposal::check`], and a proposal becomes a [`Title`] only
//!   through [`Title::adopt`], called from the *Use it* action.
//!
//! The crate reads no clock, file, thread or random source: time and ids are inputs, so it builds
//! for `wasm32-unknown-unknown`.
//!
//! ```
//! use delu_ports::{MockSpeechEngine, SpeechEngine, SpeechEngineKind, SpeechEvent, SpeechOptions, SpeechSegment};
//! use delu_voice::{EngineOutput, Spot, Transcript, file_voice_note};
//!
//! let mut engine = MockSpeechEngine::speaking("Rent caps hurt supply.", 4);
//! engine.start(&SpeechOptions::default())?;
//! engine.advance(5_000);
//! engine.stop();
//! let segments: Vec<SpeechSegment> = engine.drain().into_iter().filter_map(|e| match e {
//!     SpeechEvent::Segment(s) => Some(s),
//!     _ => None,
//! }).collect();
//! let t = Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en-GB", segments))?;
//! let filed = file_voice_note("# Rent\n\nFirst.\n", &t, Spot::EndOfNote)?;
//! assert!(filed.text.ends_with("Rent caps hurt supply.\n"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod ask;
mod cloud;
mod error;
mod file;
mod log;
mod meaning;
mod place;
mod record;
mod route;
mod session;
mod title;
mod transcript;
mod words;

pub use ask::{TitleMiss, ask_route, ask_title};
pub use cloud::{SttModel, SttRequest};
pub use error::VoiceError;
pub use file::{
    Filed, QUOTE_CHARS, file_voice_note, hash_bytes, new_note_text, take_back, voice_markdown,
};
pub use log::{Actor, LogState, LoggedOption, Status, VoiceEvent};
pub use meaning::{Hit, NoteKey, NoteText, Passage, rank, title_mention};
pub use place::{EmbedRelevance, KeywordRelevance, Relevance, Spot, SpotChoice, choose_spots};
pub use record::{LOG_PATH, StoredProposal, VOICE_DIR, VoiceNoteId, VoiceRecord};
pub use route::{
    Band, RouteContext, ScoredOption, Signals, Suggestion, Target, WEIGHTS, choice_question,
    mock_answer, suggest, suggest_weighted, tags_of, with_model,
};
pub use session::{Phase, Session};
pub use title::{
    LocalMinute, MAX_TITLE_CHARS, Rejection, Title, TitleIndex, TitleProposal, TitleSource,
};
pub use transcript::{EngineId, EngineOutput, FILLERS, Segment, Transcript};

/// The first [`QUOTE_CHARS`] characters of the words, on one line.
pub(crate) fn words_quote(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(QUOTE_CHARS)
        .collect()
}
