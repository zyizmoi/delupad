//! The voice log: append-only events that never hold the transcript (voice-capture §12.2, §13.3).
//! The one exception is a filing's `quote`: its first [`crate::QUOTE_CHARS`] characters, kept so
//! the inserted block can be found again.
//!
//! It folds like the annotation and relation logs. It is also what proves that a Delu-suggested
//! title reached a file name only through the user's tap ([`LogState::allows_title`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::VoiceError;
use crate::meaning::NoteKey;
use crate::place::Spot;
use crate::route::{Band, Signals};
use crate::title::{Title, TitleSource};

/// Who did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Actor {
    /// The user, by a tap or a key.
    User,
    /// The app, on its own (a recovered voice note, a retention sweep).
    App,
}

/// One option as logged: where, how likely and which signals fired. No text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoggedOption {
    /// `note:<path>`, `new` or `inbox`.
    pub target: String,
    /// Its probability.
    pub p: f32,
    /// Its signals, for learning.
    #[serde(default)]
    pub signals: Signals,
}

/// A voice-log event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
#[non_exhaustive]
pub enum VoiceEvent {
    /// A voice note was captured and saved.
    Captured {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// The engine's stable id.
        engine: String,
        /// The language tag.
        lang: String,
        /// Length in milliseconds.
        ms: u32,
        /// When, in milliseconds since the epoch.
        at: i64,
    },
    /// Routing ranked the options.
    Suggested {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// The band.
        band: Band,
        /// The decision model used, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The ranked options.
        options: Vec<LoggedOption>,
        /// When.
        at: i64,
    },
    /// The user placed it.
    Filed {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// The part of a split (0 when not split).
        #[serde(default)]
        part: u8,
        /// The note, or `None` for a new note that the file name identifies.
        note: String,
        /// The spot the user took.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spot: Option<Spot>,
        /// The inserted byte range.
        range: [usize; 2],
        /// Hash of the inserted bytes.
        hash: String,
        /// The first words, to find the block again.
        quote: String,
        /// Who filed it.
        by: Actor,
        /// When.
        at: i64,
    },
    /// Where a new note's title came from. Holds no title text.
    Titled {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// The source.
        source: TitleSource,
        /// Who chose it.
        by: Actor,
        /// When.
        at: i64,
    },
    /// The user took a filing back.
    Undone {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// Who.
        by: Actor,
        /// When.
        at: i64,
    },
    /// The voice note was deleted.
    Discarded {
        /// Event id.
        id: String,
        /// The voice note.
        voice: String,
        /// Who.
        by: Actor,
        /// When.
        at: i64,
    },
    /// The user asked never to suggest a note for voice.
    NeverSuggest {
        /// Event id.
        id: String,
        /// The note.
        note: String,
        /// Who.
        by: Actor,
        /// When.
        at: i64,
    },
}

impl VoiceEvent {
    /// One JSON line, without the line break.
    ///
    /// # Errors
    /// [`VoiceError::Markdown`] is never returned; an unserialisable event gives `None`.
    pub fn to_line(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    /// Parses a log: one event per line; unreadable lines are skipped (a newer app's events).
    pub fn parse_log(text: &str) -> Vec<Self> {
        text.lines()
            .filter_map(|l| serde_json::from_str(l.trim()).ok())
            .collect()
    }
}

/// Where a voice note stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    /// Saved, not placed.
    Unfiled,
    /// Placed in a note.
    Filed,
    /// Deleted by the user.
    Discarded,
}

/// The log folded.
#[derive(Clone, Debug, Default)]
pub struct LogState {
    status: BTreeMap<String, Status>,
    titled: BTreeMap<String, (TitleSource, Actor)>,
    filed: Vec<(String, String, i64)>,
    never: Vec<String>,
}

impl LogState {
    /// Folds events in order.
    pub fn fold(events: &[VoiceEvent]) -> Self {
        let mut s = Self::default();
        for e in events {
            match e {
                VoiceEvent::Captured { voice, .. } => {
                    s.status.entry(voice.clone()).or_insert(Status::Unfiled);
                }
                VoiceEvent::Filed {
                    voice, note, at, ..
                } => {
                    s.status.insert(voice.clone(), Status::Filed);
                    s.filed.push((voice.clone(), note.clone(), *at));
                }
                VoiceEvent::Undone { voice, .. } => {
                    s.status.insert(voice.clone(), Status::Unfiled);
                    s.filed.retain(|(v, _, _)| v != voice);
                }
                VoiceEvent::Discarded { voice, .. } => {
                    s.status.insert(voice.clone(), Status::Discarded);
                }
                VoiceEvent::Titled {
                    voice, source, by, ..
                } => {
                    s.titled.insert(voice.clone(), (*source, *by));
                }
                VoiceEvent::NeverSuggest { note, .. } => {
                    if !s.never.contains(note) {
                        s.never.push(note.clone());
                    }
                }
                VoiceEvent::Suggested { .. } => {}
            }
        }
        s
    }

    /// A voice note's status; `Unfiled` when the log has never heard of it.
    pub fn status(&self, voice: &str) -> Status {
        self.status.get(voice).copied().unwrap_or(Status::Unfiled)
    }

    /// Voice notes saved and not placed or deleted.
    pub fn unfiled(&self) -> impl Iterator<Item = &str> {
        self.status
            .iter()
            .filter(|(_, s)| **s == Status::Unfiled)
            .map(|(v, _)| v.as_str())
    }

    /// Notes a voice note went into at or after `since_ms`.
    pub fn filed_since(&self, since_ms: i64) -> Vec<NoteKey> {
        self.filed
            .iter()
            .filter(|(_, _, at)| *at >= since_ms)
            .map(|(_, n, _)| NoteKey::new(n))
            .collect()
    }

    /// How often each note received a voice note at or after `since_ms`.
    pub fn past_counts(&self, since_ms: i64) -> Vec<(NoteKey, u32)> {
        let mut m: BTreeMap<&str, u32> = BTreeMap::new();
        for (_, n, at) in &self.filed {
            if *at >= since_ms {
                *m.entry(n.as_str()).or_default() += 1;
            }
        }
        m.into_iter().map(|(k, c)| (NoteKey::new(k), c)).collect()
    }

    /// Notes marked "never suggest for voice".
    pub fn never_suggest(&self) -> Vec<NoteKey> {
        self.never.iter().map(|n| NoteKey::new(n)).collect()
    }

    /// Whether `title` may name the new note of `voice`. A title Delu suggested needs a `titled`
    /// event of the same source made by the user.
    ///
    /// # Errors
    /// [`VoiceError::TitleNotAdopted`] for a Delu-sourced title without the user's event.
    pub fn allows_title(&self, voice: &str, title: &Title) -> Result<(), VoiceError> {
        match title.source() {
            TitleSource::DeluTaken | TitleSource::DeluEdited => match self.titled.get(voice) {
                Some((src, Actor::User)) if *src == title.source() => Ok(()),
                _ => Err(VoiceError::TitleNotAdopted),
            },
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(voice: &str) -> VoiceEvent {
        VoiceEvent::Captured {
            id: "e1".into(),
            voice: voice.into(),
            engine: "mock".into(),
            lang: "en".into(),
            ms: 5,
            at: 1,
        }
    }

    fn filed(voice: &str, note: &str, at: i64) -> VoiceEvent {
        VoiceEvent::Filed {
            id: "e2".into(),
            voice: voice.into(),
            part: 0,
            note: note.into(),
            spot: Some(Spot::EndOfNote),
            range: [1, 5],
            hash: "h".into(),
            quote: "q".into(),
            by: Actor::User,
            at,
        }
    }

    #[test]
    fn fold_tracks_status_and_undo() {
        let log = vec![
            cap("v1"),
            cap("v2"),
            filed("v1", "a.md", 10),
            VoiceEvent::Discarded {
                id: "e3".into(),
                voice: "v2".into(),
                by: Actor::User,
                at: 11,
            },
        ];
        let s = LogState::fold(&log);
        assert_eq!(s.status("v1"), Status::Filed);
        assert_eq!(s.status("v2"), Status::Discarded);
        assert_eq!(s.unfiled().count(), 0);
        let mut log2 = log;
        log2.push(VoiceEvent::Undone {
            id: "e4".into(),
            voice: "v1".into(),
            by: Actor::User,
            at: 12,
        });
        let s2 = LogState::fold(&log2);
        assert_eq!(s2.unfiled().collect::<Vec<_>>(), ["v1"]);
        assert!(s2.past_counts(0).is_empty());
    }

    #[test]
    fn past_counts_and_continuing_use_a_window() {
        let s = LogState::fold(&[
            cap("v1"),
            filed("v1", "a.md", 10),
            filed("v2", "a.md", 100),
            filed("v3", "b.md", 100),
        ]);
        assert_eq!(
            s.past_counts(50),
            vec![(NoteKey::new("a.md"), 1), (NoteKey::new("b.md"), 1)]
        );
        assert_eq!(s.filed_since(50).len(), 2);
    }

    #[test]
    fn the_log_never_holds_text_and_round_trips() {
        let e = VoiceEvent::Suggested {
            id: "e".into(),
            voice: "v".into(),
            band: Band::Likely,
            model: Some("jev-1.14".into()),
            options: vec![LoggedOption {
                target: "note:a.md".into(),
                p: 0.6,
                signals: Signals::default(),
            }],
            at: 1,
        };
        let line = e.to_line().unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(
            VoiceEvent::parse_log(&format!("{line}\nnot json\n")),
            vec![e]
        );
    }

    #[test]
    fn a_suggested_title_needs_the_users_titled_event() {
        use crate::title::{LocalMinute, TitleIndex, TitleProposal};
        use crate::transcript::{EngineOutput, Transcript};
        use delu_ai::TitleAnswer;
        use delu_ports::{SpeechEngineKind, SpeechSegment};
        let seg = SpeechSegment {
            text: "Parking minimums are a land tax nobody voted for.".into(),
            start_ms: 0,
            end_ms: 1,
            pause_before_ms: 0,
            low_confidence: vec![],
        };
        let t = Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en", vec![seg]))
            .unwrap();
        let first = Title::from_first_words(
            &t,
            LocalMinute {
                day: 1,
                month: 1,
                hour: 1,
                minute: 1,
            },
        );
        let p = TitleProposal::check(
            &TitleAnswer {
                title: "Parking land tax".into(),
            },
            &t,
            &TitleIndex::default(),
            &first,
        )
        .unwrap();
        let taken = Title::adopt(&p);
        let none = LogState::fold(&[cap("v")]);
        assert_eq!(
            none.allows_title("v", &taken),
            Err(VoiceError::TitleNotAdopted)
        );
        let by_app = LogState::fold(&[VoiceEvent::Titled {
            id: "t".into(),
            voice: "v".into(),
            source: TitleSource::DeluTaken,
            by: Actor::App,
            at: 1,
        }]);
        assert!(by_app.allows_title("v", &taken).is_err());
        let by_user = LogState::fold(&[VoiceEvent::Titled {
            id: "t".into(),
            voice: "v".into(),
            source: TitleSource::DeluTaken,
            by: Actor::User,
            at: 1,
        }]);
        assert!(by_user.allows_title("v", &taken).is_ok());
        assert!(none.allows_title("v", &first).is_ok());
    }
}
