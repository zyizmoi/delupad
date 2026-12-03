//! Real time and ids for the reader, injected so the core crates stay clock-free.

use delu_ports::{Clock, IdGen, ulid};

/// Wall-clock time: `web_time` is std on native and `Date.now` on wasm32.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SysClock;

/// Unix milliseconds now (0 if the clock is before 1970).
pub(crate) fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Clock for SysClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(now_ms()).unwrap_or(i64::MAX)
    }
}

/// ULIDs from the clock and a random UUID (the entropy source the app already has).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct UlidIds;

impl IdGen for UlidIds {
    fn new_id(&self) -> String {
        ulid(now_ms(), uuid::Uuid::new_v4().as_u128())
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
    fn clock_is_after_2020() {
        assert!(SysClock.now_ms() > 1_577_836_800_000);
    }
}
