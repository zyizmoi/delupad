//! delu: when a touch happened: `MotionEvent`'s own time, not the time the app got to it. Two
//! moves handled back to back after a frame would otherwise look microseconds apart, and the
//! finger's speed at release, which sets how far a flick goes, came out too high. Android's
//! `VelocityTracker` reads the same event times. Plain Rust, tested on the development machine.

use std::time::{Duration, Instant};

/// Places `MotionEvent` times (nanoseconds on the system's uptime clock) on [`Instant`]'s, from
/// each gesture's first event.
#[derive(Clone, Copy, Default)]
pub(crate) struct TouchClock {
    first: Option<(Instant, i64)>,
}

impl TouchClock {
    /// The time of an event stamped `event_ns` and handled at `now`; `starts` marks the first
    /// event of a gesture.
    pub(crate) fn time(&mut self, event_ns: i64, starts: bool, now: Instant) -> Instant {
        if !starts && let Some((at, first_ns)) = self.first {
            let since = u64::try_from(event_ns.saturating_sub(first_ns)).unwrap_or(0);
            return at.checked_add(Duration::from_nanos(since)).unwrap_or(now);
        }
        self.first = Some((now, event_ns));
        now
    }
}

#[cfg(test)]
mod tests {
    use super::TouchClock;
    use std::time::{Duration, Instant};

    #[test]
    fn events_handled_back_to_back_keep_their_own_spacing() {
        let mut clock = TouchClock::default();
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(clock.time(5_000_000_000, true, now), now);
        // Both moves reach the app together, one frame late.
        let first = clock.time(5_008_000_000, false, now + ms(30));
        let second = clock.time(5_016_000_000, false, now + ms(30));
        assert_eq!(first, now + ms(8));
        assert_eq!(second.duration_since(first), ms(8));
        // The next gesture starts from when it is handled.
        assert_eq!(clock.time(9_000_000_000, true, now + ms(500)), now + ms(500));
    }
}
