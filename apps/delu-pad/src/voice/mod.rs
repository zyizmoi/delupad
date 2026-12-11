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
use delu_voice::{
    NoteText, Phase, Session, SpotChoice, TitleProposal, TitleSource, VoiceNoteId, VoiceRecord,
};
use gpui::{Bounds, Entity, Pixels, Point, Subscription, Task};

use crate::input::TextField;
pub(crate) use maker::Maker;
use web_time::Instant;

mod assist;
mod fixture;
mod flow;
#[cfg(test)]
mod flow_tests;
mod maker;
mod page;
pub(crate) mod prefs;
mod store;
mod touch;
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

/// Where the title proposal stands (spec §7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TitleState {
    /// Nothing asked, or nothing to show: the first words stand.
    #[default]
    Idle,
    /// The call is out: the row is reserved and reads "Thinking of a title…".
    Thinking,
    /// A checked proposal is shown with "Use it".
    Proposed,
    /// The person took it: "Delu's suggestion, taken by you · Undo".
    Taken,
}

/// The routing card's own state: what the person has picked so far.
#[derive(Default)]
pub(crate) struct Card {
    /// The person touched the card (picked, typed, opened the picker): a late model answer is
    /// ignored from then on (spec §7.3, "nothing moves under a finger").
    pub(crate) touched: bool,
    /// A title was asked for (or came from the record): one call per voice note.
    pub(crate) asked: bool,
    /// The title as the person last left it, for the log's source.
    pub(crate) title_source: Option<TitleSource>,
    /// The title the field started with, restored by Undo.
    pub(crate) first_words: String,
    /// The checked proposal, if there is one.
    pub(crate) proposal: Option<TitleProposal>,
    /// Where the proposal stands.
    pub(crate) title_state: TitleState,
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
    /// The voice note that was filed, so its log says Undone and not the one on screen now.
    pub(crate) voice: Option<VoiceNoteId>,
    /// What was inserted, kept here so a new capture starting inside the toast's window (which
    /// resets the session) cannot lose it.
    pub(crate) filed: delu_voice::Filed,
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
    /// The saved record of the voice note on screen, kept so a proposal is asked for once.
    pub(crate) rec: Option<VoiceRecord>,
    /// The new note's title field and the picker's search field; made with the card, dropped with it.
    pub(crate) title_field: Option<Entity<TextField>>,
    pub(crate) search_field: Option<Entity<TextField>>,
    pub(crate) title_sub: Option<Subscription>,
    pub(crate) search_sub: Option<Subscription>,
    /// The mic button is down (so a release counts once, whichever listener sees it first).
    pub(crate) pressed: bool,
    /// Pause: time already spent paused, and when the current pause began.
    pub(crate) paused_total: std::time::Duration,
    pub(crate) paused_at: Option<Instant>,
    /// Hold to talk: where the press began, how far the thumb has slid (right, down), and whether a
    /// slide up locked listening on. A lock swallows the release that follows it.
    pub(crate) hold_from: Option<Point<Pixels>>,
    pub(crate) slide: (f32, f32),
    pub(crate) locked: bool,
    /// The last redraw for the level alone (at most 12 a second, spec motion M2).
    pub(crate) level_drawn: Option<Instant>,
    pub(crate) words_seen: u32,
    /// When the engine last reported words or sound: the level strokes and the face's eyes follow it.
    pub(crate) last_heard: Option<Instant>,
    /// The live words' scroll: kept at the bottom, so the controls under them never move.
    pub(crate) live_scroll: gpui::ScrollHandle,
    /// The routing now wanted: a ranking that comes back with another number is stale.
    pub(crate) route_gen: u64,
    /// Tests rank on the spot instead of off the UI thread.
    #[cfg(test)]
    pub(crate) route_inline: bool,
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
            rec: None,
            title_field: None,
            search_field: None,
            title_sub: None,
            search_sub: None,
            pressed: false,
            paused_total: std::time::Duration::ZERO,
            paused_at: None,
            hold_from: None,
            slide: (0., 0.),
            locked: false,
            level_drawn: None,
            words_seen: 0,
            last_heard: None,
            live_scroll: gpui::ScrollHandle::new(),
            route_gen: 0,
            #[cfg(test)]
            route_inline: false,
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

    /// Time spent listening, without the pauses.
    pub(crate) fn elapsed(&self) -> std::time::Duration {
        let Some(t) = self.since else {
            return std::time::Duration::ZERO;
        };
        let paused = self.paused_total
            + self
                .paused_at
                .map_or(std::time::Duration::ZERO, |p| p.elapsed());
        t.elapsed().saturating_sub(paused)
    }

    /// "0:42".
    pub(crate) fn clock(&self) -> String {
        let s = self.elapsed().as_secs();
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// True while paused (the mic is closed, the words are kept).
    pub(crate) fn paused(&self) -> bool {
        *self.session.phase() == Phase::Paused
    }

    /// The voice was heard in the last moment.
    pub(crate) fn heard(&self) -> bool {
        self.last_heard
            .is_some_and(|t| t.elapsed().as_millis() < 1200)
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

/// The sentence for an engine that cannot start (spec §10). Native builds have no speech
/// engine wired yet (UI audit F06): they say so plainly instead of naming a browser.
pub(crate) fn unavailable_text(a: &Availability) -> String {
    match a {
        Availability::Unavailable(Unavailable::Blocked) => {
            if cfg!(target_family = "wasm") {
                "The microphone is blocked for this site. Allow it in your browser's site settings, then press Speak again.".to_owned()
            } else {
                "The microphone is blocked for this app. Allow it in your device's settings, then try again.".to_owned()
            }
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
        _ if cfg!(target_family = "wasm") => {
            "This browser has no speech recognition Delu may use, so voice notes are not available here. Dictation in the editor still works through your system.".to_owned()
        }
        _ => {
            "Voice notes aren't available in this build yet. Dictation in the editor still works through your system keyboard.".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` (if any) brings its own #[test]; the std one is meant.
    use core::prelude::v1::test;

    /// UI audit F06: a native build with no speech engine says so plainly and never
    /// names a browser; the browser build keeps its browser sentence.
    #[test]
    fn unavailable_names_the_platform_it_is_on() {
        let text = unavailable_text(&Availability::Unavailable(Unavailable::NoEngine));
        if cfg!(target_family = "wasm") {
            assert!(
                text.contains("browser"),
                "web build names the browser: {text}"
            );
        } else {
            assert!(
                !text.contains("browser"),
                "native build never names a browser: {text}"
            );
            assert!(text.contains("build yet"), "native build is honest: {text}");
        }
        let blocked = unavailable_text(&Availability::Unavailable(Unavailable::Blocked));
        if cfg!(target_family = "wasm") {
            assert!(blocked.contains("site settings"), "web: {blocked}");
        } else {
            assert!(blocked.contains("device's settings"), "native: {blocked}");
        }
    }
}
