//! A removal starts a new history (§7.2): what the root holds, what stops
//! one being made, and how the others follow it.

use std::collections::BTreeMap;

use delu_crypt::{content_hash, seal, sign_change, verify_change};
use delu_sync::engine::RoundReport;
use delu_sync::manifest::SnapshotManifest;

use super::signed::{Rows, inject_into};
use super::twin::comment;
use super::*;

impl World {
    /// The root the last removal stored: its blob, and what it says.
    fn root(&mut self, device: usize) -> (BlobId, SnapshotManifest) {
        let blob = self
            .rows_after(0)
            .into_iter()
            .map(|(_, blob)| blob)
            .rfind(|blob| {
                let bytes = self.h.stored_blob(&self.vault_id, blob);
                parse_header(&bytes).expect("envelope").kind_byte == Kind::RootManifest.byte()
            })
            .expect("a root");
        let session = self.session(device);
        let bytes = self.h.stored_blob(&self.vault_id, &blob);
        let envelope = verify_change(&bytes, self.vault_id, blob)
            .expect("signed")
            .envelope;
        let key = session.key_for(session.epoch).expect("key");
        let opened = delu_crypt::open(
            key.as_bytes(),
            Kind::RootManifest,
            self.vault_id,
            blob,
            envelope,
        )
        .expect("opens");
        (
            blob,
            SnapshotManifest::decode(&opened.plaintext).expect("a manifest"),
        )
    }

    /// Stores a change from a version newer than this one, sent by `from`.
    fn send_newer(&mut self, from: usize) {
        let session = self.session(from);
        let blob = BlobId::from_bytes([99; 16]);
        let mut rng = self.rng();
        let sealed = seal(
            &mut rng,
            session.vault_key.as_bytes(),
            Kind::Manifest,
            session.epoch,
            self.vault_id,
            blob,
            br#"{"v":99,"parents":[],"key_epoch":1,"at":1,"device":"x","device_name":"x","upserts":{},"deletes":[]}"#,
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

    /// The server answers reads of `blob` with `bytes`, or not at all.
    fn serve(&self, blob: BlobId, bytes: Option<Vec<u8>>) {
        let mut server = self.h.server.lock().unwrap();
        server.hidden_rows.push(blob);
        server.served.push((blob, bytes));
    }

    fn serve_honestly(&self) {
        let mut server = self.h.server.lock().unwrap();
        server.hidden_rows.clear();
        server.served.clear();
    }

    /// `blob` sealed again and signed by `by`: the same words in other bytes.
    fn resealed(&mut self, by: usize, blob: BlobId) -> Vec<u8> {
        let bytes = self.h.stored_blob(&self.vault_id, &blob);
        let envelope = verify_change(&bytes, self.vault_id, blob)
            .expect("signed")
            .envelope;
        let header = parse_header(envelope).expect("envelope");
        let kind = match header.kind_byte {
            2 => Kind::Manifest,
            3 => Kind::SnapshotManifest,
            5 => Kind::RootManifest,
            other => panic!("kind {other}"),
        };
        let session = self.session(by);
        // A removed device reads the old key, which is all this needs.
        let reader = self.session(0);
        let key = reader.key_for(header.epoch).expect("key");
        let opened =
            delu_crypt::open(key.as_bytes(), kind, self.vault_id, blob, envelope).expect("opens");
        let mut rng = self.rng();
        let again = seal(
            &mut rng,
            key.as_bytes(),
            kind,
            header.epoch,
            self.vault_id,
            blob,
            &opened.plaintext,
        )
        .expect("sealed");
        sign_change(&session.identity.signing, self.vault_id, blob, again)
            .expect("signed")
            .0
    }

    fn files(&self, device: usize) -> BTreeMap<String, Vec<u8>> {
        files_in(&self.devices[device].vault)
            .into_iter()
            .map(|path| {
                let bytes = super::super::read(&self.devices[device].vault, &path).expect("a file");
                (path, bytes)
            })
            .collect()
    }

    fn there(&self, device: usize, path: &str) -> bool {
        self.files(device).contains_key(path)
    }

    pub(super) fn report(&mut self, device: usize) -> RoundReport {
        self.with(device, |e| futures::executor::block_on(e.sync_round()))
            .expect("a round")
    }

    /// Every file of `device`, as text.
    pub(super) fn texts(&self, device: usize) -> Vec<String> {
        self.files(device)
            .into_values()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .collect()
    }
}

/// The third device writes a line that only a lying server and the removed
/// device see, takes the removed device's cut of it there, and is back on the
/// real server, which shows none of that.
fn cut_behind_the_removal() -> (World, MemoryStore, Rows) {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        w.write(2, "top.md", "start\nfrom the third\n");
        w.round(2).expect("sends");
        w.round(1).expect("reads");
        w.write(1, "top.md", "start\n");
        w.round(1).expect("cuts");
        w.round(2).expect("takes the cut");
    });
    (w, fork, rows)
}

/// The line comes back beside the note, which is left as the others have it,
/// and the device that put it back says so once.
#[test]
fn a_line_put_back_reaches_every_device_and_is_said_once() {
    let (mut w, fork, rows) = cut_behind_the_removal();
    // The server shows what it held back as sent before the removal.
    w.inject_before_removal(&fork, &rows);
    assert!(w.report(2).came_back);
    assert!(!w.report(2).came_back);
    w.settle(&[2, 0]).expect("settles");
    for device in [0, 2] {
        assert_eq!(w.read(device, "top.md"), "start\n", "{device}");
        let holding = w
            .texts(device)
            .iter()
            .filter(|text| text.contains("from the third"))
            .count();
        assert_eq!(holding, 1, "{device}: {:?}", w.files(device).keys());
    }
}

/// A removal that something else got in ahead of runs a round of its own, and
/// what that round would say is said by the next.
#[test]
fn what_came_back_in_a_removals_own_round_is_still_said() {
    let (mut w, fork, rows) = cut_behind_the_removal();
    // Sent while the removal is under way, so the server asks for it again.
    let now = w.h.backup();
    let late = w.pass_on(&now, |w| {
        w.write(0, "late.md", "late\n");
        w.round(0).expect("sends");
    });
    let vault = w.vault_id;
    w.before_removal(move |store| inject_into(store, vault, &late));
    w.inject_before_removal(&fork, &rows);
    let gone = w.removed(0);
    w.with(2, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    })
    .expect("removed");
    assert!(w.report(2).came_back);
}

/// The same news by way of Merge and sync: the server never had what the
/// device saw, so it stops first.
#[test]
fn merge_and_sync_puts_back_a_line_the_removed_device_cut() {
    let (mut w, _, mut rows) = cut_behind_the_removal();
    // It still has the text, and none of the changes.
    rows.retain(|(_, kind, _)| *kind == Kind::DataBlob.byte());
    w.inject(&rows);
    let held = w.keys_of(1);
    let since = w.last_seq();
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.with(2, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    assert!(w.report(2).came_back);
    w.settle(&[2, 0]).expect("settles");
    for device in [0, 2] {
        let all = w.texts(device).concat();
        assert!(all.contains("from the third"), "{device}: {all:?}");
    }
    // Nothing of it goes out where the removed device can read it.
    w.assert_closed_to(&held, since);
}

/// Only a removed device's change can have cut what a device wrote: one that
/// merely was not seen keeps both, and no version is put back beside them.
#[test]
fn a_copy_the_remover_never_saw_and_nobody_cut_makes_no_extra_file() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(2, "top.md", "start\nfrom the third\n");
    w.round(2).expect("sends");
    let withheld = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(withheld);
    w.write(0, "other.md", "other\n");
    w.remove(0, 1).expect("removed");
    w.serve_honestly();
    w.settle(&[2, 0]).expect("settles");
    for device in [0, 2] {
        assert_eq!(w.files(device).len(), 2, "{:?}", w.files(device).keys());
        assert_eq!(
            w.read(device, "top.md").matches("from the third").count(),
            1
        );
    }
}

/// The root is what the remover had synced, merged: nothing it has not sent
/// yet, under the new key, built on the heads it names by hash.
#[test]
fn the_root_is_what_the_remover_synced() {
    let mut w = World::new(3);
    w.write(0, "top.md", "one\ntwo\n");
    w.write(0, ".delu/annotations/n1.jsonl", &comment("c1", 1));
    seed(&w.devices[0].vault, "assets/p.png", &[0, 159, 146, 150]);
    w.round(0).expect("sends");
    w.write(2, "other.md", "from the third\n");
    w.round(2).expect("sends");
    w.write(1, "top.md", "one\ntwo\nfrom the phone\n");
    w.round(1).expect("sends");
    w.round(0).expect("takes both");
    let synced = w.saved_state(0)["synced"].clone();
    w.write(0, "unsent.md", "typed and not sent\n");

    let gone = w.removed(1);
    w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    })
    .expect("removed");

    let (_, root) = w.root(0);
    assert_eq!(root.key_epoch, 2);
    let mut expected = w.files(0);
    expected.remove("unsent.md");
    let in_root: Vec<_> = root.files.keys().cloned().collect();
    for (path, entry) in &root.files {
        assert_eq!(entry.h, content_hash(&expected[path]).to_string(), "{path}");
    }
    for path in expected.keys() {
        assert!(in_root.contains(path), "{path} is not in the root");
    }
    assert!(!in_root.contains(&"unsent.md".to_string()));
    let named: Vec<_> = root
        .parents
        .iter()
        .map(|id| serde_json::json!([id, root.parent_hashes[id]]))
        .collect();
    assert_eq!(serde_json::Value::from(named), synced);
}

#[test]
fn a_newer_change_from_a_device_that_stays_stops_the_removal() {
    let mut w = World::new(3);
    w.send_newer(2);
    let result = w.remove(0, 1);
    assert!(
        matches!(result, Err(EngineError::UpdateNeeded)),
        "{result:?}"
    );
    assert_eq!(w.server_epoch(), 1);
}

#[test]
fn a_newer_change_from_the_removed_device_does_not_stop_the_removal() {
    let mut w = World::new(3);
    w.send_newer(1);
    w.remove(0, 1).expect("removed");
    assert_eq!(w.server_epoch(), 2);
    w.write(2, "after.md", "after\n");
    w.settle(&[2, 0]).expect("settles");
    assert_eq!(w.read(0, "after.md"), "after\n");
}

/// A third device with a line typed and not yet sent, when the second is
/// removed. It had synced a change the root is built two changes on. Returns
/// the world and the change between.
fn typed_offline() -> (World, BlobId) {
    let mut w = World::new(3);
    w.write(0, "top.md", "one\n");
    w.write(0, "stays.md", "stays\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(0, "top.md", "one\ntwo\n");
    w.round(0).expect("sends");
    let between = w.rows_after(0).last().expect("a row").1;
    w.remove(0, 1).expect("removed");
    w.write(2, "top.md", "zero\none\n");
    (w, between)
}

/// The third device's note with both texts kept, marked: its copy was no base.
fn assert_both_kept(w: &mut World) {
    w.round(2).expect("follows");
    let text = w.read(2, "top.md");
    assert!(text.contains("delu-clash"), "merged as if seen: {text:?}");
    assert!(text.contains("zero") && text.contains("two"), "{text:?}");
}

#[test]
fn a_walk_that_reaches_what_was_synced_merges_an_offline_edit() {
    let (mut w, _) = typed_offline();
    assert!(!w.report(2).came_back, "nothing comes back to one seen");
    assert_eq!(w.read(2, "top.md"), "zero\none\ntwo\n");
}

#[test]
fn a_manifest_the_server_has_lost_means_not_seen() {
    let (mut w, between) = typed_offline();
    w.serve(between, None);
    assert_both_kept(&mut w);
}

/// Signed, sealed and readable, but not the bytes the root names.
#[test]
fn a_manifest_swapped_for_another_means_not_seen() {
    let (mut w, between) = typed_offline();
    let forged = w.resealed(1, between);
    w.serve(between, Some(forged));
    assert_both_kept(&mut w);
}

/// The server never showed the remover what the third device sent, so the
/// root was not made from it: that device keeps both, and what is the same in
/// both merges as ever.
#[test]
fn a_row_withheld_from_the_remover_means_not_seen() {
    let mut w = World::new(3);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "stays.md", "stays\n");
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(2, "top.md", "start\nfrom the third\n");
    w.round(2).expect("sends");
    let withheld = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(withheld);
    w.write(0, "other.md", "other\n");
    w.remove(0, 1).expect("removed");
    w.serve_honestly();
    remove(&w.devices[2].vault, "gone.md");
    w.settle(&[2, 0]).expect("settles");
    for device in [0, 2] {
        assert!(!w.there(device, "gone.md"), "{device}");
        assert!(
            w.read(device, "top.md").contains("from the third"),
            "{device}"
        );
        assert_eq!(w.read(device, "other.md"), "other\n", "{device}");
    }
}

/// Two removals unheard: the walk goes on past the older root.
#[test]
fn two_removals_unheard_are_walked_in_one_go() {
    let mut w = World::new(4);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "stays.md", "stays\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.remove(0, 1).expect("removed");
    w.write(0, "between.md", "between\n");
    w.remove(0, 2).expect("removed");
    remove(&w.devices[3].vault, "gone.md");
    w.settle(&[3, 0]).expect("settles");
    assert_eq!(w.session(3).epoch, 3);
    for device in [0, 3] {
        assert!(!w.there(device, "gone.md"), "device {device}");
        assert_eq!(w.read(device, "between.md"), "between\n", "{device}");
    }
}

#[test]
fn a_new_device_reads_from_the_root() {
    let mut w = World::new(3);
    for n in 0..5 {
        w.write(0, "long.md", &format!("edit {n}\n"));
        w.round(0).expect("sends");
    }
    w.remove(0, 1).expect("removed");
    // Nothing of the closed history is needed: the server has lost it all.
    let closed: Vec<BlobId> = w
        .rows_after(0)
        .into_iter()
        .map(|(_, blob)| blob)
        .filter(|blob| {
            let bytes = w.h.stored_blob(&w.vault_id, blob);
            let header = parse_header(&bytes).expect("envelope");
            header.kind_byte != Kind::DataBlob.byte() && header.epoch == 1
        })
        .collect();
    assert!(closed.len() > 5);
    for blob in closed {
        w.serve(blob, None);
    }
    // Added before the remover does anything more: the root is all there is.
    let added = w.add(0);
    w.round(added).expect("reads");
    assert_eq!(w.read(added, "long.md"), "edit 4\n");
    assert_eq!(w.files(added), w.files(0));
}

#[test]
fn a_root_whose_bytes_are_not_what_the_record_names_is_refused() {
    let mut w = World::new(3);
    w.write(0, "note.md", "mine\n");
    w.round(0).expect("sends");
    w.round(2).expect("reads");
    w.remove(0, 1).expect("removed");
    let (root, _) = w.root(0);
    let forged = w.resealed(2, root);
    w.serve(root, Some(forged));
    let before = w.files(2);
    let result = w.round(2);
    assert!(
        matches!(result, Err(EngineError::RootRefused)),
        "{result:?}"
    );
    assert_eq!(w.files(2), before);
    // The same for one with no signature at all.
    w.serve_honestly();
    w.serve(root, Some(b"no signature".to_vec()));
    let result = w.round(2);
    assert!(
        matches!(result, Err(EngineError::RootRefused)),
        "{result:?}"
    );
    assert_eq!(w.files(2), before);
    w.serve_honestly();
    w.round(2).expect("follows");
    assert_eq!(w.session(2).epoch, 2);
}

/// Whether a clash mark opens inside another.
fn nested(text: &str) -> bool {
    let mut open = false;
    text.lines().any(|line| {
        if line.contains("<!-- delu-clash -->") {
            return std::mem::replace(&mut open, true);
        }
        if line.contains("<!-- /delu-clash -->") {
            open = false;
        }
        false
    })
}

/// The first leaves clash marks in the note; the second, not seen either, must
/// not put marks around them.
#[test]
fn two_devices_not_seen_one_after_the_other_leave_a_note_that_reads() {
    let mut w = World::new(4);
    w.write(0, "top.md", "one\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.write(0, "top.md", "one\ntwo\n");
    w.round(0).expect("sends");
    let between = w.rows_after(0).last().expect("a row").1;
    w.remove(0, 1).expect("removed");
    w.serve(between, None);
    w.write(2, "top.md", "zero\none\n");
    w.write(3, "top.md", "one\nthree\n");
    w.round(2).expect("follows");
    assert!(w.read(2, "top.md").contains("delu-clash"), "kept both");
    w.round(3).expect("follows");
    w.serve_honestly();
    w.settle(&[3, 2, 0]).expect("settles");
    for device in [0, 2, 3] {
        let texts = w.texts(device);
        assert!(!texts.iter().any(|text| nested(text)), "{texts:?}");
        for line in ["zero", "one", "two", "three"] {
            assert!(
                texts.iter().any(|text| text.contains(line)),
                "{line}: {texts:?}"
            );
        }
        // What the first left stays at the path; the second's is beside it.
        assert!(w.read(device, "top.md").contains("delu-clash"), "{device}");
        assert!(texts.contains(&"one\nthree\n".to_string()), "{texts:?}");
    }
}

/// A server restored to before a removal, holding two versions that no device
/// had joined: what the second and third sent without reading each other.
fn restored_with_two_versions(second: (&str, &str), third: (&str, &str)) -> World {
    let mut w = World::new(4);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let a = w.pass_on(&fork, |w| {
        w.write(2, second.0, second.1);
        w.round(2).expect("sends");
    });
    let b = w.pass_on(&fork, |w| {
        w.write(3, third.0, third.1);
        w.round(3).expect("sends");
    });
    w.h.restore(&fork);
    w.inject(&a);
    w.inject(&b);
    w
}

/// No round can join them, as each stops on the server that went back: Merge
/// and sync has to get on without one.
fn merge_and_settle(w: &mut World, lines: &[&str]) {
    let held = w.keys_of(1);
    let since = w.last_seq();
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.with(0, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    w.settle(&[0, 2, 3]).expect("settles");
    for device in [0, 2, 3] {
        let all = w.texts(device).concat();
        for line in lines {
            assert!(all.contains(line), "device {device}, {line}: {all:?}");
        }
    }
    w.assert_closed_to(&held, since);
}

#[test]
fn merge_and_sync_gets_on_with_two_versions_not_yet_joined() {
    let mut w = restored_with_two_versions(("a.md", "second\n"), ("b.md", "third\n"));
    merge_and_settle(&mut w, &["start", "second", "third"]);
    for device in [0, 2, 3] {
        assert_eq!(w.files(device).len(), 3, "{device}");
    }
}

#[test]
fn merge_and_sync_keeps_both_of_two_versions_of_one_note() {
    let mut w = restored_with_two_versions(
        ("top.md", "start\nfrom the second\n"),
        ("top.md", "from the third\nstart\n"),
    );
    merge_and_settle(&mut w, &["start", "from the second", "from the third"]);
}
