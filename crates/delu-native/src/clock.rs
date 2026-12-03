//! [`SystemClock`]: the system time, for the native app.

use std::time::{SystemTime, UNIX_EPOCH};

use delu_ports::Clock;

/// The system clock, read from [`SystemTime`].
///
/// ```
/// use delu_ports::Clock;
/// assert!(delu_native::SystemClock.now_ms() > 0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(clippy::disallowed_methods, reason = "native clock adapter")]
    fn now_ms(&self) -> i64 {
        to_unix_ms(SystemTime::now())
    }
}

/// Milliseconds since the Unix epoch: negative before it, saturating at the `i64` limits.
pub(crate) fn to_unix_ms(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |ms| -ms),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use delu_ports::Clock;

    use super::{SystemClock, to_unix_ms};

    #[test]
    fn converts_around_the_epoch() {
        assert_eq!(to_unix_ms(UNIX_EPOCH), 0);
        assert_eq!(to_unix_ms(UNIX_EPOCH + Duration::from_millis(1_500)), 1_500);
        assert_eq!(to_unix_ms(UNIX_EPOCH - Duration::from_millis(250)), -250);
    }

    #[test]
    fn system_clock_reads_a_current_time() {
        // 2020-01-01T00:00:00Z. Any real machine's clock is past it.
        assert!(SystemClock.now_ms() > 1_577_836_800_000);
    }
}
