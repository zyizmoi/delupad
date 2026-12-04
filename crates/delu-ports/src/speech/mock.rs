//! A scripted speech engine for tests and the `?voice=mock` fixture.

use std::collections::VecDeque;

use super::{
    Availability, EndReason, SpeechEngine, SpeechEngineKind, SpeechError, SpeechEvent,
    SpeechOptions, SpeechSegment, SpeechWake,
};

/// An engine that "speaks" a script as time passes. Time is an input: the test or the fixture
/// calls [`MockSpeechEngine::advance`]; nothing here reads a clock.
///
/// ```
/// use delu_ports::{MockSpeechEngine, SpeechEngine, SpeechEvent, SpeechOptions};
/// let mut e = MockSpeechEngine::speaking("One two three four.", 2);
/// e.start(&SpeechOptions::default())?;
/// e.advance(1_000);
/// assert!(e.drain().iter().any(|ev| matches!(ev, SpeechEvent::Partial(_))));
/// # Ok::<(), delu_ports::SpeechError>(())
/// ```
pub struct MockSpeechEngine {
    script: Vec<(u32, SpeechEvent)>,
    next: usize,
    clock_ms: u32,
    listening: bool,
    queue: VecDeque<SpeechEvent>,
    unsettled: Option<String>,
    settled_ms: u32,
    availability: Availability,
    wake: Option<SpeechWake>,
    paused: bool,
}

impl std::fmt::Debug for MockSpeechEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockSpeechEngine")
            .field("clock_ms", &self.clock_ms)
            .field("listening", &self.listening)
            .finish_non_exhaustive()
    }
}

impl MockSpeechEngine {
    /// An engine that plays `script`: `(at_ms, event)` pairs in time order. [`SpeechEvent::Started`]
    /// and [`SpeechEvent::Ended`] are added by `start` and `stop`.
    pub fn scripted(script: Vec<(u32, SpeechEvent)>) -> Self {
        Self {
            script,
            next: 0,
            clock_ms: 0,
            listening: false,
            queue: VecDeque::new(),
            unsettled: None,
            settled_ms: 0,
            availability: Availability::Ready,
            wake: None,
            paused: false,
        }
    }

    /// An engine that speaks `text` at `words_per_second`: a partial event per word and a
    /// settled segment at the end of each sentence, with a 0.9 s pause between sentences.
    pub fn speaking(text: &str, words_per_second: u32) -> Self {
        let step = 1_000 / words_per_second.max(1);
        let mut script = Vec::new();
        let mut t = 0u32;
        let mut sentence = String::new();
        let mut seg_start = 0u32;
        let mut pause = 0u32;
        for word in text.split_whitespace() {
            t += step;
            if !sentence.is_empty() {
                sentence.push(' ');
            }
            sentence.push_str(word);
            script.push((t, SpeechEvent::Partial(sentence.clone())));
            script.push((t, SpeechEvent::Level(0.6)));
            if word.ends_with(['.', '!', '?']) {
                script.push((
                    t,
                    SpeechEvent::Segment(SpeechSegment {
                        text: std::mem::take(&mut sentence),
                        start_ms: seg_start,
                        end_ms: t,
                        pause_before_ms: pause,
                        low_confidence: Vec::new(),
                    }),
                ));
                pause = 900;
                t += pause;
                seg_start = t;
            }
        }
        if !sentence.is_empty() {
            script.push((
                t,
                SpeechEvent::Segment(SpeechSegment {
                    text: sentence,
                    start_ms: seg_start,
                    end_ms: t,
                    pause_before_ms: pause,
                    low_confidence: Vec::new(),
                }),
            ));
        }
        Self::scripted(script)
    }

    /// Makes the engine report `availability` instead of ready.
    #[must_use]
    pub fn with_availability(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }

    /// Moves the clock on by `ms` and queues every scripted event now due.
    pub fn advance(&mut self, ms: u32) {
        if !self.listening || self.paused {
            return;
        }
        self.clock_ms = self.clock_ms.saturating_add(ms);
        let mut any = false;
        while let Some((at, ev)) = self.script.get(self.next) {
            if *at > self.clock_ms {
                break;
            }
            match ev {
                SpeechEvent::Partial(t) => self.unsettled = Some(t.clone()),
                SpeechEvent::Segment(s) => {
                    self.unsettled = None;
                    self.settled_ms = s.end_ms;
                }
                _ => {}
            }
            self.queue.push_back(ev.clone());
            self.next += 1;
            any = true;
        }
        if any {
            self.notify();
        }
    }

    /// The scripted time of the last event, so a fixture knows how long the voice note is.
    pub fn script_len_ms(&self) -> u32 {
        self.script.last().map_or(0, |(t, _)| *t)
    }

    fn notify(&self) {
        if let Some(w) = &self.wake {
            w();
        }
    }
}

impl SpeechEngine for MockSpeechEngine {
    fn kind(&self) -> SpeechEngineKind {
        SpeechEngineKind::Mock
    }

    fn availability(&self) -> Availability {
        self.availability
    }

    fn set_wake(&mut self, wake: SpeechWake) {
        self.wake = Some(wake);
    }

    fn start(&mut self, _options: &SpeechOptions) -> Result<(), SpeechError> {
        match self.availability {
            Availability::Ready => {}
            Availability::Unavailable(u) => return Err(SpeechError::Unavailable(u)),
            _ => return Err(SpeechError::Unavailable(super::Unavailable::NoEngine)),
        }
        if self.listening {
            return Err(SpeechError::Busy);
        }
        self.listening = true;
        self.paused = false;
        self.clock_ms = 0;
        self.next = 0;
        self.queue.clear();
        self.unsettled = None;
        self.settled_ms = 0;
        self.queue.push_back(SpeechEvent::Started);
        self.notify();
        Ok(())
    }

    fn stop(&mut self) {
        if !self.listening {
            return;
        }
        self.paused = false;
        // A stretch still being spoken is settled as heard, like a real engine's last result.
        if let Some(text) = self.unsettled.take() {
            let end = self.clock_ms;
            self.queue.push_back(SpeechEvent::Segment(SpeechSegment {
                text,
                start_ms: self.settled_ms,
                end_ms: end,
                pause_before_ms: 0,
                low_confidence: Vec::new(),
            }));
        }
        self.listening = false;
        self.queue.push_back(SpeechEvent::Ended(EndReason::Stopped));
        self.notify();
    }

    fn cancel(&mut self) {
        self.listening = false;
        self.paused = false;
        self.queue.clear();
    }

    fn can_pause(&self) -> bool {
        true
    }

    fn pause(&mut self) -> bool {
        if !self.listening || self.paused {
            return false;
        }
        // The stretch being spoken settles as heard, as a real engine's last result does.
        if let Some(text) = self.unsettled.take() {
            self.queue.push_back(SpeechEvent::Segment(SpeechSegment {
                text,
                start_ms: self.settled_ms,
                end_ms: self.clock_ms,
                pause_before_ms: 0,
                low_confidence: Vec::new(),
            }));
            self.settled_ms = self.clock_ms;
        }
        self.queue.push_back(SpeechEvent::Level(0.0));
        self.paused = true;
        self.notify();
        true
    }

    fn resume(&mut self) -> Result<(), SpeechError> {
        if !self.listening || !self.paused {
            return Err(SpeechError::Engine("not paused".into()));
        }
        self.paused = false;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SpeechEvent> {
        self.queue.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn speaks_over_time_and_ends_on_stop() {
        let mut e = MockSpeechEngine::speaking("Rent caps hurt supply. Soil needs compost.", 2);
        e.start(&SpeechOptions::default()).unwrap();
        assert_eq!(e.drain(), vec![SpeechEvent::Started]);
        e.advance(10_000);
        e.stop();
        let ev = e.drain();
        let segs: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                SpeechEvent::Segment(s) => Some(s.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(segs, ["Rent caps hurt supply.", "Soil needs compost."]);
        assert_eq!(ev.last(), Some(&SpeechEvent::Ended(EndReason::Stopped)));
    }

    #[test]
    fn pause_keeps_the_words_and_resume_carries_on() {
        let mut e = MockSpeechEngine::speaking("Rent caps hurt supply. Soil needs compost.", 2);
        assert!(e.can_pause());
        e.start(&SpeechOptions::default()).unwrap();
        e.advance(1_500);
        assert!(e.pause());
        assert!(!e.pause(), "already paused");
        let before = e.drain();
        assert!(
            before
                .iter()
                .any(|ev| matches!(ev, SpeechEvent::Segment(_)))
        );
        e.advance(10_000);
        assert_eq!(e.drain(), vec![], "nothing is heard while paused");
        e.resume().unwrap();
        e.advance(10_000);
        e.stop();
        let text: Vec<String> = e
            .drain()
            .into_iter()
            .filter_map(|ev| match ev {
                SpeechEvent::Segment(s) => Some(s.text),
                _ => None,
            })
            .collect();
        assert_ne!(text, Vec::<String>::new());
    }

    #[test]
    fn cancel_keeps_nothing_and_a_second_start_is_busy() {
        let mut e = MockSpeechEngine::speaking("Hello there.", 2);
        e.start(&SpeechOptions::default()).unwrap();
        assert_eq!(e.start(&SpeechOptions::default()), Err(SpeechError::Busy));
        e.advance(5_000);
        e.cancel();
        assert_eq!(e.drain(), vec![]);
    }

    #[test]
    fn unavailable_engines_refuse_to_start() {
        let mut e = MockSpeechEngine::speaking("x.", 2).with_availability(
            Availability::Unavailable(super::super::Unavailable::Blocked),
        );
        assert!(e.start(&SpeechOptions::default()).is_err());
    }

    #[test]
    fn the_wake_fires_when_events_are_queued() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = Arc::clone(&n);
        let mut e = MockSpeechEngine::speaking("One two.", 2);
        e.set_wake(Arc::new(move || {
            n2.fetch_add(1, Ordering::Relaxed);
        }));
        e.start(&SpeechOptions::default()).unwrap();
        e.advance(2_000);
        assert!(n.load(Ordering::Relaxed) >= 2);
    }

    #[test]
    fn engine_ids_round_trip() {
        for k in [
            SpeechEngineKind::WebLocal,
            SpeechEngineKind::Mock,
            SpeechEngineKind::AndroidSystem,
        ] {
            assert_eq!(SpeechEngineKind::from_id(k.id()), Some(k));
        }
        assert!(SpeechEngineKind::WebBrowserCloud.is_cloud());
        assert!(SpeechEngineKind::WebLocal.recipient().is_none());
    }
}
