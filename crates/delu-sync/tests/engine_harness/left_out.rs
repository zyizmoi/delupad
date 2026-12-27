//! What sync could not read (§7.2): a version left out of the shared list is
//! named there until a device that holds it has merged it, and a device whose
//! copy is a named version keeps both.

use std::collections::BTreeSet;
use std::sync::atomic::AtomicUsize;

use delu_crypt::{HistoryRoot, seal_key_record, signing_public_bytes};
use delu_sync::engine::RoundReport;
use delu_sync::graph::KeyTrust;

use super::*;

/// A round of `device` on `vault`, which stands in for its own, with room for
/// `writes` writes of its state.
fn round_on<V: Vault + Sync>(
    w: &mut World,
    device: usize,
    vault: &V,
    writes: usize,
) -> Result<RoundReport, EngineError> {
    w.h.wait_a_minute();
    let session = w.session(device);
    let mut rng = w.rng();
    let kept = &w.devices[device];
    let state = Stops {
        inner: &kept.state,
        left: AtomicUsize::new(writes),
    };
    let mut engine = SyncEngine::new(
        &w.h.http,
        &kept.secrets,
        vault,
        &state,
        &w.h.clock,
        &mut rng,
        RecordingHistory::default(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        },
        session,
        false,
    );
    futures::executor::block_on(engine.sync_round())
}

/// The first two devices change the line of `path` and send at once: two
/// heads.
fn clash(w: &mut World, path: &str) {
    w.write(0, path, "from the laptop\n");
    w.write(1, path, "from the phone\n");
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
}

/// A round joins two versions before a removal. A full server refuses what
/// that round would send, and the removal does not wait for it.
#[test]
fn a_device_is_removed_from_a_full_server_with_two_versions_waiting() {
    let mut w = World::new(3);
    w.write(0, "a.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    clash(&mut w, "a.md");
    w.h.set_full(true);
    let gone = w.removed(2);
    w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    })
    .expect("removed");
    assert_eq!(w.server_epoch(), 2);

    // Both texts are still there once the server has room.
    w.h.set_full(false);
    for device in [0, 1, 0, 1] {
        w.round(device).expect("settles");
    }
    for device in [0, 1] {
        let all = w.all_of(device);
        assert!(
            all.contains("from the laptop") && all.contains("from the phone"),
            "{all:?}"
        );
    }
}

/// The third device merges two heads while the file is being typed in, so it
/// writes neither side. What it publishes must not lose one of them.
#[test]
fn a_clash_in_a_file_being_typed_in_drops_neither_side() {
    let mut w = World::new(3);
    w.write(0, "a.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    clash(&mut w, "a.md");
    let typing = TypingVault {
        inner: w.devices[2].vault.clone(),
        armed: Arc::new(AtomicBool::new(true)),
    };
    let report = round_on(&mut w, 2, &typing, usize::MAX).expect("round");
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.md"),
        "{report:?}"
    );
    for device in [0, 1, 2, 0, 1, 2] {
        w.round(device).expect("settles");
    }
    assert!(w.all_of(0).contains("from the laptop"), "{:?}", w.all_of(0));
    assert!(w.all_of(1).contains("from the phone"), "{:?}", w.all_of(1));
}

/// The same where one head renamed the note and put a new one at its old name: the other head
/// has the edit under that name, and what the merge publishes must still name it.
#[test]
fn an_edit_of_a_renamed_note_is_not_dropped_by_a_merge_that_skips_it() {
    let mut w = World::new(3);
    w.ballast();
    w.write(0, "one.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let name = |name| VaultPath::new(name).expect("a path");
    let disk = &w.devices[0].vault;
    futures::executor::block_on(disk.rename(&name("one.md"), &name("a.md"))).expect("renamed");
    w.write(0, "one.md", "another note\n");
    w.write(1, "one.md", "start\nfrom the phone\n");
    let shared = w.last_seq();
    w.round(0).expect("sends");
    let rows: Vec<_> = w.rows_after(shared).iter().map(|(_, id)| *id).collect();
    w.h.server.lock().unwrap().hidden_rows = rows;
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
    let typing = TypingVault {
        inner: w.devices[2].vault.clone(),
        armed: Arc::new(AtomicBool::new(true)),
    };
    let report = round_on(&mut w, 2, &typing, usize::MAX).expect("round");
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.md"),
        "{report:?}"
    );
    for device in [0, 1, 2, 0, 1, 2] {
        w.round(device).expect("settles");
    }
    for device in 0..3 {
        let all = w.all_of(device);
        assert!(all.contains("from the phone"), "device {device}: {all:?}");
    }
}

/// A restore after a paused mass delete cannot fetch a picture the server
/// lost. That is not the person deleting it.
#[test]
fn a_file_restore_could_not_fetch_is_not_deleted_elsewhere() {
    let mut w = World::new(2);
    let path = "assets/pic.png";
    w.ballast();
    seed(&w.devices[0].vault, path, &[0xff, 1]);
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    w.server_loses(1, path);
    for gone in files_in(&w.devices[0].vault) {
        let gone = VaultPath::new(gone).expect("a path");
        futures::executor::block_on(w.devices[0].vault.remove(&gone)).expect("removed");
    }
    assert!(matches!(
        w.round(0),
        Err(EngineError::MassDeletePaused { .. })
    ));
    w.with(0, |e| futures::executor::block_on(e.restore_from_base()))
        .expect("restored");
    w.round(0).expect("syncs on");
    w.round(1).expect("reads");
    assert_eq!(
        read(&w.devices[1].vault, path),
        Some(vec![0xff, 1]),
        "the only copy was deleted"
    );
}

/// Syncs every device a few times over. A round may stop on a lost file.
fn settle(w: &mut World, devices: &[usize]) {
    for _ in 0..3 {
        for device in devices {
            let _ = w.round(*device);
        }
    }
}

/// A file the laptop has at "first", and the phone and the tablet at
/// "second", which the server then loses. Removing the phone leaves the tablet
/// as the only holder.
fn lost_newer_version() -> World {
    let mut w = World::new(3);
    w.ballast();
    w.write(0, "top.md", "first\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(1, "top.md", "second\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.server_loses(2, "top.md");
    w
}

/// The server lost the third version of a file, and the tablet holds the
/// second. The history a removal starts keeps the first and names both later
/// ones, so the tablet keeps its text.
#[test]
fn a_version_before_the_lost_one_is_not_replaced() {
    let mut w = World::new(4);
    w.ballast();
    w.write(0, "top.md", "first\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.write(1, "top.md", "second\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.write(1, "top.md", "third\n");
    w.round(1).expect("sends");
    w.server_loses(1, "top.md");
    w.remove(0, 3).expect("removed");
    assert_eq!(w.read(0, "top.md"), "first\n");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("second"), "{:?}", w.all_of(2));
}

/// The same where the remover has dropped the changes before a summary: what
/// is behind cannot be told, so the entry stays and nobody's text is replaced.
#[test]
fn a_new_history_keeps_an_entry_whose_past_it_cannot_tell() {
    let mut w = World::new(4);
    w.ballast();
    w.write(0, "top.md", "first\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.write(1, "top.md", "second\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.write(1, "top.md", "third\n");
    w.round(1).expect("sends");
    // A device added by the phone: its list comes in a summary.
    let added = w.add(1);
    w.round(added).expect("reads");
    w.round(1).expect("settles");
    w.server_loses(1, "top.md");
    w.remove(0, 3).expect("removed");
    let _ = w.round(2);
    assert_eq!(w.read(2, "top.md"), "second\n");
}

/// Each history a removal starts carries what the ones before left out, and so
/// does a summary written between them.
#[test]
fn three_removals_and_a_summary_still_name_what_the_first_left_out() {
    let mut w = World::new(6);
    w.ballast();
    for device in 0..6 {
        w.round(device).expect("shared");
    }
    w.write(1, "new.md", "only the phone and tablet have this\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.server_loses(2, "new.md");
    w.remove(0, 1).expect("removed");
    let added = w.add(0);
    w.round(added).expect("reads");
    w.round(0).expect("settles");
    w.remove(0, 3).expect("removed again");
    w.remove(0, 4).expect("and again");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("only the phone"), "{:?}", w.all_of(2));
    settle(&mut w, &[2, 0]);
    assert!(w.all_of(0).contains("only the phone"), "{:?}", w.all_of(0));
}

/// Merge and sync builds its history from the server alone. What it has found
/// missing before is named there too.
#[test]
fn merge_and_sync_names_what_it_could_not_read() {
    let mut w = World::new(3);
    w.ballast();
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(2, "new.md", "only the tablet has this\n");
    w.round(2).expect("sends");
    w.server_loses(2, "new.md");
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.h.restore(&fork);
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("removes the phone again");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("only the tablet"), "{:?}", w.all_of(2));
}

/// Two heads, the first device's first in the merge: it sends first, so it is
/// the one that sees both, and its change has the smaller id.
fn clash_seen_first() -> World {
    for skip in 0..32 {
        let mut w = World::new(2);
        w.write(0, "a.md", "start\n");
        for device in [0, 1] {
            w.round(device).expect("shared");
        }
        w.seeds += skip;
        clash(&mut w, "a.md");
        let head = |device| w.saved_state(device)["head"].as_str().map(str::to_owned);
        if head(0) < head(1) {
            return w;
        }
    }
    panic!("no order with the first device's change first");
}

/// Both sides of a clash are lost when it is merged, and the first comes back
/// later. The other writer's text is not replaced by it.
#[test]
fn a_clash_with_both_sides_lost_replaces_neither() {
    let mut w = clash_seen_first();
    let blobs: Vec<BlobId> = [0, 1]
        .iter()
        .map(|device| {
            w.saved_state(*device)["snapshot"]["a.md"]["b"][0]
                .as_str()
                .expect("a chunk")
                .parse()
                .expect("an id")
        })
        .collect();
    {
        let mut server = w.h.server.lock().unwrap();
        server.bend = Some(Bend::Gone([blobs[0], blobs[1]]));
        server.served.extend(blobs.iter().map(|blob| (*blob, None)));
    }
    let _ = w.round(0);
    {
        let mut server = w.h.server.lock().unwrap();
        server.bend = None;
        server.served.clear();
    }
    settle(&mut w, &[1, 0]);
    assert!(w.all_of(0).contains("from the laptop"), "{:?}", w.all_of(0));
    assert!(w.all_of(1).contains("from the phone"), "{:?}", w.all_of(1));
}

/// One side of two heads deletes a file, the other edits it, and the edit is
/// lost. The deletion does not take the edit off the device that made it.
#[test]
fn a_lost_edit_is_not_deleted_by_the_other_side() {
    for editor in [0, 1] {
        let mut w = World::new(3);
        w.ballast();
        w.write(0, "a.md", "start\n");
        for device in [0, 1, 2] {
            w.round(device).expect("shared");
        }
        let gone = VaultPath::new("a.md").expect("a path");
        futures::executor::block_on(w.devices[1 - editor].vault.remove(&gone)).expect("removed");
        w.write(editor, "a.md", "edited\n");
        w.round(0).expect("sends");
        let first = w.rows_after(0).last().expect("a row").1;
        w.h.server.lock().unwrap().hidden_rows.push(first);
        w.round(1).expect("sends beside it");
        w.h.server.lock().unwrap().hidden_rows.clear();
        w.server_loses(editor, "a.md");
        // The third device cannot read the edit: it keeps what it has, and
        // takes no deletion.
        w.round(2).expect("merges");
        assert!(
            read(&w.devices[2].vault, "a.md").is_some(),
            "editor {editor}"
        );
        settle(&mut w, &[2, 0, 1]);
        assert_eq!(w.read(editor, "a.md"), "edited\n", "editor {editor}");
    }
}

/// A file whose newest version cannot be read is not written over: the edit
/// made here waits.
#[test]
fn an_edit_waits_for_a_version_that_cannot_be_read() {
    let mut w = World::new(2);
    w.write(0, "a.md", "start\n");
    for device in [0, 1] {
        w.round(device).expect("shared");
    }
    w.write(1, "a.md", "from the phone\n");
    w.round(1).expect("sends");
    w.server_loses(1, "a.md");
    w.write(0, "a.md", "from the laptop\n");
    let since = w.last_seq();
    settle(&mut w, &[0, 1]);
    assert_eq!(w.read(0, "a.md"), "from the laptop\n");
    assert_eq!(w.read(1, "a.md"), "from the phone\n");
    assert_eq!(w.last_seq(), since, "sent over what could not be read");
}

/// The remover, who never read the newer version, edits the file and sends it.
/// The name stays until a device that holds that version has merged it.
#[test]
fn a_later_edit_keeps_the_name() {
    let mut w = lost_newer_version();
    w.remove(0, 1).expect("removed");
    w.write(0, "top.md", "first\nlater\n");
    w.round(0).expect("sends");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("second"), "{:?}", w.all_of(2));
    settle(&mut w, &[2, 0]);
    assert!(w.all_of(0).contains("second"), "{:?}", w.all_of(0));
}

/// A base entry whose text is lost is still its note: theirs is not a second one of the name.
#[test]
fn a_dropped_base_keeps_the_note() {
    let mut w = lost_newer_version();
    w.remove(0, 1).expect("removed");
    settle(&mut w, &[2, 0]);
    let files = files_in(&w.devices[0].vault);
    assert_eq!(files_in(&w.devices[2].vault), files);
    assert!(!files.iter().any(|path| path.contains(" (2)")), "{files:?}");
}

/// A new name given elsewhere is not followed: after a removal the history was not seen, so a
/// person finds the old name beside the new one, and no text is lost.
#[test]
fn a_dropped_base_moved_elsewhere_stays_as_two_notes() {
    let mut w = lost_newer_version();
    w.remove(0, 1).expect("removed");
    let name = |name| VaultPath::new(name).expect("a path");
    futures::executor::block_on(
        w.devices[0]
            .vault
            .rename(&name("top.md"), &name("renamed.md")),
    )
    .expect("renamed");
    w.round(0).expect("sends");
    settle(&mut w, &[2, 0]);
    let files = files_in(&w.devices[0].vault);
    assert_eq!(files_in(&w.devices[2].vault), files);
    for name in ["top.md", "renamed.md"] {
        assert!(files.iter().any(|path| path == name), "{files:?}");
    }
    assert!(w.all_of(0).contains("second"), "{:?}", w.all_of(0));
}

/// The record of what was left out moves with a new spelling too.
#[test]
fn a_dropped_base_follows_new_capitals() {
    let mut w = lost_newer_version();
    w.remove(0, 1).expect("removed");
    let name = |name| VaultPath::new(name).expect("a path");
    futures::executor::block_on(w.devices[0].vault.rename(&name("top.md"), &name("Top.md")))
        .expect("renamed");
    w.round(0).expect("sends");
    settle(&mut w, &[2, 0]);
    assert!(w.all_of(2).contains("second"), "{:?}", w.all_of(2));
}

/// Deleting the older version a new history kept is not deleting the newer
/// one: whoever holds it sends it again.
#[test]
fn deleting_the_older_version_does_not_delete_the_lost_one() {
    let mut w = lost_newer_version();
    w.remove(0, 1).expect("removed");
    let gone = VaultPath::new("top.md").expect("a path");
    futures::executor::block_on(w.devices[0].vault.remove(&gone)).expect("removed");
    w.round(0).expect("sends");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("second"), "{:?}", w.all_of(2));
    settle(&mut w, &[2, 0]);
    assert!(w.all_of(0).contains("second"), "{:?}", w.all_of(0));
}

/// A state store that takes `left` more writes and then fails, as a device
/// that stops in the middle of a round.
struct Stops<'s> {
    inner: &'s MemorySyncStateStore,
    left: AtomicUsize,
}

impl Stops<'_> {
    fn take_one(&self) -> Result<(), PortError> {
        self.left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .map(drop)
            .map_err(|_| PortError::Io("stopped".into()))
    }
}

impl SyncStateStore for Stops<'_> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.inner.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        match self.take_one() {
            Ok(()) => self.inner.put(key, bytes),
            Err(error) => Box::pin(async { Err(error) }),
        }
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        match self.take_one() {
            Ok(()) => self.inner.delete(key),
            Err(error) => Box::pin(async { Err(error) }),
        }
    }
}

/// What the tablet and then the laptop must end with, whatever cut the round
/// in which the tablet follows the removal and keeps both texts.
fn keeps_both_after(w: &mut World, cut: &str) {
    settle(w, &[2, 0]);
    for device in [0, 2] {
        assert!(
            w.all_of(device).contains("second"),
            "{cut}: device {device} {:?}",
            w.all_of(device)
        );
    }
}

/// The round in which a holder merges a named version, stopped at each of its
/// writes: before the push, after merging, and with its change sealed.
#[test]
fn a_round_cut_off_at_each_step_loses_no_named_version() {
    let mut done = false;
    let mut writes = 0;
    while !done {
        let mut w = lost_newer_version();
        w.remove(0, 1).expect("removed");
        w.write(0, "top.md", "first\nlater\n");
        w.round(0).expect("sends");
        let vault = w.devices[2].vault.clone();
        done = round_on(&mut w, 2, &vault, writes).is_ok();
        keeps_both_after(&mut w, &format!("after {writes} writes"));
        writes += 1;
    }
    assert!(writes > 5, "nothing was cut: {writes}");
    for lost_reply in [false, true] {
        let mut w = lost_newer_version();
        w.remove(0, 1).expect("removed");
        if lost_reply {
            w.h.server.lock().unwrap().lose_manifest_reply = true;
        } else {
            w.h.arm_manifest_failure();
        }
        let _ = w.round(2);
        keeps_both_after(&mut w, &format!("lost reply {lost_reply}"));
    }
}

/// Merge and sync cut off after its record landed: the next press reads that
/// record, signed here, and the removal still counts as the person's own.
#[test]
fn merge_and_sync_cut_off_after_its_removal_still_bars() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(2).expect("the tablet hears of it");
    w.h.restore(&fork);
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.h.server.lock().unwrap().lose_removal_reply = true;
    assert!(w.merge(2).is_err(), "the reply was lost");
    w.merge(2).expect("pressed again");
    assert_eq!(w.server_epoch(), 2);
    w.h.restore(&fork);
    w.remove(1, 0)
        .expect("on the fork the phone removes the laptop");
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    let took = w.merge(2).is_ok();
    assert!(!took, "the tablet took the removed phone's key");
}

/// A record says who signed it; only its signature proves it. One that names
/// this device without it is a removal heard of.
#[test]
fn a_record_without_this_devices_signature_is_only_heard_of() {
    let mut w = World::new(2);
    let session = w.session(0);
    let root = HistoryRoot {
        blob_id: BlobId::from_bytes([5; 16]),
        hash: [6; 32],
    };
    let mut rng = w.rng();
    let mut bytes = seal_key_record(
        &mut rng,
        w.vault_id,
        &session.identity.signing,
        &session.vault_key,
        &VaultKey::from_bytes([2; 32]),
        2,
        [0; 32],
        &session.recovery_public,
        root,
        &[],
        &[[8; 16]],
    )
    .expect("sealed");
    let own = signing_public_bytes(&session.identity.signing);
    let made = |bytes: &[u8]| {
        let mut trust = KeyTrust::default();
        trust.take(&KeyRecord::parse(bytes).expect("parses"), w.vault_id, &own);
        assert_eq!(trust.removed, BTreeSet::from([[8; 16]]));
        trust.made
    };
    assert_eq!(made(&bytes), BTreeSet::from([[8; 16]]));
    *bytes.last_mut().expect("a signature") ^= 1;
    assert_eq!(made(&bytes), BTreeSet::new());
}

fn respell(vault: &MemoryVault, to: &str) {
    futures::executor::block_on(vault.rename(
        &VaultPath::new("trial.md").expect("a path"),
        &VaultPath::new(to).expect("a path"),
    ))
    .expect("renamed");
}

/// Neither device saw the other's change before sending its own: the server holds two heads,
/// merged by the next device to look.
#[test]
fn new_spellings_published_at_once_settle_without_a_bounce() {
    let mut w = World::new(3);
    w.write(0, "trial.md", "one\ntwo\nthree\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    respell(&w.devices[0].vault, "Trial.md");
    respell(&w.devices[1].vault, "TRIAL.md");
    w.write(1, "TRIAL.md", "one\ntwo\nedited\n");
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
    for device in [2, 0, 1, 2] {
        w.round(device).expect("merges");
    }
    let since = w.last_seq();
    for device in [0, 1, 2] {
        w.round(device).expect("nothing to do");
    }
    assert_eq!(w.last_seq(), since, "the spellings bounced");
    let name = files_in(&w.devices[0].vault);
    assert_eq!(name.len(), 1, "{name:?}");
    for device in [0, 1, 2] {
        assert_eq!(files_in(&w.devices[device].vault), name);
        assert_eq!(w.read(device, &name[0]), "one\ntwo\nedited\n");
    }
}

const MINE: &str = "alpha\n\nbeta\n\ngamma\n\ndelta\n";
const OTHER: &str = "other one\n\nother two\n";
const ADDED: &str = "alpha\n\nbeta\n\ngamma\n\ndelta\n\ntyped\n";

/// Device 2 adds a line to `top.md` and has not sent it. Device 0 makes `names` of the
/// library, and removes device 1: the history device 2 meets then was not seen, and its
/// files are matched by path. Gives device 2's notes after all have synced.
fn another_note_at_its_name(change: impl Fn(&mut World)) -> BTreeMap<String, String> {
    let mut w = World::new(3);
    w.ballast();
    w.write(0, "top.md", MINE);
    w.write(0, "side.md", OTHER);
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(2, "top.md", ADDED);
    change(&mut w);
    w.remove(0, 1).expect("removed");
    settle(&mut w, &[2, 0]);
    files_in(&w.devices[2].vault)
        .into_iter()
        .filter(|path| !path.starts_with("still"))
        .map(|path| {
            let text = w.read(2, &path);
            (path, text)
        })
        .collect()
}

fn moved(w: &World, from: &str, to: &str) {
    let name = |name| VaultPath::new(name).expect("a path");
    futures::executor::block_on(w.devices[0].vault.rename(&name(from), &name(to)))
        .expect("renamed");
}

fn held(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

/// Their list has our note at another path: the line goes with it.
#[test]
fn a_line_follows_its_note_where_another_took_its_name() {
    let files = another_note_at_its_name(|w| {
        moved(w, "top.md", "aside.md");
        moved(w, "side.md", "top.md");
        w.round(0).expect("sends");
    });
    assert_eq!(files, held(&[("aside.md", ADDED), ("top.md", OTHER)]));
}

/// This device synced both notes, so they are two: ours is numbered.
#[test]
fn two_known_notes_of_one_name_both_stay() {
    let files = another_note_at_its_name(|w| {
        super::super::remove(&w.devices[0].vault, "top.md");
        moved(w, "side.md", "top.md");
        w.round(0).expect("sends");
    });
    assert_eq!(files, held(&[("top (2).md", ADDED), ("top.md", OTHER)]));
}

/// Nothing is known of a note made anew at our name, so it is one file by path. The old text
/// is no ancestor of it, so both texts stand whole, marked.
#[test]
fn a_note_made_anew_at_its_name_is_never_merged_unsaid() {
    let files = another_note_at_its_name(|w| {
        super::super::remove(&w.devices[0].vault, "top.md");
        w.round(0).expect("sends the deletion");
        w.write(0, "top.md", OTHER);
        w.round(0).expect("sends");
    });
    let both = &files["top.md"];
    assert!(both.contains(ADDED) && both.contains(OTHER), "{both:?}");
    assert!(both.contains("<!-- delu-clash -->"), "{both:?}");
}

/// Runs `first`'s round, then `second`'s without sight of what it sent.
fn beside(w: &mut World, first: usize, second: usize) {
    let key = format!("state/{}", w.vault_id);
    let cursor = w.saved_state(second)["cursor"].clone();
    let since = w.last_seq();
    w.round(first).expect("sends");
    let rows: Vec<_> = w.rows_after(since).iter().map(|(_, id)| *id).collect();
    let sent = rows.len();
    w.h.server.lock().unwrap().hidden_rows = rows;
    w.round(second).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
    if w.rows_after(since).len() == sent {
        let mut state = w.saved_state(second);
        state["cursor"] = cursor;
        let bytes = serde_json::to_vec(&state).expect("state encodes");
        let put = w.devices[second].state.put(&key, &bytes);
        futures::executor::block_on(put).expect("state saves");
    }
}

/// The device that deleted the note brings it back with the merged text, which it uploads: it is
/// still that note, or the other device's merge and this one would keep it twice.
#[test]
fn an_edit_on_two_devices_and_a_delete_on_a_third_make_one_note() {
    let mut w = World::new(3);
    w.ballast();
    w.write(0, "one.md", "start\n");
    for device in [0, 1, 2, 0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(0, "one.md", "start\nfrom the laptop\n");
    let gone = VaultPath::new("one.md").expect("a path");
    futures::executor::block_on(w.devices[2].vault.remove(&gone)).expect("removed");
    w.write(1, "one.md", "start\nfrom the phone\n");
    beside(&mut w, 0, 1);
    beside(&mut w, 2, 0);
    for device in [0, 1, 2, 0, 1, 2, 0, 1, 2] {
        w.round(device).expect("settles");
        let files = files_in(&w.devices[device].vault);
        assert!(
            !files.iter().any(|path| path == "one (2).md"),
            "device {device}: {files:?}"
        );
    }
}

/// Two devices swap, delete, move and edit; the third merges and cannot write the edited note
/// under the name the merge gives it. The list it publishes still has the edit there.
#[test]
fn an_edit_is_published_under_the_name_a_merge_gives_it_though_this_disk_refused_it() {
    // The merge numbers the note moved to a taken name, which the order of the two sends sets.
    const HELD: &str = "dir/trial (2).md";
    let mut w = World::new(3);
    w.ballast();
    w.write(0, "dir/second.md", "second\n");
    w.write(0, "dir/trial.md", "trial\n");
    w.write(0, "z.md", "zed\n");
    for device in [0, 1, 2, 0, 1, 2] {
        w.round(device).expect("shared");
    }
    let name = |name| VaultPath::new(name).expect("a path");
    let mv = |disk: &MemoryVault, from, to| {
        futures::executor::block_on(disk.rename(&name(from), &name(to))).expect("renamed");
    };
    let swaps = &w.devices[1].vault;
    mv(swaps, "dir/second.md", "dir/aside.md");
    mv(swaps, "dir/trial.md", "dir/second.md");
    mv(swaps, "dir/aside.md", "dir/trial.md");
    let gone = name("dir/second.md");
    futures::executor::block_on(w.devices[0].vault.remove(&gone)).expect("removed");
    mv(&w.devices[0].vault, "dir/trial.md", "c.md");
    w.write(0, "z.md", "zed\nedited\n");
    mv(&w.devices[0].vault, "z.md", "dir/trial.md");
    beside(&mut w, 0, 1);

    let refusing = FailOnceVault {
        inner: w.devices[2].vault.clone(),
        armed: Arc::new(AtomicBool::new(true)),
        target: HELD.into(),
    };
    let report = round_on(&mut w, 2, &refusing, usize::MAX).expect("round");
    assert!(report.skipped_dirty.iter().any(|p| p == HELD), "{report:?}");
    // What the round published is what a device that reads it now has.
    w.round(0).expect("reads");
    let edited = Some(b"zed\nedited\n".to_vec());
    assert_eq!(read(&w.devices[0].vault, HELD), edited, "{:?}", w.all_of(0));
    for device in [1, 2, 0, 1, 2, 0] {
        w.round(device).expect("settles");
    }
    for device in 0..3 {
        assert_eq!(
            read(&w.devices[device].vault, HELD),
            edited,
            "device {device}: {:?}",
            w.all_of(device)
        );
    }
}

/// One device cannot write a file for days. The merge it sends has it all the same: the others
/// have both edits, everybody's other notes go both ways, and an idle round sends nothing.
#[test]
fn a_file_that_cannot_be_written_for_days_holds_up_nothing_else() {
    for trouble in ["none", "the reply is lost", "the manifest is refused"] {
        let mut w = World::new(3);
        w.ballast();
        w.write(0, "a.md", "one\nmiddle\ntwo\n");
        for device in [0, 1, 2, 0, 1, 2] {
            w.round(device).expect("shared");
        }
        w.write(0, "a.md", "one from the laptop\nmiddle\ntwo\n");
        w.write(1, "a.md", "one\nmiddle\ntwo from the phone\n");
        beside(&mut w, 0, 1);
        let refusing = FailOnceVault {
            inner: w.devices[2].vault.clone(),
            armed: Arc::new(AtomicBool::new(true)),
            target: "a.md".into(),
        };
        let held = |w: &mut World| {
            refusing.armed.store(true, Ordering::SeqCst);
            round_on(w, 2, &refusing, usize::MAX)
        };
        match trouble {
            "the reply is lost" => w.h.server.lock().unwrap().lose_manifest_reply = true,
            "the manifest is refused" => w.h.refuse_manifests(Some((429, "rate_limited"))),
            _ => {}
        }
        let first = held(&mut w);
        let went = first
            .as_ref()
            .is_ok_and(|report| report.refusal.is_none() && !report.pending_push);
        assert_eq!(went, trouble == "none", "{trouble}: {first:?}");
        w.h.refuse_manifests(None);
        let merged = b"one from the laptop\nmiddle\ntwo from the phone\n".to_vec();
        for day in 0..6 {
            for device in 0..3 {
                w.write(device, &format!("day {day} of {device}.md"), "news\n");
            }
            for device in [0, 1, 2, 0, 1, 2, 0, 1] {
                if device < 2 {
                    w.round(device).expect("syncs");
                } else {
                    held(&mut w).expect("syncs");
                }
            }
            for (device, one) in w.devices.iter().enumerate() {
                for from in 0..3 {
                    let note = format!("day {day} of {from}.md");
                    let there = read(&one.vault, &note);
                    assert!(there.is_some(), "{trouble}: device {device} lacks {note}");
                }
            }
            for device in [0, 1] {
                let there = read(&w.devices[device].vault, "a.md");
                assert_eq!(there.as_ref(), Some(&merged), "{trouble}: day {day}");
            }
            let sent = w.last_seq();
            w.round(0).expect("idle");
            w.round(1).expect("idle");
            held(&mut w).expect("idle");
            assert_eq!(w.last_seq(), sent, "{trouble}: day {day}");
        }
        for device in [2, 0, 1, 2, 0, 1] {
            w.round(device).expect("settles");
        }
        for (device, one) in w.devices.iter().enumerate() {
            let there = read(&one.vault, "a.md");
            assert_eq!(there.as_ref(), Some(&merged), "{trouble}: device {device}");
        }
    }
}

/// Three notes trade names in a ring here while another device edits them, and one cannot be
/// written: the list the round publishes holds each note once, and none is gone.
#[test]
fn renames_that_wait_for_a_held_file_are_held_together() {
    const NOTES: [&str; 3] = ["a.md", "b.md", "c.md"];
    let ids = |w: &World, device: usize| {
        let list = w.saved_state(device)["snapshot"].clone();
        let mut ids: Vec<String> = NOTES
            .iter()
            .flat_map(|path| list[*path]["n"].as_array().cloned().unwrap_or_default())
            .map(|id| id.to_string())
            .collect();
        ids.sort();
        ids
    };
    for refused in NOTES {
        let mut w = World::new(3);
        w.ballast();
        for path in NOTES {
            w.write(0, path, &format!("{path}\n"));
        }
        w.write(0, "z.md", "zed\n");
        for device in [0, 1, 2, 0, 1, 2] {
            w.round(device).expect("shared");
        }
        let notes = ids(&w, 1);
        assert_eq!(notes.len(), 3);
        let name = |name| VaultPath::new(name).expect("a path");
        for path in NOTES {
            w.write(1, path, &format!("{path}\nedited\n"));
        }
        w.round(1).expect("sends");
        for (from, to) in [
            ("c.md", "aside.md"),
            ("b.md", "c.md"),
            ("a.md", "b.md"),
            ("aside.md", "a.md"),
        ] {
            let disk = &w.devices[2].vault;
            futures::executor::block_on(disk.rename(&name(from), &name(to))).expect("renamed");
        }
        let refusing = FailOnceVault {
            inner: w.devices[2].vault.clone(),
            armed: Arc::new(AtomicBool::new(true)),
            target: refused.into(),
        };
        let report = round_on(&mut w, 2, &refusing, usize::MAX).expect("round");
        assert!(
            report.skipped_dirty.iter().any(|p| p == refused),
            "{report:?}"
        );
        w.round(1).expect("reads");
        assert_eq!(ids(&w, 1), notes, "{refused}");
        for device in [2, 0, 1, 2, 0, 1] {
            w.round(device).expect("settles");
        }
        for device in 0..3 {
            assert_eq!(ids(&w, device), notes, "{refused}: device {device}");
            let all = w.all_of(device);
            for path in NOTES {
                let edit = format!("{path}\nedited");
                assert!(all.contains(&edit), "{refused}: device {device}: {all:?}");
            }
        }
    }
}
