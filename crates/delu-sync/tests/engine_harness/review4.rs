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
        assert!(self.try_send_by_hand(by, blob, kind, plaintext), "refused");
    }

    /// [`Self::send_by_hand`], saying whether the server took it.
    pub(super) fn try_send_by_hand(
        &mut self,
        by: usize,
        blob: BlobId,
        kind: Kind,
        plaintext: &[u8],
    ) -> bool {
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
        let status = raw_put_status(
            &self.h,
            &session.identity,
            self.vault_id,
            blob,
            &sealed,
            now,
        );
        (200..300).contains(&status)
    }

    pub(super) fn hash_hex(&self, blob: BlobId) -> String {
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
        left_out: delu_sync::manifest::LeftOut::new(),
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
/// the resend. That is no server that went back, and the line stays.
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
    let refused = w.round(2);
    assert!(
        !matches!(refused, Err(EngineError::Rollback)),
        "{refused:?}"
    );
    assert!(w.all_text(2).contains("from the tablet"), "line kept");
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

    w.h.server.lock().unwrap().broken.push(second_file);
    assert!(w.round(2).is_err(), "the second file does not arrive");
    assert!(w.read(2, "a.md").contains("from the desk"));
    w.h.server.lock().unwrap().broken.clear();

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

/// What a removed device writes on a restored server is carried into the new
/// history by Merge and sync (limit 7): the server cannot show which side of
/// the removal it wrote it on. Nothing of ours is replaced, and it is said.
#[test]
fn merge_and_sync_keeps_what_a_removed_device_wrote_and_says_so() {
    let mut w = World::new(2);
    w.write(0, "top.md", "start\n");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.write(0, "top.md", "start\nmine, after the removal\n");
    w.round(0).expect("on the new history");
    w.h.restore(&backup);
    w.write(1, "after.md", "written after the removal\n");
    w.write(1, "top.md", "start\ntheirs\n");
    w.round(1).expect("the restored server lets it write");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("merge");
    assert!(w.report(0).came_back, "not said");
    w.settle(&[0]).expect("settles");
    let all = w.all_text(0);
    assert!(all.contains("written after the removal"), "{all:?}");
    assert!(all.contains("mine, after the removal"), "{all:?}");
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
    assert!(w.report(0).unread, "left out, and said");
    assert!(!w.report(0).unread, "said once");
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
                n: std::collections::BTreeSet::new(),
                extra: serde_json::Map::new(),
            },
        )]),
        deletes: Vec::new(),
        left_out: delu_sync::manifest::LeftOut::new(),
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
    // And it has stopped holding the removal against the laptop.
    w.write(2, "after.md", "from the tablet\n");
    w.round(2).expect("sends");
    w.round(0).expect("the laptop is still in");
    assert_eq!(w.read(0, "after.md"), "from the tablet\n");
}

/// The same with a device list: one that is no envelope at all, and one that
/// does not open. Neither stops the removal or the devices that follow it.
#[test]
fn a_device_list_nobody_can_read_stops_neither_the_removal_nor_the_others() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.inject(&vec![(
        BlobId::from_bytes([79; 16]),
        Kind::SnapshotManifest.byte(),
        b"not an envelope".to_vec(),
    )]);
    // One properly signed and sealed, holding no list, from the device itself.
    w.send_by_hand(
        1,
        BlobId::from_bytes([80; 16]),
        Kind::SnapshotManifest,
        b"not a manifest",
    );
    w.remove(0, 1).expect("removed");
    w.write(0, "top.md", "start\nafter\n");
    w.round(0).expect("sends");
    w.round(2).expect("follows");
    assert!(w.read(2, "top.md").contains("after"));
}

/// A change that could not be read is left out, not given up on: it is read
/// again when the list of devices changes, with no new change needed. What was
/// written here in the meantime is kept beside it, not over it.
#[test]
fn a_change_left_out_is_read_again_when_the_devices_change() {
    let mut w = World::new(2);
    w.write(0, "top.md", "start\n");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    w.write(0, "top.md", "start\nfrom the laptop\n");
    w.round(0).expect("sends");
    let change = w.rows_after(0).last().expect("a row").1;
    {
        let mut server = w.h.server.lock().unwrap();
        server.served.push((change, Some(b"spoiled".to_vec())));
        server.bend = Some(Bend::Spoil);
    }
    w.write(1, "top.md", "start\nfrom the phone\n");
    assert!(w.report(1).unread, "not said");
    // Its own change comes back in the feed, which is something new.
    w.round(1).expect("still spoiled");
    {
        let mut server = w.h.server.lock().unwrap();
        server.served.clear();
        server.bend = None;
    }
    w.round(1).expect("nothing new");
    assert!(!w.read(1, "top.md").contains("from the laptop"));
    w.add(0);
    w.round(0).expect("lists the new device");
    w.round(1).expect("reads it now");
    let all = w.all_text(1);
    assert!(all.contains("from the laptop"), "{all:?}");
    assert!(all.contains("from the phone"), "{all:?}");
    w.settle(&[0, 1]).expect("settles");
    let all = w.all_text(0);
    assert!(all.contains("from the laptop"), "{all:?}");
    assert!(all.contains("from the phone"), "{all:?}");
}

/// The third device writes a line a second time, and the removed device cuts
/// one of the two. Each line is in the note that is left, but not as often.
#[test]
fn a_line_written_twice_and_cut_once_is_put_back() {
    let mut w = World::new(3);
    w.write(0, "top.md", "- milk\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        w.write(2, "top.md", "- milk\n- milk\n");
        w.round(2).expect("sends");
        w.round(1).expect("reads");
        w.write(1, "top.md", "- milk\n");
        w.round(1).expect("cuts");
        w.round(2).expect("takes the cut");
    });
    w.inject_before_removal(&fork, &rows);
    assert!(w.report(2).came_back);
    assert!(
        w.all_text(2).contains("- milk\n- milk\n"),
        "{:?}",
        w.all_text(2)
    );
}

/// The one time both texts show though nobody did wrong: a removed device's
/// summary that a device has not seen, over a file that changed since. It
/// happens once. A restart (every round here starts from what was stored), and a
/// second removal heard with the first or after it, add no further copy.
#[test]
fn both_texts_are_kept_once_however_often_it_is_looked_at_again() {
    for two_at_once in [false, true] {
        let mut w = World::new(3);
        w.write(0, "top.md", "before\n");
        for device in [0, 1, 2] {
            w.round(device).expect("shared");
        }
        w.write(0, "top.md", "after\n");
        w.round(0).expect("sends");
        w.round(1).expect("reads");
        let phone = w.saved_state(1);
        let head = phone["head"].as_str().expect("a head").to_owned();
        let summary = SnapshotManifest {
            v: delu_sync::manifest::MANIFEST_VERSION,
            key_epoch: 1,
            at: NOW,
            device: w.fingerprint(1),
            device_name: "Phone".into(),
            parent_hashes: BTreeMap::from([(
                head.clone(),
                w.hash_hex(head.parse().expect("an id")),
            )]),
            parents: vec![head],
            files: serde_json::from_value(phone["snapshot"].clone()).expect("files"),
            roster: serde_json::from_value(phone["roster"].clone()).expect("roster"),
            left_out: delu_sync::manifest::LeftOut::new(),
            extra: serde_json::Map::new(),
        };
        w.send_by_hand(
            1,
            BlobId::from_bytes([77; 16]),
            Kind::SnapshotManifest,
            &summary.encode(),
        );
        let third = w.add(0);
        w.remove(0, 1).expect("removed");
        if two_at_once {
            w.remove(0, third).expect("removed");
        }

        assert!(w.report(2).came_back);
        let once = |w: &World| {
            let all = w.all_text(2);
            (all.matches("before").count(), all.matches("after").count())
        };
        assert_eq!(once(&w), (1, 1), "{:?}", w.all_text(2));
        let kept = w.all_text(2);
        for device in [2, 0, 2, 0] {
            w.round(device).expect("rounds");
        }
        if !two_at_once {
            w.remove(0, third).expect("removed");
        }
        for device in [2, 2, 0] {
            w.round(device).expect("rounds");
        }
        assert_eq!(w.all_text(2), kept, "{two_at_once}");
        assert_eq!(w.all_text(0), kept, "{two_at_once}");
    }
}

/// The new history keeps the last good version of a file whose content the
/// server lost, or leaves it out. A device that holds the newer one does not
/// take that for an edit or a deletion.
#[test]
fn a_newer_copy_is_not_replaced_by_what_the_new_history_could_still_read() {
    let mut w = World::new(3);
    w.write(0, "old.md", "first\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(1, "old.md", "second\n");
    w.write(1, "new.md", "only the phone and tablet have this\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    // The server loses what the phone sent.
    let held = w.saved_state(2)["snapshot"].clone();
    let lost =
        ["old.md", "new.md"].map(|path| held[path]["b"][0].as_str().unwrap().parse().unwrap());
    {
        let mut server = w.h.server.lock().unwrap();
        server.bend = Some(Bend::Gone(lost));
        server.served.extend(lost.map(|blob| (blob, None)));
    }
    w.remove(0, 1).expect("removed");
    w.round(2).expect("follows");
    assert!(w.all_text(2).contains("second"), "{:?}", w.all_text(2));
    assert!(
        w.all_text(2).contains("only the phone"),
        "{:?}",
        w.all_text(2)
    );
}

/// One change nobody can read, after good ones, is left out and said once. It
/// does not mean nothing is arriving.
#[test]
fn one_bad_change_among_good_ones_is_only_left_out() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    w.round(0).expect("sends");
    for device in [1, 2] {
        w.round(device).expect("reads");
    }
    w.write(1, "theirs.md", "good\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads a good one");
    w.send_by_hand(
        1,
        BlobId::from_bytes([81; 16]),
        Kind::Manifest,
        b"not a manifest",
    );
    let report = w.report(2);
    assert!(report.unread && !report.nothing_read, "{report:?}");
    assert!(!w.report(2).nothing_read, "nor later");
}

/// A server none of whose new changes from the others can be read is not a
/// healthy one: every round says so, until one of theirs is read again.
#[test]
fn a_server_none_of_whose_changes_can_be_read_is_said_every_round() {
    let mut w = World::new(2);
    w.write(1, "theirs.md", "good\n");
    w.round(1).expect("sends");
    w.round(0).expect("reads a good one");
    for id in [82, 83] {
        w.send_by_hand(
            1,
            BlobId::from_bytes([id; 16]),
            Kind::Manifest,
            b"not a manifest",
        );
    }
    assert!(w.report(0).nothing_read);
    assert!(w.report(0).nothing_read, "and on an idle round");
    // Its own words still go out meanwhile, over what it holds.
    w.write(0, "mine.md", "sent all the same\n");
    assert!(w.report(0).nothing_read);
    w.write(1, "theirs.md", "good\nand again\n");
    w.round(1).expect("sends");
    assert!(!w.report(0).nothing_read, "arriving again");
    assert_eq!(w.read(0, "theirs.md"), "good\nand again\n");
    assert_eq!(w.read(1, "mine.md"), "sent all the same\n");
}

/// A device added a moment ago is read at once: nothing flashes.
#[test]
fn a_device_added_a_moment_ago_is_not_taken_for_an_unreadable_one() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    // Also under a key the reader does not have yet.
    w.remove(0, 1).expect("removed");
    let added = w.add(0);
    w.write(added, "new.md", "from the new one\n");
    w.round(added).expect("sends");
    let report = w.report(2);
    assert!(!report.unread && !report.nothing_read, "{report:?}");
    assert_eq!(w.read(2, "new.md"), "from the new one\n");
}

/// One is enough where nothing of the others was ever read.
#[test]
fn one_unreadable_change_is_all_there_is_to_read_and_is_said() {
    // Added, and nothing sent by it yet.
    let mut w = World::new(1);
    let added = w.add(0);
    w.send_by_hand(
        added,
        BlobId::from_bytes([84; 16]),
        Kind::Manifest,
        b"not a manifest",
    );
    assert!(w.report(0).nothing_read);
}
