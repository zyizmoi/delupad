//! The `?voice=mock` fixture (dev builds only): scripted transcripts played through
//! `MockSpeechEngine`, so the voice UI can be checked in a browser without a microphone.
//!
//! * `?lib=delu&voice=mock` cycles through the five stories below, one per press of Speak.
//! * `&say=sure|likely|unsure|new|silent` pins one story.
//! * `&state=consent|denied|noengine|pack` makes the engine report that availability instead.
//!
//! The release web build never reads these parameters (`requested` is false without `dev-seed`).

#![allow(
    dead_code,
    reason = "only a dev web build asks for the fixture; native builds and tests use the stories"
)]

use delu_ports::{Availability, MockSpeechEngine, SpeechEngine, SpeechEngineKind, Unavailable};

/// What the person "says", by the band it should land in on the demo library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Say {
    /// Continues the parking essay: Sure.
    Sure,
    /// Fits two parking notes: Likely.
    Likely,
    /// Two unrelated errands: Unsure.
    Unsure,
    /// A long thought on a new topic: New topic.
    New,
    /// Nothing is heard.
    Silent,
}

impl Say {
    const ALL: [Say; 5] = [Say::Sure, Say::Likely, Say::Unsure, Say::New, Say::Silent];

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "sure" => Say::Sure,
            "likely" => Say::Likely,
            "unsure" => Say::Unsure,
            "new" => Say::New,
            "silent" => Say::Silent,
            _ => return None,
        })
    }

    /// The words, as an engine would return them.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Say::Sure => {
                "So the real question is who pays when a city stops asking for parking. If the developer builds too few spaces, the cars don't vanish, they end up on the street outside, and the neighbours carry that cost. About thirty, no, forty percent of the kerb on my street is already somebody's free storage. Unless the kerb is priced, which nobody wants to say out loud."
            }
            Say::Likely => {
                "Cities keep copying the same parking quota from each other and nobody checks the numbers. Shoup's book has the cost of a structured space, I should look up the figure again."
            }
            Say::Unsure => {
                "Ring the landlord about the boiler on Thursday. And think about whether the wedding present should be a plant or a book."
            }
            Say::New => {
                "I want to write something about sourdough, because I keep hearing that it is about patience and it is really about temperature. The starter does what the kitchen lets it do. A warm kitchen gives you a sour loaf by lunchtime and a cold one gives you nothing before dinner. So the lesson people take from bread is mostly about their thermostat, and the patience is what you call it afterwards."
            }
            Say::Silent => "",
        }
    }
}

/// Makes the ranking land in the band the story is named for: the fixture's pinned band wins over
/// whatever the local ranking made of the demo library. Only the order and the band change, never a
/// word of the transcript.
pub(crate) fn force(sug: &mut delu_voice::Suggestion, say: Say) {
    use delu_voice::{Band, Target};
    let rank = |t: &Target, say: Say| -> u8 {
        match (say, t) {
            (Say::New, Target::NewNote) => 0,
            (Say::New, Target::Note(_)) => 1,
            (Say::New, _) => 2,
            (_, Target::Note(_)) => 0,
            _ => 1,
        }
    };
    let band = match say {
        Say::Sure => Band::Sure,
        Say::Likely => Band::Likely,
        Say::Unsure => Band::Unsure,
        Say::New => Band::NewTopic,
        Say::Silent => return,
    };
    // stable: best first within each group
    sug.options.sort_by_key(|o| rank(&o.target, say));
    sug.band = band;
}

/// A page-address parameter, in dev web builds.
#[cfg(all(feature = "dev-seed", target_family = "wasm"))]
fn param(name: &str) -> Option<String> {
    let q = web_sys::window()?.location().search().ok()?;
    web_sys::UrlSearchParams::new_with_str(&q).ok()?.get(name)
}

/// True when the page asked for the fixture (`?voice=mock`). Always false in a release build.
pub(crate) fn requested() -> bool {
    #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
    {
        param("voice").as_deref() == Some("mock")
    }
    #[cfg(not(all(feature = "dev-seed", target_family = "wasm")))]
    {
        false
    }
}

/// The story for press number `n`: the pinned one, else the cycle.
pub(crate) fn story(n: usize) -> Say {
    #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
    if let Some(s) = param("say").as_deref().and_then(Say::parse) {
        return s;
    }
    Say::ALL[n % Say::ALL.len()]
}

/// The one fixed title proposal of the fixture (`?voice=mock&title=1`, spec §14.6), for the story
/// of press number `n`. Every word is the person's own, so it passes the checks like a real one.
pub(crate) fn title(n: usize) -> Option<&'static str> {
    #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
    if param("title").as_deref() == Some("1") {
        return match story(n) {
            Say::New => Some("Sourdough is about temperature"),
            Say::Sure => Some("Parking costs fall on the neighbours"),
            _ => None,
        };
    }
    let _ = n;
    None
}

/// The availability the page asked for, if it asked for a special one.
fn availability() -> Option<Availability> {
    #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
    {
        Some(match param("state")?.as_str() {
            "consent" => Availability::NeedsConsent(SpeechEngineKind::WebBrowserCloud),
            "denied" => Availability::Unavailable(Unavailable::Blocked),
            "noengine" => Availability::Unavailable(Unavailable::NoEngine),
            "pack" => Availability::NeedsPack,
            _ => return None,
        })
    }
    #[cfg(not(all(feature = "dev-seed", target_family = "wasm")))]
    {
        let _ = (SpeechEngineKind::Mock, Unavailable::NoEngine);
        None
    }
}

/// The mock engine moved on by the wall clock at each drain, so the page needs no test driver.
pub(crate) struct Driven {
    inner: MockSpeechEngine,
    last: Option<web_time::Instant>,
}

impl SpeechEngine for Driven {
    fn kind(&self) -> SpeechEngineKind {
        self.inner.kind()
    }
    fn availability(&self) -> Availability {
        self.inner.availability()
    }
    fn set_wake(&mut self, wake: delu_ports::SpeechWake) {
        self.inner.set_wake(wake);
    }
    fn start(&mut self, o: &delu_ports::SpeechOptions) -> Result<(), delu_ports::SpeechError> {
        self.last = Some(web_time::Instant::now());
        self.inner.start(o)
    }
    fn stop(&mut self) {
        self.step();
        self.inner.stop();
    }
    fn cancel(&mut self) {
        self.inner.cancel();
    }
    fn can_pause(&self) -> bool {
        self.inner.can_pause()
    }
    fn pause(&mut self) -> bool {
        self.step();
        self.last = None;
        self.inner.pause()
    }
    fn resume(&mut self) -> Result<(), delu_ports::SpeechError> {
        self.last = Some(web_time::Instant::now());
        self.inner.resume()
    }
    fn drain(&mut self) -> Vec<delu_ports::SpeechEvent> {
        self.step();
        self.inner.drain()
    }
}

impl Driven {
    fn step(&mut self) {
        if let Some(l) = self.last.as_mut() {
            let ms = u32::try_from(l.elapsed().as_millis()).unwrap_or(u32::MAX);
            *l = web_time::Instant::now();
            self.inner.advance(ms);
        }
    }
}

/// The scripted engine for press number `n`. About 5 words a second, so a 60 word story takes 12 s.
pub(crate) fn engine(n: usize) -> Driven {
    let say = story(n);
    let e = if say == Say::Silent {
        MockSpeechEngine::scripted(Vec::new())
    } else {
        MockSpeechEngine::speaking(say.words(), 5)
    };
    Driven {
        inner: match availability() {
            Some(a) => e.with_availability(a),
            None => e,
        },
        last: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::{SpeechEvent, SpeechOptions};

    #[test]
    fn every_story_but_the_silent_one_yields_a_segment() {
        for (i, say) in Say::ALL.iter().enumerate() {
            let mut e = MockSpeechEngine::speaking(say.words(), 5);
            e.start(&SpeechOptions::default()).expect("starts");
            e.advance(120_000);
            e.stop();
            let segs = e
                .drain()
                .into_iter()
                .filter(|ev| matches!(ev, SpeechEvent::Segment(_)))
                .count();
            assert_eq!(segs > 0, *say != Say::Silent, "story {i}");
        }
    }

    #[test]
    fn the_new_topic_story_is_long_enough_for_a_new_note() {
        assert!(Say::New.words().split_whitespace().count() >= 40);
    }

    #[test]
    fn a_pinned_band_wins_over_the_ranking() {
        use delu_voice::{Band, ScoredOption, Signals, Suggestion, Target};
        let opt = |t: Target| ScoredOption {
            target: t,
            p: 0.1,
            signals: Signals::default(),
            evidence: None,
            title: String::new(),
            folder: String::new(),
        };
        let mk = || Suggestion {
            options: vec![
                opt(Target::Inbox),
                opt(Target::NewNote),
                opt(Target::Note(delu_voice::NoteKey::new("a.md"))),
            ],
            band: Band::Sure,
            with_model: false,
        };
        let mut s = mk();
        force(&mut s, Say::New);
        assert_eq!(
            (s.band, &s.options[0].target),
            (Band::NewTopic, &Target::NewNote)
        );
        let mut s = mk();
        force(&mut s, Say::Likely);
        assert_eq!(s.band, Band::Likely);
        assert!(matches!(s.options[0].target, Target::Note(_)));
    }

    #[test]
    fn pins_parse() {
        assert_eq!(Say::parse("sure"), Some(Say::Sure));
        assert_eq!(Say::parse("x"), None);
    }
}
