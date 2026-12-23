//! Manifests are read several to a reply (§7.5 "Batched reads"), and a server
//! that bends the reply costs no change and keeps no byte it did not check.

use super::*;

impl World {
    /// The first device writes a note `changes` times over.
    fn history(&mut self, changes: usize) {
        for n in 0..changes {
            self.write(0, "a.md", &format!("line {n}\n"));
            self.round(0).expect("round");
        }
    }

    /// Reads of one blob and of several that reached the server while `f` ran.
    fn reads_in<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, usize, usize) {
        let counts = |w: &Self| {
            let server = w.h.server.lock().unwrap();
            (server.single_reads, server.batch_reads)
        };
        let (single, batch) = counts(self);
        let out = f(self);
        let now = counts(self);
        (out, now.0 - single, now.1 - batch)
    }

    fn bend(&self, bend: Option<Bend>) {
        self.h.server.lock().unwrap().bend = bend;
    }

    /// Every manifest `device` keeps passes its signature check.
    fn assert_kept_are_checked(&self, device: usize) {
        for (_, blob) in self.rows_after(0) {
            let key = format!("sealed/{}/{blob}", self.vault_id);
            if let Some(bytes) =
                futures::executor::block_on(self.devices[device].state.get(&key)).expect("read")
            {
                delu_crypt::verify_change(&bytes, self.vault_id, blob)
                    .unwrap_or_else(|e| panic!("kept unchecked bytes of {blob}: {e}"));
            }
        }
    }
}

#[test]
fn a_new_device_reads_manifests_several_to_a_reply() {
    let mut w = World::new(1);
    w.history(40);
    let new = w.add(0);
    let (round, single, batch) = w.reads_in(|w| w.round(new));
    round.expect("first sync");
    assert_eq!(w.read(new, "a.md"), "line 39\n");
    assert!(batch <= 2, "{batch} batched reads");
    // What is left to read alone: file blobs and the creation's own.
    assert!(single <= 5, "{single} reads of one blob");
}

/// Each try keeps what it read, so a spent allowance only slows a first sync.
#[test]
fn a_first_sync_cut_by_the_allowance_gets_further_each_time() {
    let mut w = World::new(1);
    w.history(40);
    let new = w.add(0);
    w.h.server.lock().unwrap().config.limits.get_blob_per_min = 12;
    let mut tries = 0;
    while let Err(error) = w.round(new) {
        assert!(
            matches!(
                error,
                EngineError::Client(ClientError::Rejected { status: 429, .. })
            ),
            "{error}"
        );
        tries += 1;
        assert!(tries < 8, "no progress");
    }
    assert!(tries >= 2, "the allowance never ran out");
    assert_eq!(w.read(new, "a.md"), "line 39\n");
}

#[test]
fn a_server_that_bends_a_batched_reply_costs_no_change() {
    for bend in [
        Bend::LeaveOut,
        Bend::Repeat,
        Bend::SwapEntries,
        Bend::SwapBytes,
        Bend::Add,
        Bend::Nothing,
        Bend::CutShort,
        Bend::Spoil,
        Bend::AllAbsent,
        Bend::OneByOne,
    ] {
        let mut w = World::new(1);
        w.history(12);
        let new = w.add(0);
        w.bend(Some(bend));
        let (round, single, batch) = w.reads_in(|w| w.round(new));
        // It ends, after no more than one batched read a manifest.
        assert!(batch >= 1, "{bend:?}: the reply was never asked for");
        assert!(
            batch <= 16 && single <= 40,
            "{bend:?}: {batch} and {single}"
        );
        match round {
            // Taken only when nothing is missing from what it read.
            Ok(()) => assert_eq!(w.read(new, "a.md"), "line 11\n", "{bend:?}"),
            Err(error) => assert!(
                matches!(error, EngineError::Client(ClientError::BadResponse)),
                "{bend:?}: {error}"
            ),
        }
        w.assert_kept_are_checked(new);
        w.bend(None);
        w.round(new).expect("an honest server again");
        assert_eq!(w.read(new, "a.md"), "line 11\n", "{bend:?}");
        w.assert_kept_are_checked(new);
    }
}

/// A removal reads the history it has trimmed in batches too, and an entry
/// that does not hold is read alone.
#[test]
fn a_removal_reads_trimmed_history_through_a_bent_reply() {
    let mut w = World::new(2);
    w.history(105);
    w.bend(Some(Bend::Spoil));
    let (removed, single, batch) = w.reads_in(|w| w.remove(0, 1));
    removed.expect("removed");
    assert!(batch >= 1 && single >= 100, "{batch} and {single}");
    w.assert_kept_are_checked(0);
}

/// `cargo test -p delu-sync --test engine_harness -- --ignored --nocapture ten_thousand`
#[test]
#[ignore = "a measurement: minutes, with real waiting"]
#[allow(clippy::disallowed_methods, reason = "it times real waiting")]
fn first_sync_of_ten_thousand_changes() {
    let mut w = World::new(1);
    {
        let mut server = w.h.server.lock().unwrap();
        server.config.limits.put_per_min = u32::MAX;
        server.config.limits.changes_per_min = u32::MAX;
        server.config.limits.get_blob_per_min = u32::MAX;
        server.config.limits.get_blob_bytes_per_min = u32::MAX;
    }
    w.history(10_000);
    let new = w.add(0);
    for delay in [0, 30] {
        let new = if delay == 0 { new } else { w.add(0) };
        w.h.server.lock().unwrap().delay = Some(std::time::Duration::from_millis(delay));
        let requests = w.h.requests();
        let start = std::time::Instant::now();
        w.round(new).expect("first sync");
        println!(
            "first sync of 10,000 changes, {delay} ms a request: {:.1} s, {} requests",
            start.elapsed().as_secs_f64(),
            w.h.requests() - requests
        );
        w.h.server.lock().unwrap().delay = None;
    }
}
