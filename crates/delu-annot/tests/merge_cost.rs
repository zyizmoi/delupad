//! Cost of `merge_logs` on a large log (CONSTITUTION articles 1 and 4). Ignored by default; run
//! `cargo test -p delu-annot --test merge_cost -- --ignored --nocapture` to print the numbers.
#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    unsafe_code,
    clippy::disallowed_methods, // Instant::now: a native-only measurement, not core logic
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use delu_annot::{Event, State, merge_logs, to_jsonl};

struct Counting;
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards every call to the system allocator and only keeps counters on the side.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let cur = CURRENT.fetch_add(l.size(), Ordering::Relaxed) + l.size();
        PEAK.fetch_max(cur, Ordering::Relaxed);
        TOTAL.fetch_add(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        CURRENT.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

fn log(range: std::ops::Range<i64>) -> String {
    let evs: Vec<Event> = range
        .map(|i| Event::StateChanged {
            event_id: format!("e{i:06}").into(),
            at: i,
            id: "a".into(),
            state: State::Pinned,
        })
        .collect();
    to_jsonl(&evs).unwrap()
}

#[test]
#[ignore = "measurement, not a check"]
fn merge_cost_20k_plus_20k_lines() {
    let (a, b) = (log(0..20_000), log(10_000..30_000));
    let base = CURRENT.load(Ordering::Relaxed);
    PEAK.store(base, Ordering::Relaxed);
    TOTAL.store(0, Ordering::Relaxed);
    let t = Instant::now();
    let m = merge_logs(&a, &b).unwrap();
    let dt = t.elapsed();
    eprintln!(
        "MERGE-COST lines={} out_bytes={} time_ms={} peak_extra_bytes={} total_alloc_bytes={}",
        m.lines().count(),
        m.len(),
        dt.as_millis(),
        PEAK.load(Ordering::Relaxed) - base,
        TOTAL.load(Ordering::Relaxed)
    );
}
