//! Memory and time of `merge_logs` on a large log (CONSTITUTION article 1 and 4). Ignored by
//! default; run `cargo test -p delu-annot --test merge_cost -- --ignored --nocapture` to print the
//! numbers. Heap counts come from dhat's heap profiler in testing mode, so this file needs no
//! `unsafe`, and the crate keeps `#![forbid(unsafe_code)]`.
#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::disallowed_methods, // Instant::now: a native-only measurement, not core logic
)]

use std::time::Instant;

use delu_annot::{Event, State, merge_logs, to_jsonl};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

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
    // Build the inputs before profiling starts. dhat counts only the allocations made while the
    // profiler runs, so `max_bytes` below is what the merge needs on top of its two inputs.
    let (a, b) = (log(0..20_000), log(10_000..30_000));
    let input_bytes = a.len() + b.len();
    let _profiler = dhat::Profiler::builder().testing().build();
    let t = Instant::now();
    let m = merge_logs(&a, &b).unwrap();
    let dt = t.elapsed();
    let stats = dhat::HeapStats::get();

    // Ids 0..20k and 10k..30k overlap on 10k, so the merge keeps 30k distinct events.
    assert_eq!(m.lines().count(), 30_000);
    // The merge is linear in its input: it measured about 2.0x the input bytes. dhat counts
    // requested sizes, not allocator overhead, so the figure is stable for a given toolchain. A
    // second copy of the inputs would push it past 3x, so 2.5x fails on that kind of regression.
    assert!(
        stats.max_bytes * 2 <= input_bytes * 5,
        "peak extra {} bytes is over 2.5x the {} input bytes",
        stats.max_bytes,
        input_bytes
    );
    eprintln!(
        "MERGE-COST lines={} out_bytes={} input_bytes={} time_ms={} peak_extra_bytes={} total_alloc_bytes={}",
        m.lines().count(),
        m.len(),
        input_bytes,
        dt.as_millis(),
        stats.max_bytes,
        stats.total_bytes
    );
}
