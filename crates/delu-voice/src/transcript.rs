//! The transcript: the user's words, as the speech engine returned them (voice-capture §6.3).
//!
//! A [`Transcript`] can be built only from a speech engine's result ([`Transcript::from_engine`]),
//! a fixed-list filler removal ([`Transcript::without_fillers`]) or the user's own edit
//! ([`Transcript::with_user_edit`]). No function here takes text from a model.

use std::ops::Range;

use delu_ports::{SpeechEngineKind, SpeechSegment};
use serde::{Deserialize, Serialize};

use crate::error::VoiceError;

/// Which engine produced a transcript.
pub type EngineId = SpeechEngineKind;

/// A pause this long, in a voice note longer than [`PARAGRAPH_MIN_WORDS`], starts a new paragraph.
pub const PARAGRAPH_PAUSE_MS: u32 = 2_500;
/// Voice notes with fewer words than this are one paragraph.
pub const PARAGRAPH_MIN_WORDS: usize = 80;
/// The fixed filler list of §6.3. Nothing else is ever removed.
pub const FILLERS: [&str; 6] = ["um", "uh", "er", "erm", "hmm", "mm"];

/// One settled stretch of speech with its timing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    /// The words as the engine returned them.
    pub text: String,
    /// Start in the voice note, in milliseconds.
    pub start_ms: u32,
    /// End in the voice note, in milliseconds.
    pub end_ms: u32,
    /// Silence before this segment.
    pub pause_before_ms: u32,
}

/// What a speech engine returned for one voice note. Built by the engine adapters only.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineOutput {
    engine: EngineId,
    language: String,
    segments: Vec<SpeechSegment>,
}

impl EngineOutput {
    /// The settled segments of one session. Call this from an engine adapter only.
    pub fn new(engine: EngineId, language: &str, segments: Vec<SpeechSegment>) -> Self {
        Self {
            engine,
            language: language.to_owned(),
            segments,
        }
    }
}

/// The user's words for one voice note.
///
/// ```
/// use delu_ports::{SpeechEngineKind, SpeechSegment};
/// use delu_voice::{EngineOutput, Transcript};
/// let seg = |t: &str, s, e| SpeechSegment { text: t.into(), start_ms: s, end_ms: e, pause_before_ms: 0, low_confidence: vec![] };
/// let out = EngineOutput::new(SpeechEngineKind::Mock, "en-GB", vec![seg("Rent caps hurt.", 0, 900), seg("Soil needs compost.", 1_800, 3_000)]);
/// let t = Transcript::from_engine(out)?;
/// assert_eq!(t.text(), "Rent caps hurt. Soil needs compost.");
/// assert_eq!(t.with_user_edit("Rent caps hurt supply.").text(), "Rent caps hurt supply.");
/// # Ok::<(), delu_voice::VoiceError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    text: String,
    /// What the engine said, kept when the text was changed (§6.3).
    original: Option<String>,
    engine: EngineTag,
    language: String,
    duration_ms: u32,
    /// Byte ranges of `text` the engine was unsure of. Shown in the card only.
    low_confidence: Vec<Range<usize>>,
    segments: Vec<Segment>,
}

// serde for the engine id goes through its stable string.
mod engine_id {
    use delu_ports::SpeechEngineKind;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct EngineTag(pub SpeechEngineKind);

    impl Serialize for EngineTag {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_str(self.0.id())
        }
    }

    impl<'de> Deserialize<'de> for EngineTag {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            let id = String::deserialize(d)?;
            SpeechEngineKind::from_id(&id)
                .map(EngineTag)
                .ok_or_else(|| serde::de::Error::custom("unknown engine"))
        }
    }
}
use engine_id::EngineTag;

impl Transcript {
    /// Builds the transcript of a finished session: segments joined with a space, with a blank
    /// line where a long voice note paused for 2.5 s or more.
    ///
    /// # Errors
    /// [`VoiceError::NoSpeech`] when the engine returned no words.
    pub fn from_engine(out: EngineOutput) -> Result<Self, VoiceError> {
        let words: usize = out
            .segments
            .iter()
            .map(|s| s.text.split_whitespace().count())
            .sum();
        if words == 0 {
            return Err(VoiceError::NoSpeech);
        }
        let long = words > PARAGRAPH_MIN_WORDS;
        let mut text = String::new();
        let mut low = Vec::new();
        let mut segments = Vec::new();
        let mut duration = 0;
        for seg in &out.segments {
            let t = seg.text.trim();
            if t.is_empty() {
                continue;
            }
            if !text.is_empty() {
                text.push_str(if long && seg.pause_before_ms >= PARAGRAPH_PAUSE_MS {
                    "\n\n"
                } else {
                    " "
                });
            }
            let lead = seg.text.len() - seg.text.trim_start().len();
            let base = text.len();
            for r in &seg.low_confidence {
                let (a, b) = (r.start.saturating_sub(lead), r.end.saturating_sub(lead));
                if a < b && b <= t.len() {
                    low.push(base + a..base + b);
                }
            }
            text.push_str(t);
            duration = duration.max(seg.end_ms);
            segments.push(Segment {
                text: t.to_owned(),
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                pause_before_ms: seg.pause_before_ms,
            });
        }
        Ok(Self {
            text,
            original: None,
            engine: EngineTag(out.engine),
            language: out.language,
            duration_ms: duration,
            low_confidence: low,
            segments,
        })
    }

    /// The words, with a blank line between paragraphs.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The paragraphs, split at blank lines.
    pub fn paragraphs(&self) -> impl Iterator<Item = &str> {
        self.text
            .split("\n\n")
            .map(str::trim)
            .filter(|p| !p.is_empty())
    }

    /// What the engine originally said, when the text was changed since.
    pub fn original(&self) -> Option<&str> {
        self.original.as_deref()
    }

    /// The engine that produced the words.
    pub fn engine(&self) -> EngineId {
        self.engine.0
    }

    /// The language tag the engine reported.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// True when the engine reported English, or nothing.
    pub fn is_english(&self) -> bool {
        self.language.is_empty() || self.language.to_ascii_lowercase().starts_with("en")
    }

    /// Length of the voice note in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        self.duration_ms
    }

    /// The segments, with their pauses (for splitting and display).
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Byte ranges of [`Transcript::text`] the engine was unsure of.
    pub fn low_confidence(&self) -> &[Range<usize>] {
        &self.low_confidence
    }

    /// Words in the text.
    pub fn word_count(&self) -> usize {
        self.text.split_whitespace().count()
    }

    /// The user's own edit. Only the UI calls this. The engine's words are kept for "Show what I
    /// said"; low-confidence marks go, since the user has now read the text.
    #[must_use]
    pub fn with_user_edit(&self, text: &str) -> Self {
        let mut next = self.clone();
        next.original = Some(self.original.clone().unwrap_or_else(|| self.text.clone()));
        text.trim().clone_into(&mut next.text);
        next.low_confidence.clear();
        if next.original.as_deref() == Some(next.text.as_str()) {
            next.original = None;
        }
        next
    }

    /// Removes standalone fillers from the fixed list ([`FILLERS`]) and nothing else. Off unless the
    /// user turned it on (§6.3).
    #[must_use]
    pub fn without_fillers(&self) -> Self {
        let cleaned: Vec<String> = self.text.split("\n\n").map(strip_fillers).collect();
        let text = cleaned.join("\n\n");
        if text == self.text {
            return self.clone();
        }
        let mut next = self.clone();
        next.original = Some(self.original.clone().unwrap_or_else(|| self.text.clone()));
        next.text = text;
        next.low_confidence.clear();
        next
    }
}

fn strip_fillers(paragraph: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for tok in paragraph.split_whitespace() {
        let core = tok.trim_end_matches([',', '.', '!', '?', ';', ':']);
        let tail = &tok[core.len()..];
        if FILLERS.iter().any(|f| core.eq_ignore_ascii_case(f)) {
            // A sentence end carried by the filler moves to the word before it.
            if let (Some(prev), Some(end)) = (
                kept.last_mut(),
                tail.chars().find(|c| matches!(c, '.' | '!' | '?')),
            ) && !prev.ends_with(['.', '!', '?'])
            {
                prev.push(end);
            }
            continue;
        }
        kept.push(tok.to_owned());
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use delu_ports::SpeechSegment;

    use super::*;

    fn seg(t: &str, pause: u32) -> SpeechSegment {
        SpeechSegment {
            text: t.into(),
            start_ms: 0,
            end_ms: 1_000,
            pause_before_ms: pause,
            low_confidence: vec![],
        }
    }

    fn tr(segs: Vec<SpeechSegment>) -> Transcript {
        Transcript::from_engine(EngineOutput::new(EngineId::Mock, "en-GB", segs)).unwrap()
    }

    #[test]
    fn no_words_is_no_speech() {
        let out = EngineOutput::new(EngineId::Mock, "en", vec![seg("  ", 0)]);
        assert_eq!(Transcript::from_engine(out), Err(VoiceError::NoSpeech));
    }

    #[test]
    fn a_short_note_is_one_paragraph_even_after_a_long_pause() {
        let t = tr(vec![seg("One.", 0), seg("Two.", 3_000)]);
        assert_eq!(t.text(), "One. Two.");
    }

    #[test]
    fn a_long_note_breaks_paragraphs_at_long_pauses() {
        let long = "word ".repeat(90);
        let t = tr(vec![seg(&long, 0), seg("Then something else.", 2_600)]);
        assert_eq!(t.paragraphs().count(), 2);
    }

    #[test]
    fn user_edit_keeps_the_engines_words_and_returns_to_them() {
        let t = tr(vec![seg("Rent caps hurt.", 0)]);
        let e = t.with_user_edit("Rent caps hurt supply.");
        assert_eq!(e.original(), Some("Rent caps hurt."));
        assert_eq!(e.with_user_edit("Rent caps hurt.").original(), None);
    }

    #[test]
    fn only_listed_standalone_fillers_go() {
        let t = tr(vec![seg(
            "So um I think, uh, parking is like a tax. Hmm. Umbrella stays.",
            0,
        )]);
        let c = t.without_fillers();
        assert_eq!(
            c.text(),
            "So I think, parking is like a tax. Umbrella stays."
        );
        assert_eq!(c.original(), Some(t.text()));
        // Property: every removed word is a filler.
        let kept: Vec<&str> = c.text().split_whitespace().collect();
        let mut it = kept.iter();
        let mut next = it.next();
        for w in t.text().split_whitespace() {
            if next
                .is_some_and(|k| k.trim_end_matches(['.', ',']) == w.trim_end_matches(['.', ',']))
            {
                next = it.next();
            } else {
                assert!(
                    FILLERS.iter().any(|f| w
                        .trim_end_matches(['.', ',', '!', '?'])
                        .eq_ignore_ascii_case(f)),
                    "{w}"
                );
            }
        }
    }

    #[test]
    fn low_confidence_ranges_follow_the_text() {
        let mut s = seg("Rent caps hurt.", 0);
        s.low_confidence = vec![5..9];
        let t = tr(vec![seg("First.", 0), s]);
        assert_eq!(&t.text()[t.low_confidence()[0].clone()], "caps");
    }

    #[test]
    fn round_trips_through_json() {
        let t = tr(vec![seg("Rent caps hurt.", 0)]);
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Transcript>(&j).unwrap(), t);
    }
}
