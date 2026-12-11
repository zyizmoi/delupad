//! Real time and ids for the reader, injected so the core crates stay clock-free.

use delu_ports::{Clock, IdGen, ulid};

/// Wall-clock time: `web_time` is std on native and `Date.now` on wasm32.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SysClock;

#[cfg(test)]
thread_local! {
    /// A test-held stand-in for wall time in [`now_ms`]: a reader run's cards are stamped
    /// with it and the margin reads a card's age from it, so a test can pin both to one
    /// instant and a freshness window cannot expire mid-assert on a slow machine.
    static HELD_NOW: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

/// Unix milliseconds now (0 if the clock is before 1970).
pub(crate) fn now_ms() -> u64 {
    #[cfg(test)]
    if let Some(at) = HELD_NOW.get() {
        return at;
    }
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Test-only: pin [`now_ms`] at `at` until [`release_now_ms`].
#[cfg(test)]
pub(crate) fn hold_now_ms(at: u64) {
    HELD_NOW.set(Some(at));
}

/// Test-only: return [`now_ms`] to wall time.
#[cfg(test)]
pub(crate) fn release_now_ms() {
    HELD_NOW.set(None);
}

impl Clock for SysClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(now_ms()).unwrap_or(i64::MAX)
    }
}

/// ULIDs from the clock and a random UUID (the entropy source the app already has).
///
/// Monotonic within the process: ids made in the same millisecond still sort in the order they were
/// made. The annotation log folds events by (time, event id), so a random tail would put two events
/// of one millisecond (a detach and the reattach after it) in a random order.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct UlidIds;

/// The last (millisecond, entropy) handed out.
static LAST_ID: std::sync::Mutex<(u64, u128)> = std::sync::Mutex::new((0, 0));

impl IdGen for UlidIds {
    fn new_id(&self) -> String {
        // 64 of the 80 entropy bits are random; the top 16 stay free so a run of ids in one
        // millisecond can count up without wrapping
        let fresh = uuid::Uuid::new_v4().as_u128() >> 64;
        let mut last = LAST_ID
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = now_ms();
        *last = if now > last.0 {
            (now, fresh)
        } else {
            (last.0, last.1 + 1)
        };
        ulid(last.0, last.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_ulids() {
        let g = UlidIds;
        let (a, b) = (g.new_id(), g.new_id());
        assert_eq!(a.len(), 26);
        assert_ne!(a, b);
    }

    #[test]
    fn ids_made_in_one_millisecond_sort_in_the_order_made() {
        let g = UlidIds;
        let ids: Vec<String> = (0..2000).map(|_| g.new_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn clock_is_after_2020() {
        assert!(SysClock.now_ms() > 1_577_836_800_000);
    }
}
