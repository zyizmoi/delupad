//! The drive flush, and the switch that skips it in tests.
//!
//! Every durable write of the engine ends in a flush: `F_FULLFSYNC` on Apple systems, the drive's own
//! cache pushed to its storage (`store::sync_file`). It is the slowest thing a test does, and the drive
//! flushes about 350 files a second whatever the number of tests that ask. A build with the
//! `test-no-flush` feature, which only the dev-dependencies of this crate and of the crates that
//! test against it switch on, skips the system call and nothing else: the write, the rename and the
//! order of the calls stay as they are, and each call is still counted ([`calls`]), so a test that
//! pins "a save flushes the file, then its folder" still fails when a flush is removed.
//!
//! `cargo xtask guard no-test-flush` proves that no app graph (Delupad, the `delu` CLI, any feature set
//! they ship) carries the feature, and that no manifest, script or recipe outside a dev-dependency
//! turns it on. A test that must reach the drive takes [`real`] first.
//!
//! # Examples
//! ```
//! let _drive = delu_doc::flush::real();
//! // From here, in every thread, the flushes of this process reach the drive.
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many [`Real`] guards are alive: while one is, the flushes reach the drive.
static REAL: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Flushes asked for by this thread: full ones, then ordered ones (`store::Flush`).
    static CALLS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// Makes the flushes of this process reach the drive for as long as the guard lives. For the few tests
/// that prove what a power cut leaves (the order of the file, the rename and the folder), one per write path.
#[must_use = "the flushes are skipped again once the guard is dropped"]
pub fn real() -> Real {
    REAL.fetch_add(1, Ordering::SeqCst);
    Real(())
}

/// The guard [`real`] returns.
#[derive(Debug)]
pub struct Real(());

impl Drop for Real {
    fn drop(&mut self) {
        REAL.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The flushes this thread asked for since [`reset_calls`], as (full, ordered): skipped or not.
pub fn calls() -> (usize, usize) {
    let [full, ordered] = CALLS.with(std::cell::Cell::get);
    (full, ordered)
}

/// Starts counting this thread's flushes from zero.
pub fn reset_calls() {
    CALLS.with(|c| c.set([0; 2]));
}

/// Counts a flush of this thread and says whether to skip the system call.
pub(crate) fn skip(ordered: bool) -> bool {
    CALLS.with(|c| {
        let mut n = c.get();
        n[usize::from(ordered)] += 1;
        c.set(n);
    });
    REAL.load(Ordering::SeqCst) == 0
}
