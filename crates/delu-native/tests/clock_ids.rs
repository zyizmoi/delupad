//! Integration tests for the native clock and ID adapters.

use std::collections::HashSet;
use std::time::Duration;

use delu_native::{SystemClock, UlidGen};
use delu_ports::{Clock, IdGen};

const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The millisecond time in the first ten characters of a ULID.
fn time_of(id: &str) -> u64 {
    let value = id.chars().fold(0u128, |acc, c| {
        let digit = CROCKFORD
            .find(c)
            .and_then(|i| u128::try_from(i).ok())
            .expect("Crockford digit");
        acc * 32 + digit
    });
    u64::try_from(value >> 80).expect("48-bit time")
}

#[test]
fn ids_are_26_crockford_characters() {
    for _ in 0..100 {
        let id = UlidGen.new_id();
        assert_eq!(id.len(), 26, "{id}");
        assert!(id.chars().all(|c| CROCKFORD.contains(c)), "{id}");
    }
}

#[test]
fn ids_are_unique() {
    let ids: HashSet<String> = (0..5_000).map(|_| UlidGen.new_id()).collect();
    assert_eq!(ids.len(), 5_000);
}

#[test]
fn id_time_is_the_system_time() {
    let before = SystemClock.now_ms();
    let id = UlidGen.new_id();
    let after = SystemClock.now_ms();
    let t = i64::try_from(time_of(&id)).expect("fits i64");
    assert!(before <= t && t <= after, "{before} <= {t} <= {after}");
}

#[test]
fn later_ids_sort_after_earlier_ones() {
    let first = UlidGen.new_id();
    std::thread::sleep(Duration::from_millis(3));
    let second = UlidGen.new_id();
    assert!(first < second, "{first} < {second}");
}

#[test]
fn try_new_id_succeeds_with_os_entropy() {
    let id = UlidGen::new().try_new_id().expect("entropy");
    assert_eq!(id.len(), 26);
}

#[test]
fn system_clock_is_plausible_and_does_not_run_backwards_by_much() {
    let a = SystemClock.now_ms();
    let b = SystemClock.now_ms();
    assert!(a > 1_577_836_800_000);
    assert!(b >= a - 1_000);
}
