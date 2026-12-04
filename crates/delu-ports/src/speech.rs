// Reason: nearly every public fn is a cheap getter or constructor; `#[must_use]` on each is noise.
#![allow(clippy::must_use_candidate)]
//! The speech port: how a speech-to-text engine talks to the app.
//!
//! An engine is an input method, like a keyboard (voice-capture spec §6.3): it turns the user's
//! voice into the user's words and decides nothing. Every platform brings its own: the browser's
//! Web Speech API, Apple's speech frameworks, Android's recognizer. The app only sees this trait
//! and [`SpeechEvent`]s, so a native or Android engine slots in beside the web one.
//!
//! The engine is event driven. It never polls: the host gives it a wake-up callback with
//! [`SpeechEngine::set_wake`], the engine calls it when it has queued events, and the host then
//! drains them. At rest (no session) an engine holds no audio session and runs nothing.
//!
//! ```
//! use delu_ports::{MockSpeechEngine, SpeechEngine, SpeechEvent, SpeechOptions};
//!
//! let mut e = MockSpeechEngine::speaking("Parking minimums are a land tax.", 4);
//! e.start(&SpeechOptions::default())?;
//! e.advance(60_000);
//! e.stop();
//! let events = e.drain();
//! assert!(events.iter().any(|ev| matches!(ev, SpeechEvent::Segment(_))));
//! # Ok::<(), delu_ports::SpeechError>(())
//! ```

use std::ops::Range;
use std::sync::Arc;

use thiserror::Error;

/// Which engine produced a transcript. Only for display, the sidecar and the data-flow lines of
/// the UI ("on this device", "→ openai").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SpeechEngineKind {
    /// Apple `SpeechAnalyzer` (macOS 26 and later), on the device.
    AppleAnalyzer,
    /// Apple `SFSpeechRecognizer` with on-device recognition required.
    AppleLegacy,
    /// Android's on-device recognizer.
    AndroidOnDevice,
    /// Android's default recognizer, which may stream audio to its maker (needs consent).
    AndroidSystem,
    /// The browser's Web Speech API with `processLocally`: audio stays on this computer.
    WebLocal,
    /// The browser's own cloud recognition (Chrome sends audio to Google). Needs consent.
    WebBrowserCloud,
    /// The scripted test and fixture engine.
    Mock,
}

impl SpeechEngineKind {
    /// A stable lower-case id for the sidecar and the log.
    pub fn id(self) -> &'static str {
        match self {
            Self::AppleAnalyzer => "apple_analyzer",
            Self::AppleLegacy => "apple_legacy",
            Self::AndroidOnDevice => "android_on_device",
            Self::AndroidSystem => "android_system",
            Self::WebLocal => "web_local",
            Self::WebBrowserCloud => "web_browser_cloud",
            Self::Mock => "mock",
        }
    }

    /// Reads an id written by [`SpeechEngineKind::id`].
    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::AppleAnalyzer,
            Self::AppleLegacy,
            Self::AndroidOnDevice,
            Self::AndroidSystem,
            Self::WebLocal,
            Self::WebBrowserCloud,
            Self::Mock,
        ]
        .into_iter()
        .find(|k| k.id() == id)
    }

    /// True when the audio leaves this device.
    pub fn is_cloud(self) -> bool {
        matches!(self, Self::AndroidSystem | Self::WebBrowserCloud)
    }

    /// Who receives the audio, for the consent sheet and the mono data-flow line. `None` when it
    /// stays on the device.
    pub fn recipient(self) -> Option<&'static str> {
        match self {
            Self::WebBrowserCloud => Some("your browser's speech service"),
            Self::AndroidSystem => Some("your phone maker's speech service"),
            _ => None,
        }
    }
}

/// Why an engine cannot listen right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unavailable {
    /// No microphone, or it is disabled.
    NoMicrophone,
    /// The user (or the browser) denied the microphone.
    Blocked,
    /// Another app has the microphone.
    InUse,
    /// This device has no speech engine the app may use without consent or a download.
    NoEngine,
}

/// Whether an engine can start, and what it needs first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Availability {
    /// Ready: on-device recognition is available.
    Ready,
    /// The local speech pack must be downloaded first (by the OS or the browser).
    NeedsPack,
    /// Only the cloud engine exists here; the user must consent before it runs.
    NeedsConsent(SpeechEngineKind),
    /// Cannot start.
    Unavailable(Unavailable),
}

/// What to start a session with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechOptions {
    /// A BCP 47 tag such as `en-GB`.
    pub language: String,
    /// Stop on its own after this many milliseconds of audio (the spec's 10 minute cap).
    pub max_ms: u32,
    /// Stop when no speech was heard in this many milliseconds from the start (8 s in the spec).
    pub no_speech_ms: u32,
}

impl Default for SpeechOptions {
    fn default() -> Self {
        Self {
            language: "en-GB".to_owned(),
            max_ms: 600_000,
            no_speech_ms: 8_000,
        }
    }
}

/// One settled stretch of speech, as the engine returned it (spec §6.5).
#[derive(Clone, Debug, PartialEq)]
pub struct SpeechSegment {
    /// The words exactly as the engine returned them.
    pub text: String,
    /// Start inside the voice note, in milliseconds.
    pub start_ms: u32,
    /// End inside the voice note, in milliseconds.
    pub end_ms: u32,
    /// Silence before this segment.
    pub pause_before_ms: u32,
    /// Byte ranges of `text` the engine was unsure of (confidence below 0.5).
    pub low_confidence: Vec<Range<usize>>,
}

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndReason {
    /// The user stopped it.
    Stopped,
    /// The length cap was reached.
    MaxLength,
    /// No speech in the first seconds.
    NoSpeech,
    /// The tab was hidden or the system took the microphone; what was heard is kept.
    Interrupted,
}

/// Why an engine failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum SpeechError {
    /// The engine cannot listen; see [`Unavailable`].
    #[error("speech is not available: {0:?}")]
    Unavailable(Unavailable),
    /// The engine reported a failure.
    #[error("the speech engine failed: {0}")]
    Engine(String),
    /// A session is already running.
    #[error("already listening")]
    Busy,
}

/// Something an engine reports, in order.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SpeechEvent {
    /// The microphone is open and the engine is ready ("Listening").
    Started,
    /// The words heard so far in the current stretch; not settled, may change.
    Partial(String),
    /// A settled stretch of speech.
    Segment(SpeechSegment),
    /// The input level, 0 to 1. Sent at most 12 times a second, and only above the floor.
    Level(f32),
    /// The session is over; every segment has been delivered.
    Ended(EndReason),
    /// The engine failed.
    Failed(SpeechError),
}

/// The callback an engine calls when it has queued events. Called from any thread.
pub type SpeechWake = Arc<dyn Fn() + Send + Sync>;

/// A speech-to-text engine.
pub trait SpeechEngine {
    /// Which engine this is.
    fn kind(&self) -> SpeechEngineKind;
    /// Whether it can start now.
    fn availability(&self) -> Availability;
    /// Gives the engine a wake-up callback. It is called when events are queued, so the host
    /// never polls.
    fn set_wake(&mut self, wake: SpeechWake);
    /// Opens the microphone and starts a session.
    ///
    /// # Errors
    /// [`SpeechError::Unavailable`] or [`SpeechError::Busy`].
    fn start(&mut self, options: &SpeechOptions) -> Result<(), SpeechError>;
    /// Stops listening. The engine finishes its last stretch, queues the final segments, then
    /// [`SpeechEvent::Ended`].
    fn stop(&mut self);
    /// Stops at once and keeps nothing.
    fn cancel(&mut self);
    /// True when [`pause`](Self::pause) and [`resume`](Self::resume) keep the words so far. An
    /// engine that cannot do that says so, and the host hides Pause (voice-capture §5.3).
    fn can_pause(&self) -> bool {
        false
    }
    /// Closes the microphone but keeps the session and the words heard so far. Returns false when
    /// the engine cannot pause.
    fn pause(&mut self) -> bool {
        false
    }
    /// Opens the microphone again in the same session, after [`pause`](Self::pause).
    ///
    /// # Errors
    /// [`SpeechError::Unavailable`] when the engine cannot pause or resume.
    fn resume(&mut self) -> Result<(), SpeechError> {
        Err(SpeechError::Unavailable(Unavailable::NoEngine))
    }
    /// Takes the queued events, oldest first.
    fn drain(&mut self) -> Vec<SpeechEvent>;
}

mod mock;
pub use mock::MockSpeechEngine;
