//! Scenes of the fourth security review of "a removal starts a new history"
//! (§7.2). Each asserts what the spec promises and fails on b4856c3dc.

use std::collections::BTreeMap;

use delu_crypt::{seal, sign_change, verify_change};
use delu_sync::manifest::{DeltaManifest, ManifestEntry, RosterEntry, SnapshotManifest};

use super::*;

impl World {
    /// Seals `plaintext` with `by`'s key, signs it and sends it, as a changed
    /// client of that device can.
    fn send_by_hand(&mut self, by: usize, blob: BlobId, kind: Kind, plaintext: &[u8]) {
        let session = self.session(by);
        let mut rng = self.rng();
        let sealed = seal(
            &mut rng,
            session.vault_key.as_bytes(),
            kind,
            session.epoch,
            self.vault_id,
            blob,
            plaintext,
        )
        .expect("sealed");
        let (sealed, _) =
            sign_change(&session.identity.signing, self.vault_id, blob, sealed).expect("signed");
        let now = *self.h.clock.now.lock().unwrap();
        raw_put(
            &self.h,
            &session.identity,
            self.vault_id,
            blob,
            &sealed,
            now,
        );
    }

    fn hash_hex(&self, blob: BlobId) -> String {
        let bytes = self.h.stored_blob(&self.vault_id, &blob);
        let signed = verify_change(&bytes, self.vault_id, blob).expect("signed");
        delu_crypt::sha256_hex(signed.envelope)
    }

    fn all_text(&self, device: usize) -> String {
        files_in(&self.devices[device].vault)
            .iter()
            .map(|path| self.read(device, path))
            .collect()
    }
}

/// A removed device and a lying server. Before its removal the phone writes a
/// summary that names the tablet's newest change as a parent and holds none of
/// it. The server keeps that change from the remover. The tablet then finds
/// its head named in the walk, takes its copy as seen and replaces its own
/// words with the older text. The remover never had them.
#[test]
fn a_summary_that_only_names_a_change_does_not_count_as_having_seen_it() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let before = w.rows_after(0).last().expect("a row").1;
    let phone = w.saved_state(1);
    let files: BTreeMap<String, ManifestEntry> =
        serde_json::from_value(phone["snapshot"].clone()).expect("files");
    let roster: Vec<RosterEntry> = serde_json::from_value(phone["roster"].clone()).expect("roster");
    let head = phone["head"].as_str().expect("a head").to_owned();

    w.write(2, "top.md", "start\nfrom the tablet\n");
    w.round(2).expect("sends");
    let newest = w.rows_after(0).last().expect("a row").1;
    assert_ne!(before, newest);

    let head_blob: BlobId = head.parse().expect("an id");
    let summary = SnapshotManifest {
        v: delu_sync::manifest::MANIFEST_VERSION,
        key_epoch: 1,
        at: NOW,
        device: w.fingerprint(1),
        device_name: "Phone".into(),
        parents: vec![head.clone(), newest.to_string()],
        parent_hashes: BTreeMap::from([
            (head.clone(), w.hash_hex(head_blob)),
            (newest.to_string(), w.hash_hex(newest)),
        ]),
        files,
        roster,
        extra: serde_json::Map::new(),
    };
    w.send_by_hand(
        1,
        BlobId::from_bytes([77; 16]),
        Kind::SnapshotManifest,
        &summary.encode(),
    );

    w.h.server.lock().unwrap().hidden_rows.push(newest);
    w.write(0, "other.md", "other\n");
    w.remove(0, 1).expect("removed");
    w.h.server.lock().unwrap().hidden_rows.clear();

    w.round(2).expect("follows");
    assert!(
        w.all_text(2).contains("from the tablet"),
        "the tablet lost its own line: {:?}",
        w.all_text(2)
    );
}

/// Checked and sound: a lying server stores the tablet's change, loses the
/// reply, keeps it from the remover, then shows it to the tablet while refusing
/// the resend. The round stops before anything is written and the line stays.
#[test]
fn a_resend_the_server_refuses_loses_no_line() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.h.server.lock().unwrap().lose_manifest_reply = true;
    w.write(2, "top.md", "start\nfrom the tablet\n");
    assert!(w.round(2).is_err(), "the reply was lost");
    let stored = w.rows_after(0).last().expect("a row").1;

    w.h.server.lock().unwrap().hidden_rows.push(stored);
    w.write(0, "other.md", "other\n");
    w.remove(0, 1).expect("removed");
    w.h.server.lock().unwrap().hidden_rows.clear();

    w.h.refuse_manifests(Some((429, "rate_limited")));
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.h.refuse_manifests(None);
    w.round(2).expect("the old manifest is dropped, not resent");
    w.settle(&[2, 0]).expect("settles");
    for device in [0, 2] {
        assert!(w.all_text(device).contains("from the tablet"), "{device}");
    }
}

/// A round cut off after a file was applied leaves that file's new text on the
/// base (the journal puts it back) without the change it came from among what
/// was synced. A root that never saw the change then counts as having seen
/// the copy, and the text is replaced.
#[test]
fn a_round_cut_off_does_not_leave_a_base_the_new_history_never_saw() {
    let mut w = World::new(4);
    w.write(0, "a.md", "start\n");
    w.write(0, "b.md", "start\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let since = w.last_seq();
    w.write(3, "a.md", "start\nfrom the desk\n");
    w.write(3, "b.md", "start\nmore\n");
    w.round(3).expect("sends");
    let new: Vec<BlobId> = w.rows_after(since).iter().map(|(_, blob)| *blob).collect();
    let second_file = new[1];
    let change = *new.last().expect("a manifest");

    w.h.server.lock().unwrap().served.push((second_file, None));
    assert!(w.round(2).is_err(), "the second file does not arrive");
    assert!(w.read(2, "a.md").contains("from the desk"));
    w.h.server.lock().unwrap().served.clear();

    w.h.server.lock().unwrap().hidden_rows.push(change);
    w.write(0, "other.md", "other\n");
    w.remove(0, 1).expect("removed");
    w.h.server.lock().unwrap().hidden_rows.clear();

    w.round(2).expect("follows");
    assert!(
        w.all_text(2).contains("from the desk"),
        "a line it had was taken away: {:?}",
        w.all_text(2)
    );
}

/// The server is restored from before the removal and lets the phone in again.
/// The phone, which never heard, cuts a line. Merge and sync builds the new
/// history from what the server holds, so the cut reaches the laptop.
#[test]
fn merge_and_sync_takes_nothing_a_removed_device_cut_after_its_removal() {
    let mut w = World::new(2);
    w.write(0, "top.md", "keep me\nstart\n");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(0).expect("on the new history");
    w.h.restore(&backup);
    w.write(1, "top.md", "start\n");
    w.round(1).expect("the restored server lets it write");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("merge");
    w.settle(&[0]).expect("settles");
    assert!(
        w.all_text(0).contains("keep me"),
        "a removed device cut a line after its removal: {:?}",
        w.all_text(0)
    );
}

/// The same restore, with a third device that was offline through all of it.
#[test]
fn merge_and_sync_leaves_an_offline_device_the_line_a_removed_device_cut() {
    let mut w = World::new(3);
    w.write(0, "top.md", "keep me\nstart\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(0).expect("on the new history");
    w.h.restore(&backup);
    w.write(1, "top.md", "start\n");
    w.round(1).expect("the restored server lets it write");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("merge");
    w.settle(&[0]).expect("settles");
    w.round(2).expect("follows");
    assert!(
        w.all_text(2).contains("keep me"),
        "a removed device cut a line after its removal: {:?}",
        w.all_text(2)
    );
}

/// Limit 7 goes further than it says: what a removed device writes on a
/// restored server is carried into the new history by Merge and sync.
#[test]
fn merge_and_sync_carries_nothing_a_removed_device_wrote_after_its_removal() {
    let mut w = World::new(2);
    w.write(0, "top.md", "start\n");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(0).expect("on the new history");
    w.h.restore(&backup);
    w.write(1, "after.md", "written after the removal\n");
    w.round(1).expect("the restored server lets it write");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("merge");
    w.settle(&[0]).expect("settles");
    assert!(
        !w.all_text(0).contains("written after the removal"),
        "the removed device's words arrived: {:?}",
        w.all_text(0)
    );
}

/// One manifest nobody can read, sent by the device before it is removed,
/// stops every round and the removal itself.
#[test]
fn a_device_cannot_make_itself_impossible_to_remove() {
    let mut w = World::new(2);
    w.send_by_hand(
        1,
        BlobId::from_bytes([77; 16]),
        Kind::Manifest,
        b"not a manifest",
    );
    assert!(w.round(0).is_err());
    let gone = w.removed(1);
    let result = w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    });
    assert!(result.is_ok(), "the phone cannot be removed: {result:?}");
}

/// The same with a change anyone can read: a file whose bytes were never sent.
/// The removal goes through, but the new history carries the entry, and every
/// round on the devices that stay fails from then on.
#[test]
fn a_file_the_removed_device_never_sent_does_not_stop_sync_for_good() {
    let mut w = World::new(2);
    w.write(0, "top.md", "start\n");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    let head = w.saved_state(1)["head"]
        .as_str()
        .expect("a head")
        .to_owned();
    let manifest = DeltaManifest {
        v: delu_sync::manifest::MANIFEST_VERSION,
        parents: vec![head.clone()],
        parent_hashes: BTreeMap::from([(head.clone(), w.hash_hex(head.parse().expect("an id")))]),
        key_epoch: 1,
        at: NOW,
        device: w.fingerprint(1),
        device_name: "Phone".into(),
        upserts: BTreeMap::from([(
            "gone.md".to_owned(),
            ManifestEntry {
                b: vec![BlobId::from_bytes([78; 16]).to_string()],
                sz: 4,
                h: delu_crypt::content_hash(b"gone").to_string(),
                extra: serde_json::Map::new(),
            },
        )]),
        deletes: Vec::new(),
        extra: serde_json::Map::new(),
    };
    w.send_by_hand(
        1,
        BlobId::from_bytes([77; 16]),
        Kind::Manifest,
        &manifest.encode(),
    );
    w.remove(0, 1).ok();
    let gone = w.removed(1);
    if w.server_epoch() == 1 {
        w.with(0, |e| {
            futures::executor::block_on(e.remove_devices(&[gone]))
        })
        .expect("the phone can be removed");
    }
    w.write(0, "top.md", "start\nafter\n");
    let round = w.round(0);
    assert!(round.is_ok(), "sync stopped for good: {round:?}");
}

/// A removed device and a lying server show a device that has not heard a
/// removal of the remover, made by the removed one. Back on the real server
/// that device cannot follow the real removal, with Merge and sync either.
#[test]
fn a_device_shown_a_removal_by_the_removed_one_can_get_back() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let real = w.h.backup();
    w.h.restore(&fork);
    w.remove(1, 0)
        .expect("on the fork the phone removes the laptop");
    w.round(2).expect("the tablet believes it");
    w.h.restore(&real);
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    let merged = w.merge(2);
    assert!(merged.is_ok(), "the tablet is stuck: {merged:?}");
}
