//! Idle cost of following a folder: the old 500 ms poll against waiting for the watcher's wake-up.
//!
//! Both are `#[ignore]`d (they sit idle for a while). Run each as its own process and read the CPU
//! time and wake-ups from the OS:
//!
//! ```text
//! cargo test -p delu-native --release --test idle_cpu poll_every_500ms -- --ignored --nocapture
//! cargo test -p delu-native --release --test idle_cpu wait_for_the_wake_up -- --ignored --nocapture
//! ```
//!
//! (`/usr/bin/time -l` on the test binary gives CPU time and context switches.)

// Reason: a native-only measurement that really waits; it is not core logic and never runs on wasm.
#![allow(clippy::disallowed_methods)]

use std::time::{Duration, Instant};

use delu_native::VaultWatcher;

const IDLE: Duration = Duration::from_secs(30);
const DEBOUNCE: Duration = Duration::from_millis(800);

#[test]
#[ignore = "idles for 30 s; a measurement, not a check"]
fn poll_every_500ms() {
    let dir = tempfile::tempdir().unwrap();
    let w = VaultWatcher::start(dir.path(), DEBOUNCE).unwrap();
    let (start, mut wakeups) = (Instant::now(), 0_u32);
    while start.elapsed() < IDLE {
        std::thread::sleep(Duration::from_millis(500));
        let _ = w.try_next();
        wakeups += 1;
    }
    println!("poll: {wakeups} wake-ups in {IDLE:?}");
}

#[test]
#[ignore = "idles for 30 s; a measurement, not a check"]
fn wait_for_the_wake_up() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let _w = VaultWatcher::start_notifying(dir.path(), DEBOUNCE, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let mut wakeups = 0_u32;
    // Nothing to do until the folder changes: block for the same 30 s.
    while rx.recv_timeout(IDLE).is_ok() {
        wakeups += 1;
    }
    println!("event: {wakeups} wake-ups in {IDLE:?}");
}
