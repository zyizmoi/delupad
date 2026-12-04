//! Voice capture in the app (docs/spec/specs/voice-capture.md): the mic, the listening popover, the
//! routing card, filing with undo, the Unfiled list and Settings › Voice.
//!
//! The rules live in the `delu-voice` crate (session, routing, placement, the verbatim splice).
//! This module is the app's side: the speech engine for this platform, the tasks that carry the
//! engine's events to the window, and the windows themselves. At rest it holds no engine events,
//! no task and no timer (spec §2.7): everything below is created by Speak and dropped when the
//! voice surface closes.

use std::cell::Cell;
use std::rc::Rc;

use delu_ports::{Availability, SpeechEngine, SpeechOptions, Unavailable};
use delu_voice::{NoteText, Phase, Session, SpotChoice, VoiceNoteId};
use gpui::{Bounds, Pixels, Task};
use web_time::Instant;

mod fixture;
mod flow;
mod page;
pub(crate) mod prefs;
mod store;
mod ui;
#[cfg(target_family = "wasm")]
mod web_engine;

gpui::actions!(
    voice,
    [
        /// ⌘⇧M / Ctrl+Shift+M: start or stop a voice note.
        Speak,
        /// Esc in the voice card: Later (listening: cancel, nothing kept).
        Dismiss,
    ]
);

/// The key bindings of voice capture.
pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([gpui::KeyBinding::new("cmd-shift-m", Speak, None)]);
}

/// What the voice surface shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    /// Nothing: no voice surface is open.
    Closed,
    /// The cloud engine is the only one here: who receives the audio, and the choice.
    Consent,
    /// The microphone is open.
    Listening,
    /// The engine is finishing its last stretch.
    Transcribing,
    /// "Where should this go?"
    Card,
    /// One sentence about why nothing was captured.
    Failed(String),
    /// The Unfiled list.
    Unfiled,
}

/// The routing card's own state: what the person has picked so far.
#[derive(Default)]
pub(crate) struct Card {
    /// The option taken, an index into the suggestion's options. `None` in the Unsure band until
    /// the person picks (spec §7.4: nothing is preselected).
    pub(crate) selected: Option<usize>,
    /// The spots for the selected note, best first (at most three).
    pub(crate) spots: Vec<SpotChoice>,
    /// Which of `spots` is taken.
    pub(crate) spot: usize,
    /// The picker is open.
    pub(crate) picker: bool,
    /// The new note's title: the first words, or the one the person took.
    pub(crate) title: String,
    /// The note's text for the preview (blocks before and after the spot).
    pub(crate) around: (String, String),
}

/// One undo: what filing changed, kept for the toast's window.
pub(crate) struct Undo {
    /// The note's entry id.
    pub(crate) id: String,
}

/// Everything voice capture holds. Empty at rest.
pub(crate) struct Voice {
    pub(crate) engine: Option<Box<dyn SpeechEngine>>,
    pub(crate) session: Session,
    pub(crate) surface: Surface,
    /// Where the top bar's mic button is, so the popover hangs from it.
    pub(crate) mic: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The popover holds the keyboard while it is open (Zed's pattern: `design::focus::Scope`).
    pub(crate) scope: Option<crate::design::focus::Scope>,
    /// The tasks that carry the engine's events and the clock; dropped when the session ends.
    pub(crate) tasks: Vec<Task<()>>,
    /// The mic button went down and began listening at this moment (push to talk).
    pub(crate) hold: Option<Instant>,
    /// When listening started, for "0:42" and the length cap.
    pub(crate) since: Option<Instant>,
    /// When the face got into its current state (the Listening pose opens once).
    pub(crate) entered: Option<Instant>,
    /// Presses so far, for the fixture's cycle.
    pub(crate) presses: usize,
    pub(crate) card: Card,
    /// The library as the card routes it. Held only while the card is up.
    pub(crate) notes: Vec<NoteText>,
    /// The saved record of the voice note on screen.
    pub(crate) record: Option<VoiceNoteId>,
    /// The note open when Speak was pressed, for the routing's "open note" signal.
    pub(crate) open_at_press: Option<String>,
    /// The unfiled voice notes, read when the list opens.
    pub(crate) unfiled: Vec<(VoiceNoteId, String)>,
    /// How many are unfiled (the sidebar row), read once when a library opens and after a change.
    pub(crate) unfiled_count: usize,
    pub(crate) undo: Option<Undo>,
    /// The engine is the scripted fixture: the clock ticks fast.
    pub(crate) fixture: bool,
    /// When the engine last reported words or sound: the level strokes and the face's eyes follow it.
    pub(crate) last_heard: Option<Instant>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            engine: None,
            session: Session::new(),
            surface: Surface::Closed,
            mic: Rc::default(),
            scope: None,
            tasks: Vec::new(),
            hold: None,
            since: None,
            entered: None,
            presses: 0,
            card: Card::default(),
            notes: Vec::new(),
            record: None,
            open_at_press: None,
            unfiled: Vec::new(),
            unfiled_count: 0,
            undo: None,
            fixture: false,
            last_heard: None,
        }
    }
}

impl Voice {
    /// True while the microphone is open.
    pub(crate) fn listening(&self) -> bool {
        self.surface == Surface::Listening
    }

    /// True while any voice surface is on screen.
    pub(crate) fn open(&self) -> bool {
        self.surface != Surface::Closed
    }

    /// "0:42".
    pub(crate) fn clock(&self) -> String {
        let s = self.since.map_or(0, |t| t.elapsed().as_secs());
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// The voice was heard in the last moment.
    pub(crate) fn heard(&self) -> bool {
        self.last_heard
            .is_some_and(|t| t.elapsed().as_millis() < 1200)
    }

    /// The phase of the session (the card's state machine).
    pub(crate) fn phase(&self) -> &Phase {
        self.session.phase()
    }
}

/// The options a session starts with.
pub(crate) fn options() -> SpeechOptions {
    SpeechOptions {
        language: "en-GB".to_owned(),
        max_ms: crate::settings::prefs().voice.max_ms(),
        ..SpeechOptions::default()
    }
}

/// The sentence for an engine that cannot start (spec §10).
pub(crate) fn unavailable_text(a: &Availability) -> String {
    match a {
        Availability::Unavailable(Unavailable::Blocked) => {
            "The microphone is blocked for this site. Allow it in your browser's site settings, then press Speak again.".to_owned()
        }
        Availability::Unavailable(Unavailable::NoMicrophone) => {
            "No microphone was found.".to_owned()
        }
        Availability::Unavailable(Unavailable::InUse) => {
            "Another app is using the microphone.".to_owned()
        }
        Availability::NeedsPack => {
            "This browser has to download its English speech pack first. It does that itself; try again in a minute.".to_owned()
        }
        _ => "This browser has no speech recognition Delu may use, so voice notes are not available here. Dictation in the editor still works through your system.".to_owned(),
    }
}
