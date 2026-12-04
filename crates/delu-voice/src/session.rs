//! The capture session: the state the recording popover, the card and the undo toast show.
//!
//! It is a plain state machine over a [`SpeechEngine`]: the host calls [`Session::pump`] when the
//! engine's wake-up fires (there is no polling), draws [`Session::phase`], and calls
//! [`Session::finish`] once the engine has ended. The words only ever come from the engine
//! (`EngineOutput`), so this layer cannot write the user's text.

use delu_embed::Embedder;
use delu_ports::{EndReason, SpeechEngine, SpeechError, SpeechEvent, SpeechOptions, SpeechSegment};

use crate::error::VoiceError;
use crate::file::{Filed, file_voice_note, take_back};
use crate::meaning::NoteText;
use crate::place::Spot;
use crate::route::{RouteContext, Suggestion, suggest};
use crate::transcript::{EngineOutput, Transcript};

/// Where a capture is.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Phase {
    /// Nothing is happening.
    Idle,
    /// The microphone is open.
    Listening,
    /// The microphone is closed and the words so far are kept ([`Session::pause`]).
    Paused,
    /// The engine is finishing its last stretch.
    Transcribing,
    /// The words are in and the routing card is up.
    Card,
    /// The note was filed; undo is available.
    Filed,
    /// Nothing was heard, or the engine failed; the text says why.
    Failed(String),
}

/// One capture, from the mic tap to the filed note.
#[derive(Debug)]
pub struct Session {
    phase: Phase,
    partial: String,
    level: f32,
    segments: Vec<SpeechSegment>,
    words_rev: u32,
    ended: Option<EndReason>,
    transcript: Option<Transcript>,
    suggestion: Option<Suggestion>,
    filed: Option<Filed>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// An idle session.
    ///
    /// ```
    /// use delu_voice::{Phase, Session};
    /// assert_eq!(*Session::new().phase(), Phase::Idle);
    /// ```
    pub fn new() -> Self {
        Self {
            phase: Phase::Idle,
            partial: String::new(),
            level: 0.0,
            segments: Vec::new(),
            words_rev: 0,
            ended: None,
            transcript: None,
            suggestion: None,
            filed: None,
        }
    }

    /// Where the capture is.
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The words heard so far in the current stretch (unsettled), for the live line.
    pub fn partial(&self) -> &str {
        &self.partial
    }

    /// The input level, 0 to 1.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Counts every change of the words on screen (a partial or a settled segment), so a host can
    /// redraw at once for words and at most 12 times a second for the level alone.
    pub fn words_revision(&self) -> u32 {
        self.words_rev
    }

    /// The settled words so far, joined (what the popover shows above the partial).
    pub fn settled_text(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The transcript, once the words are in.
    pub fn transcript(&self) -> Option<&Transcript> {
        self.transcript.as_ref()
    }

    /// The card's options, once routed.
    pub fn suggestion(&self) -> Option<&Suggestion> {
        self.suggestion.as_ref()
    }

    /// What filing changed, while undo is available.
    pub fn filed(&self) -> Option<&Filed> {
        self.filed.as_ref()
    }

    /// Opens the microphone.
    ///
    /// # Errors
    /// The engine's refusal; the phase becomes [`Phase::Failed`] too.
    pub fn begin(
        &mut self,
        engine: &mut dyn SpeechEngine,
        options: &SpeechOptions,
    ) -> Result<(), SpeechError> {
        *self = Self::new();
        match engine.start(options) {
            Ok(()) => {
                self.phase = Phase::Listening;
                Ok(())
            }
            Err(e) => {
                self.phase = Phase::Failed(e.to_string());
                Err(e)
            }
        }
    }

    /// Closes the microphone and keeps the words. Returns false when the engine cannot pause (the
    /// host hides Pause then) or the session is not listening.
    pub fn pause(&mut self, engine: &mut dyn SpeechEngine) -> bool {
        if self.phase == Phase::Listening && engine.pause() {
            self.phase = Phase::Paused;
            self.level = 0.0;
            true
        } else {
            false
        }
    }

    /// Opens the microphone again after [`Session::pause`]. The words stay as they were.
    ///
    /// # Errors
    /// The engine's refusal; the session stays paused.
    pub fn resume(&mut self, engine: &mut dyn SpeechEngine) -> Result<(), SpeechError> {
        if self.phase != Phase::Paused {
            return Ok(());
        }
        engine.resume()?;
        self.phase = Phase::Listening;
        Ok(())
    }

    /// Asks the engine to finish; the phase becomes [`Phase::Transcribing`] until it ends.
    pub fn stop(&mut self, engine: &mut dyn SpeechEngine) {
        if matches!(self.phase, Phase::Listening | Phase::Paused) {
            engine.stop();
            self.phase = Phase::Transcribing;
        }
    }

    /// Throws the capture away: nothing is kept.
    pub fn cancel(&mut self, engine: &mut dyn SpeechEngine) {
        engine.cancel();
        *self = Self::new();
    }

    /// Takes the engine's queued events. Returns true when something on screen changed.
    pub fn pump(&mut self, engine: &mut dyn SpeechEngine) -> bool {
        let events = engine.drain();
        let changed = !events.is_empty();
        for ev in events {
            match ev {
                SpeechEvent::Partial(p) => {
                    self.partial = p;
                    self.words_rev = self.words_rev.wrapping_add(1);
                }
                SpeechEvent::Segment(s) => {
                    self.partial.clear();
                    self.segments.push(s);
                    self.words_rev = self.words_rev.wrapping_add(1);
                }
                SpeechEvent::Level(l) => self.level = l.clamp(0.0, 1.0),
                SpeechEvent::Ended(r) => {
                    self.ended = Some(r);
                    self.level = 0.0;
                    if matches!(self.phase, Phase::Listening | Phase::Paused) {
                        self.phase = Phase::Transcribing;
                    }
                }
                SpeechEvent::Failed(e) => self.phase = Phase::Failed(e.to_string()),
                // Started changes nothing on screen; later event kinds are ignored until used.
                _ => {}
            }
        }
        changed
    }

    /// True once the engine has delivered every segment.
    pub fn has_ended(&self) -> bool {
        self.ended.is_some()
    }

    /// Builds the transcript from what the engine returned and routes it on the library.
    ///
    /// # Errors
    /// [`VoiceError::NoSpeech`] when no words came back; the phase becomes [`Phase::Failed`].
    pub fn finish(
        &mut self,
        engine: &dyn SpeechEngine,
        language: &str,
        notes: &[NoteText],
        ctx: &RouteContext,
        embedder: Option<&dyn Embedder>,
    ) -> Result<(), VoiceError> {
        let out = EngineOutput::new(engine.kind(), language, std::mem::take(&mut self.segments));
        match Transcript::from_engine(out) {
            Ok(t) => {
                self.suggestion = Some(suggest(&t, notes, ctx, embedder));
                self.transcript = Some(t);
                self.phase = Phase::Card;
                Ok(())
            }
            Err(e) => {
                self.phase = Phase::Failed(e.to_string());
                Err(e)
            }
        }
    }

    /// Replaces the routing with one that a model's answer was folded into ([`crate::ask_route`]).
    /// Only the ranking changes; the words never do.
    pub fn set_suggestion(&mut self, s: Suggestion) {
        if self.phase == Phase::Card {
            self.suggestion = Some(s);
        }
    }

    /// Takes the fillers (um, uh, er) out of the transcript, when the person turned that on (spec
    /// §6.3). The engine's original is kept in the transcript for "Show what I said".
    pub fn remove_fillers(&mut self) {
        if let Some(t) = self.transcript.take() {
            self.transcript = Some(t.without_fillers());
        }
    }

    /// Opens the card for a saved voice note (the Unfiled list): the words are already a
    /// transcript, so only the routing runs.
    pub fn adopt(
        &mut self,
        t: Transcript,
        notes: &[NoteText],
        ctx: &RouteContext,
        embedder: Option<&dyn Embedder>,
    ) {
        *self = Self::new();
        self.suggestion = Some(suggest(&t, notes, ctx, embedder));
        self.transcript = Some(t);
        self.phase = Phase::Card;
    }

    /// Files the transcript into `src` at `spot`; the new text is in [`Session::filed`].
    ///
    /// # Errors
    /// Anything [`file_voice_note`] refuses.
    pub fn file(&mut self, src: &str, spot: Spot) -> Result<&Filed, VoiceError> {
        let t = self.transcript.as_ref().ok_or(VoiceError::NoSpeech)?;
        let filed = file_voice_note(src, t, spot)?;
        self.phase = Phase::Filed;
        Ok(self.filed.insert(filed))
    }

    /// Takes the filed words back out of `current`; the card comes back.
    ///
    /// # Errors
    /// [`VoiceError::ChangedSince`] when the inserted words were edited.
    pub fn undo(&mut self, current: &str) -> Result<String, VoiceError> {
        let filed = self.filed.as_ref().ok_or(VoiceError::StaleSpot)?;
        let text = take_back(current, filed)?;
        self.filed = None;
        self.phase = Phase::Card;
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meaning::NoteKey;
    use delu_ports::MockSpeechEngine;

    fn note() -> NoteText {
        NoteText {
            key: NoteKey::new("Housing/Rent control.md"),
            title: "Rent control".into(),
            aliases: Vec::new(),
            tags: Vec::new(),
            folder: "Housing".into(),
            modified_ms: 0,
            is_journal: false,
            body: "# Rent control\n\nRent caps cut the supply of new housing.\n".into(),
        }
    }

    fn run(engine: &mut MockSpeechEngine, s: &mut Session) {
        s.begin(engine, &SpeechOptions::default()).expect("starts");
        engine.advance(60_000);
        s.pump(engine);
        s.stop(engine);
        engine.advance(1);
        s.pump(engine);
    }

    #[test]
    fn a_capture_goes_from_listening_to_card_to_filed_and_back() {
        let mut engine =
            MockSpeechEngine::speaking("rent caps also cut the supply of new homes", 3);
        let mut s = Session::new();
        run(&mut engine, &mut s);
        assert!(s.has_ended());
        let notes = [note()];
        s.finish(&engine, "en", &notes, &RouteContext::default(), None)
            .expect("words");
        assert_eq!(*s.phase(), Phase::Card);
        let said = s.transcript().expect("t").text().to_owned();
        assert!(said.contains("rent caps"));
        let src = notes[0].body.clone();
        let spot =
            crate::place::choose_spots(&src, &crate::place::KeywordRelevance::new(&said), false)
                .into_iter()
                .next()
                .expect("a spot")
                .spot;
        let filed = s.file(&src, spot).expect("filed").clone();
        assert!(filed.text.contains(&said));
        assert_eq!(*s.phase(), Phase::Filed);
        assert_eq!(s.undo(&filed.text).expect("undone"), src);
        assert_eq!(*s.phase(), Phase::Card);
    }

    #[test]
    fn pause_keeps_the_words_and_stop_works_from_paused() {
        let mut engine = MockSpeechEngine::speaking("rent caps hurt supply. soil needs compost", 2);
        let mut s = Session::new();
        s.begin(&mut engine, &SpeechOptions::default())
            .expect("starts");
        engine.advance(2_000);
        s.pump(&mut engine);
        assert!(s.pause(&mut engine));
        assert_eq!(*s.phase(), Phase::Paused);
        assert!(!s.pause(&mut engine), "already paused");
        engine.advance(5_000);
        s.pump(&mut engine);
        s.resume(&mut engine).expect("resumes");
        assert_eq!(*s.phase(), Phase::Listening);
        engine.advance(10_000);
        s.pump(&mut engine);
        assert!(s.pause(&mut engine));
        s.stop(&mut engine);
        assert_eq!(*s.phase(), Phase::Transcribing);
        s.pump(&mut engine);
        s.finish(&engine, "en", &[note()], &RouteContext::default(), None)
            .expect("words");
        let said = s.transcript().expect("t").text().to_owned();
        assert!(
            said.contains("rent caps") && said.contains("soil needs compost"),
            "{said}"
        );
        assert!(s.words_revision() > 0);
    }

    #[test]
    fn silence_fails_with_a_reason_and_files_nothing() {
        let mut engine = MockSpeechEngine::scripted(Vec::new());
        let mut s = Session::new();
        run(&mut engine, &mut s);
        let r = s.finish(&engine, "en", &[], &RouteContext::default(), None);
        assert_eq!(r, Err(VoiceError::NoSpeech));
        assert!(matches!(s.phase(), Phase::Failed(_)));
        assert!(s.file("x\n", Spot::EndOfNote).is_err());
    }

    #[test]
    fn cancel_keeps_nothing() {
        let mut engine = MockSpeechEngine::speaking("hello there", 2);
        let mut s = Session::new();
        s.begin(&mut engine, &SpeechOptions::default())
            .expect("starts");
        engine.advance(2_000);
        s.pump(&mut engine);
        s.cancel(&mut engine);
        assert_eq!(*s.phase(), Phase::Idle);
        assert!(s.transcript().is_none() && s.settled_text().is_empty());
    }
}
