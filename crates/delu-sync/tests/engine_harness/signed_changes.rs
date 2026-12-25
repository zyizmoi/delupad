//! Every synced change is signed (§7.2 "Who a change counts from"): a removed
//! device and a server that helps it add nothing after the removal, and
//! nothing an honest device wrote is lost.

use delu_sync_server::DeviceRecord;

use super::*;

/// Blobs as one server holds them: id, envelope kind, bytes.
pub(super) type Rows = Vec<(BlobId, u8, Vec<u8>)>;

impl World {
    /// What `write` stores on `fork`, an older or lying copy of the server.
    /// The server itself is left as it was.
    pub(super) fn pass_on(&mut self, fork: &MemoryStore, write: impl FnOnce(&mut Self)) -> Rows {
        let real = self.h.backup();
        let start = fork
            .changes(&self.vault_id, 0, 10_000)
            .0
            .last()
            .map_or(0, |row| row.seq);
        self.h.restore(fork);
        write(self);
        let rows = {
            let server = self.h.server.lock().unwrap();
            server
                .store
                .changes(&self.vault_id, start, 10_000)
                .0
                .iter()
                .map(|row| {
                    let bytes = server
                        .store
                        .get_blob(&self.vault_id, &row.blob_id)
                        .expect("stored");
                    (row.blob_id, row.kind, bytes)
                })
                .collect()
        };
        self.h.restore(&real);
        rows
    }

    /// What `fork` holds and the server does not: a lying server shows a change
    /// with what it was built on.
    pub(super) fn missing_from_server(&self, fork: &MemoryStore) -> Rows {
        let server = self.h.server.lock().unwrap();
        fork.changes(&self.vault_id, 0, 10_000)
            .0
            .iter()
            .filter(|row| {
                server
                    .store
                    .get_blob(&self.vault_id, &row.blob_id)
                    .is_none()
            })
            .map(|row| {
                let bytes = fork.get_blob(&self.vault_id, &row.blob_id).expect("stored");
                (row.blob_id, row.kind, bytes)
            })
            .collect()
    }

    /// The server shows `rows` as its own, whoever wrote them.
    pub(super) fn inject(&self, rows: &Rows) {
        inject_into(
            &mut self.h.server.lock().unwrap().store,
            self.vault_id,
            rows,
        );
    }

    /// The server shows `rows` as sent before the removal made on top of
    /// `fork`: they take the numbers the device first shown them read them
    /// under, and the removal's root comes after.
    pub(super) fn inject_before_removal(&self, fork: &MemoryStore, rows: &Rows) {
        let mut server = self.h.server.lock().unwrap();
        let vault = self.vault_id;
        let real = &server.store;
        let mut shown = fork.clone();
        inject_into(&mut shown, vault, rows);
        for device in shown.devices(&vault) {
            if real.device(&vault, &device.fingerprint).is_none() {
                shown
                    .remove_device(&vault, &device.fingerprint)
                    .expect("removed");
            }
        }
        for (epoch, record) in real.key_records(&vault, shown.epoch(&vault), usize::MAX) {
            shown.add_key_record(&vault, epoch, record).expect("record");
        }
        for row in real.changes(&vault, 0, 10_000).0 {
            if shown.get_blob(&vault, &row.blob_id).is_none() {
                let bytes = real.get_blob(&vault, &row.blob_id).expect("stored");
                let sender = signer(&vault, row.blob_id, &bytes);
                shown.put_blob(&vault, row.blob_id, bytes, row.kind);
                shown.commit_blob(&vault, &row.blob_id, &sender);
            }
        }
        server.store = shown;
    }

    pub(super) fn has(&self, device: usize, path: &str) -> bool {
        files_in(&self.devices[device].vault)
            .iter()
            .any(|p| p == path)
    }

    /// Changes a device has folded since the last summary.
    fn since_snapshot(&self, device: usize) -> u64 {
        self.saved_state(device)["since_snapshot"]
            .as_u64()
            .expect("a count")
    }

    pub(super) fn enrolled(&self, fingerprint: [u8; 16]) -> bool {
        self.h
            .server
            .lock()
            .unwrap()
            .store
            .device(&self.vault_id, &fingerprint)
            .is_some()
    }

    /// Every device list but the one the vault was made with.
    fn lists_but_the_first(&self) -> Vec<BlobId> {
        let server = self.h.server.lock().unwrap();
        let (rows, _) = server.store.changes(&self.vault_id, 0, 10_000);
        rows.iter()
            .filter(|row| row.kind == 3 || row.kind == 5)
            .skip(1)
            .map(|row| row.blob_id)
            .collect()
    }

    /// The first key record, written again by the holder of `held` under its
    /// own name, saying `gone` was removed.
    fn rewrite(&mut self, held: &VaultSession, record: &[u8], gone: [u8; 16]) -> Vec<u8> {
        let parsed = KeyRecord::parse(record).expect("record");
        let key = held.key_for(2).expect("held");
        let previous = held.key_for(1).expect("held");
        let recipients: Vec<_> = parsed
            .members()
            .map(|fingerprint| delu_crypt::Recipient {
                fingerprint,
                x25519_public: held.identity.x_pub(),
            })
            .chain([delu_crypt::Recipient {
                fingerprint: held.identity.fingerprint(),
                x25519_public: held.identity.x_pub(),
            }])
            .collect();
        let mut rng = self.rng();
        seal_key_record(
            &mut rng,
            self.vault_id,
            &held.identity.signing,
            &previous,
            &key,
            2,
            [0; 32],
            &held.recovery_public,
            no_root(),
            &recipients,
            &[gone],
        )
        .expect("record")
    }

    pub(super) fn before_removal(&self, hook: impl FnOnce(&mut MemoryStore) + Send + 'static) {
        self.h.server.lock().unwrap().before_removal = Some(Box::new(hook));
    }
}

pub(super) fn inject_into(store: &mut MemoryStore, vault: VaultId, rows: &Rows) {
    for (blob, kind, bytes) in rows {
        store.put_blob(&vault, *blob, bytes.clone(), *kind);
        store.commit_blob(&vault, blob, &signer(&vault, *blob, bytes));
    }
}

/// The device a server would have taken a change from: the one that signed it.
/// Unsigned blobs are not manifests, whose sender nothing asks for.
fn signer(vault: &VaultId, blob: BlobId, bytes: &[u8]) -> [u8; 16] {
    delu_crypt::verify_change(bytes, *vault, blob).map_or([0; 16], |change| {
        delu_crypt::device_fingerprint(&change.signer)
    })
}

#[test]
fn a_removed_device_and_the_server_add_nothing_after_the_removal() {
    let mut w = World::new(3);
    w.write(1, "old.md", "from the phone before\n");
    for device in [1, 0, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(2).expect("follows");
    let rows = w.pass_on(&fork, |w| {
        w.write(1, "late.md", "after the removal\n");
        w.write(1, "old.md", "rewritten after the removal\n");
        w.round(1).expect("the old server takes it");
    });
    assert_ne!(rows, Vec::new());
    w.inject(&rows);
    let added = w.add(0);
    // In a list before the Recover, so that it can be kept.
    w.round(added).expect("joins");
    let recovered = w.recover_staying(&[0, 2, added]).expect("recovered");
    for device in [0, 2, added, recovered, 0, 2] {
        w.round(device).expect("reads");
        assert!(!w.has(device, "late.md"), "device {device}");
        assert_eq!(
            w.read(device, "old.md"),
            "from the phone before\n",
            "device {device}"
        );
    }
}

#[test]
fn what_a_removed_device_never_sent_stays_on_it_alone() {
    let mut w = World::new(3);
    w.write(1, "unsent.md", "typed on the phone\n");
    w.remove(0, 1).expect("removed");
    for device in [0, 2] {
        w.round(device).expect("reads");
        assert!(!w.has(device, "unsent.md"));
    }
    assert!(is_revoked(&w.round(1)));
    assert_eq!(w.read(1, "unsent.md"), "typed on the phone\n");
}

/// The server hides the removal from two devices while it passes the removed
/// one's later changes to them. What they add stays; what the removed device
/// deleted or took out of a note comes back. A note they both changed keeps
/// both texts, marked: the new history had not seen theirs.
#[test]
fn a_change_taken_before_the_news_is_kept_and_sent_as_ones_own() {
    let mut w = World::new(4);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "top.md", "start\n");
    w.write(0, "cut.md", "# Plan\n\nfirst part\n\nsecond part\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        w.write(1, "new.md", "new from the phone\n");
        futures::executor::block_on(
            w.devices[1]
                .vault
                .remove(&VaultPath::new("gone.md").unwrap()),
        )
        .expect("deleted");
        w.write(1, "top.md", "start\nfrom the phone\n");
        w.write(1, "cut.md", "# Plan\n\nfirst part\n");
        w.round(1).expect("sends");
        for device in [2, 3] {
            w.round(device).expect("takes it");
            assert!(w.has(device, "new.md"), "device {device}");
            assert!(!w.has(device, "gone.md"), "device {device}");
        }
        w.write(2, "top.md", "start\nfrom the phone\non top of it\n");
        w.round(2).expect("sends");
        w.round(3).expect("reads");
    });
    w.inject_before_removal(&fork, &rows);
    w.settle(&[2, 3, 0]).expect("settles");
    let added = w.add(0);
    w.round(added).expect("reads");
    let both = clash("start\n", "start\nfrom the phone\non top of it\n");
    let library = files(&[
        ("cut.md", "# Plan\n\nfirst part\n\nsecond part\n"),
        ("gone.md", "to be deleted\n"),
        ("new.md", "new from the phone\n"),
        ("top.md", &both),
    ]);
    for device in [0, 2, 3, added] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// A device in the dark takes a removed device's change and another written
/// beside it, joins the two and cannot send the result. What it holds is then
/// what neither change says, and still nothing may leave it when it hears: the
/// join is kept beside what the new history holds.
#[test]
fn what_was_joined_from_two_changes_before_the_news_stays() {
    let mut w = World::new(4);
    w.write(0, "top.md", "one\ntwo\nthree\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let phones = w.pass_on(&fork, |w| {
        w.write(1, "top.md", "one\ntwo\nthree\nfrom the phone\n");
        w.round(1).expect("sends");
    });
    let thirds = w.pass_on(&fork, |w| {
        w.write(3, "top.md", "from the third\none\ntwo\nthree\n");
        w.round(3).expect("sends");
    });
    let joined = "from the third\none\ntwo\nthree\nfrom the phone\n";
    // With what it uploaded before the send failed.
    let shown = w.pass_on(&fork, |w| {
        w.inject(&phones);
        w.inject(&thirds);
        w.h.arm_manifest_failure();
        let _ = w.round(2);
        w.h.disarm_manifest_failure();
        assert_eq!(w.read(2, "top.md"), joined);
    });
    w.inject_before_removal(&fork, &shown);
    w.round(2).expect("hears");
    let library = files(&[("top.md", &clash(joined, "one\ntwo\nthree\n"))]);
    assert_eq!(w.library(2), library);
    w.settle(&[2, 3, 0]).expect("settles");
    for device in [0, 2, 3] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// A removed device joins two honest devices' lines and another builds on the
/// result before hearing. The new history has seen neither line, so both
/// devices keep theirs.
#[test]
fn a_join_the_new_history_never_saw_loses_neither_line() {
    let mut w = World::new(5);
    w.write(0, "top.md", "one\ntwo\nthree\n");
    for device in [0, 1, 2, 3, 4] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let seconds = w.pass_on(&fork, |w| {
        w.write(2, "top.md", "one\ntwo\nthree\nfrom the second\n");
        w.round(2).expect("sends");
    });
    let thirds = w.pass_on(&fork, |w| {
        w.write(3, "top.md", "from the third\none\ntwo\nthree\n");
        w.round(3).expect("sends");
    });
    let joined = "from the third\none\ntwo\nthree\nfrom the second\n";
    // The removed device joins them, adding nothing of its own, and another
    // device writes something else on top.
    let shown = w.pass_on(&fork, |w| {
        w.inject(&seconds);
        w.inject(&thirds);
        w.round(1).expect("joins");
        assert_eq!(w.read(1, "top.md"), joined);
        w.write(4, "other.md", "unrelated\n");
        w.round(4).expect("sends");
    });
    w.inject(&shown);
    // The fourth device may never come back to send its copy again.
    w.settle(&[0, 2, 3]).expect("settles");
    // One line in the note and the other in the one kept beside it.
    let both = clash("one\ntwo\nthree\n", "one\ntwo\nthree\nfrom the second\n");
    let library = files(&[
        (
            "top (conflict 2023-11-14 Device).md",
            "from the third\none\ntwo\nthree\n",
        ),
        ("top.md", &both),
    ]);
    for device in [0, 2, 3] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// A manifest with its signature taken off, and one copied under another id:
/// left out and said once, with nothing of it applied.
#[test]
fn a_change_no_signature_holds_for_is_left_out() {
    for (length_off, flip) in [
        (delu_crypt::CHANGE_TRAILER_LEN, false),
        (0, false),
        (0, true),
    ] {
        let mut w = World::new(2);
        let fork = w.h.backup();
        let mut rows = w.pass_on(&fork, |w| {
            w.write(0, "a.md", "real\n");
            w.round(0).expect("sends");
        });
        rows.retain(|(_, kind, _)| *kind != 1);
        let (_, kind, mut bytes) = rows.pop().expect("a manifest");
        bytes.truncate(bytes.len() - length_off);
        if flip {
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        }
        w.inject(&vec![(BlobId::from_bytes([201; 16]), kind, bytes)]);
        w.write(1, "mine.md", "kept\n");
        let before = w.changes();
        assert!(w.report(1).unread, "not said");
        assert_ne!(w.changes(), before, "its own note was not sent");
        assert!(!w.has(1, "a.md"), "nothing was applied");
        assert!(!w.report(1).unread, "said twice");
        assert_eq!(w.read(1, "mine.md"), "kept\n");
    }
}

#[test]
fn a_change_that_lands_while_the_removal_is_made_still_counts() {
    let mut w = World::new(3);
    let fork = w.h.backup();
    // From a device that stays.
    let rows = w.pass_on(&fork, |w| {
        w.write(2, "just.md", "sent in time\n");
        w.round(2).expect("sends");
    });
    let vault = w.vault_id;
    w.before_removal(move |store| inject_into(store, vault, &rows));
    w.remove(0, 1).expect("removed on the second try");
    let added = w.add(0);
    for device in [0, 2, added] {
        w.round(device).expect("reads");
        assert_eq!(w.read(device, "just.md"), "sent in time\n", "{device}");
    }
}

#[test]
fn a_removal_that_meets_another_is_made_after_it() {
    let mut w = World::new(4);
    let gone = [w.session(1), w.session(3)].map(|s| s.identity.fingerprint());
    let before = w.h.backup();
    w.remove(2, 3).expect("the other removal");
    let other = w.h.backup();
    w.h.restore(&before);
    w.before_removal(move |store| *store = other);
    w.remove(0, 1).expect("removed");
    assert_eq!(w.server_epoch(), 3);
    for fingerprint in gone {
        assert!(!w.enrolled(fingerprint));
    }
}

#[test]
fn a_device_added_while_the_removal_is_made_goes_with_it() {
    let mut w = World::new(3);
    let phone = w.fingerprint(1);
    let before = w.h.backup();
    let new = w.add(2);
    let new_fp = w.session(new).identity.fingerprint();
    let record: DeviceRecord =
        w.h.server
            .lock()
            .unwrap()
            .store
            .device(&w.vault_id, &new_fp)
            .expect("enrolled");
    w.h.restore(&before);
    let vault = w.vault_id;
    w.before_removal(move |store| {
        store.add_device(&vault, record).expect("added");
    });
    let gone = RemovedDevice {
        fingerprint: phone,
        name: "Device".into(),
    };
    let removal = w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    });
    // The one nobody named is reported with the one chosen.
    let added = w.session(new).identity.fingerprint();
    let mut went = removal.expect("removed");
    went.sort();
    let mut both = [w.fingerprint(1), w.fingerprint(new)];
    both.sort();
    assert_eq!(went, both);
    assert_eq!(w.server_epoch(), 2);
    assert!(!w.enrolled(added), "signed out too");
}

#[test]
fn a_removal_between_reading_the_records_and_the_lists_is_read_again() {
    let mut w = World::new(4);
    w.remove(0, 1).expect("first");
    let first = w.h.backup();
    w.remove(0, 3).expect("second");
    w.round(0).expect("publishes the list");
    let second = w.h.backup();
    w.h.restore(&first);
    // The records come from the older server; the lists, read next, from the
    // newer one.
    w.h.server.lock().unwrap().after_records = Some(Box::new(move |store| *store = second));
    w.round(2).expect("follows");
    assert_eq!(w.session(2).epoch, 3);
}

#[test]
fn a_device_follows_more_keys_than_one_reply_holds() {
    let mut w = World::new(2);
    for _ in 0..17 {
        let new = w.add(0);
        w.round(new).expect("joins");
        w.remove(0, new).expect("removed");
    }
    w.round(1).expect("follows");
    assert_eq!(w.session(1).epoch, 18);
    let recovered = w.recover().expect("recovered");
    assert_eq!(w.session(recovered).epoch, 18);
}

#[test]
fn what_a_removed_device_sent_survives_trimmed_history() {
    let mut w = World::new(3);
    for n in 0..110 {
        w.write(1, "long.md", &format!("edit {n}\n"));
        w.h.wait_a_minute();
        w.round(1).expect("sends");
    }
    for device in [0, 2, 0] {
        w.round(device).expect("reads");
    }
    assert!(w.stored_manifests(0) < 100, "trimmed");
    w.remove(0, 1).expect("removed");
    let added = w.add(0);
    w.round(added).expect("joins");
    let recovered = w.recover_staying(&[0, 2, added]).expect("recovered");
    // The new ones first: nobody has sent anything again for them.
    for device in [added, recovered, 2] {
        w.round(device).expect("reads");
        assert_eq!(w.read(device, "long.md"), "edit 109\n", "{device}");
    }
}

/// A line an honest device wrote that only a lying server and the removed
/// device saw, before the removed device cut it there.
#[test]
fn a_line_the_remover_never_saw_and_the_removed_device_cut_comes_back() {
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
        assert_eq!(w.read(2, "top.md"), "start\n");
    });
    w.inject_before_removal(&fork, &rows);
    w.settle(&[2, 0]).expect("settles");
    let kept = files_in(&w.devices[2].vault)
        .iter()
        .any(|path| w.read(2, path).contains("from the third"));
    assert!(kept, "the line is in no file");
}

/// The device in the dark writes a summary on top of the removed device's
/// deletion and trims the history under it, the deletion included. It then
/// hears before anyone else has written, so nothing it pulls leads it back
/// there.
#[test]
fn a_summary_trimmed_away_before_the_news_deletes_nothing() {
    let mut w = World::new(4);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "stays.md", "stays\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        remove(&w.devices[1].vault, "gone.md");
        w.round(1).expect("sends");
        w.round(2).expect("takes it");
        for n in 0..230 {
            w.write(2, "long.md", &format!("edit {n}\n"));
            w.round(2).expect("sends");
        }
    });
    w.inject_before_removal(&fork, &rows);
    assert!(w.stored_manifests(2) < 100, "trimmed");
    for device in [2, 0, 3] {
        w.round(device).expect("hears");
    }
    let added = w.add(0);
    w.settle(&[2, 0, 3, added]).expect("settles");
    for device in [0, 2, 3, added] {
        assert!(w.has(device, "gone.md"), "device {device}");
        assert_eq!(w.read(device, "gone.md"), "to be deleted\n", "{device}");
        assert_eq!(w.read(device, "long.md"), "edit 229\n", "{device}");
    }
}

/// A device that has not heard deletes a note and takes a line out. The new
/// history has seen neither, so both come back, and what it wrote stays.
#[test]
fn what_a_device_in_the_dark_took_out_comes_back() {
    let mut w = World::new(4);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "cut.md", "# Plan\n\nfirst part\n\nsecond part\n");
    w.write(0, "theirs.md", "start\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let mut last = String::new();
    let rows = w.pass_on(&fork, |w| {
        w.write(1, "theirs.md", "start\nfrom the removed one\n");
        w.round(1).expect("sends");
        w.round(2).expect("takes it");
        for n in 0..120 {
            if w.since_snapshot(2) >= 100 {
                break;
            }
            last = format!("edit {n}\n");
            w.write(2, "long.md", &last);
            w.round(2).expect("sends");
        }
        remove(&w.devices[2].vault, "gone.md");
        w.write(2, "cut.md", "# Plan\n\nfirst part\n");
        w.round(2).expect("sends with a summary");
        assert_eq!(w.since_snapshot(2), 0, "no summary");
    });
    w.inject_before_removal(&fork, &rows);
    w.settle(&[0, 2, 3]).expect("settles");
    // What it cut and deleted is back, and the last line it wrote stands. The
    // removed device's line stays too, as the other side of a clash: this
    // device took it before it heard.
    let theirs = clash("start\n", "start\nfrom the removed one\n");
    let library = files(&[
        ("cut.md", "# Plan\n\nfirst part\n\nsecond part\n"),
        ("gone.md", "to be deleted\n"),
        ("long.md", &last),
        ("theirs.md", &theirs),
    ]);
    for device in [0, 2, 3] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// The note two devices each cut a part of, neither having seen the other's: the
/// parts cut are the two sides, and the rest is there once.
fn two_cuts() -> String {
    let cut = clash("second part\n", "third part\n");
    format!("# Plan\n\nfirst part\n\n{cut}\nfourth part\n")
}

/// A device that took what the removed one cut hears after an honest device
/// has cut something else: the first cut is undone. Its copy was not seen, so
/// the second shows as the other side of a clash rather than being lost or
/// taken without asking.
#[test]
fn a_late_hearer_keeps_both_sides_of_two_cuts() {
    let mut w = World::new(4);
    let shared = "# Plan\n\nfirst part\n\nsecond part\n\nthird part\n\nfourth part\n";
    w.write(0, "plan.md", shared);
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        w.write(1, "plan.md", &shared.replace("second part\n\n", ""));
        w.round(1).expect("sends");
        w.round(2).expect("takes it");
    });
    w.inject_before_removal(&fork, &rows);
    w.write(3, "plan.md", &shared.replace("third part\n\n", ""));
    w.round(3).expect("cuts");
    w.settle(&[2, 0, 3]).expect("settles");
    let library = files(&[("plan.md", &two_cuts())]);
    for device in [0, 2, 3] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// A device far behind has a long walk from the new history's root back to
/// what it had synced. What it read is kept, so it gets further every try when
/// the server limits reads; and having got there, the history counts as seen.
#[test]
fn history_read_again_after_a_removal_gets_further_each_time() {
    let mut w = World::new(3);
    w.write(0, "gone.md", "to be deleted\n");
    w.write(0, "stays.md", "stays\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    for n in 0..60 {
        w.write(0, "long.md", &format!("edit {n}\n"));
        w.h.wait_a_minute();
        w.round(0).expect("sends");
    }
    w.remove(0, 1).expect("removed");
    remove(&w.devices[2].vault, "gone.md");
    let started = w.h.feeds_from_start();
    w.h.server.lock().unwrap().config.limits.get_blob_per_min = 10;
    let mut tries = 0;
    while let Err(error) = w.round(2) {
        tries += 1;
        assert!(tries < 40, "never read: {error:?}");
        w.h.wait_a_minute();
    }
    assert!(tries > 0, "the limit was not met");
    assert_eq!(
        w.h.feeds_from_start(),
        started,
        "the feed was read from its start"
    );
    assert!(!w.has(2, "gone.md"), "deleted offline, and seen");
    assert_eq!(w.read(2, "long.md"), "edit 59\n");
}

/// The server showed the device in the dark a history of its own, so that the
/// news reaches it as a server that went back: the person presses Merge and
/// sync. The removed device's cut is not sent on as this device's own.
#[test]
fn merge_and_sync_does_not_send_on_a_removed_devices_cut() {
    let mut w = World::new(4);
    let shared = "# Plan\n\nfirst part\n\nsecond part\n\nthird part\n\nfourth part\n";
    w.write(0, "plan.md", shared);
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        w.write(1, "plan.md", &shared.replace("second part\n\n", ""));
        w.round(1).expect("sends");
        w.round(2).expect("takes it");
    });
    // An honest device writes first, so the numbers no longer match.
    w.write(3, "plan.md", &shared.replace("third part\n\n", ""));
    w.round(3).expect("cuts");
    w.inject(&rows);
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.settle(&[2, 0, 3]).expect("settles");
    let library = files(&[("plan.md", &two_cuts())]);
    for device in [0, 2, 3] {
        assert_eq!(w.library(device), library, "device {device}");
    }
}

/// What a removed device and the server write under its old key after the
/// removal, for the server to pass on.
fn late_from(w: &mut World, fork: &MemoryStore, device: usize) -> Rows {
    w.pass_on(fork, |w| {
        w.write(device, "late.md", "after the removal\n");
        w.round(device).expect("the old server takes it");
    })
}

/// The server shows the new device no list naming the one that removed, so
/// that the record it signed looks like nobody's.
#[test]
fn a_new_device_learns_of_a_removal_whoever_signed_it() {
    let mut w = World::new(3);
    let fork = w.h.backup();
    w.remove(2, 1).expect("removed");
    let added = w.add(2);
    let rows = late_from(&mut w, &fork, 1);
    w.inject(&rows);
    let hidden = w.lists_but_the_first();
    w.h.server.lock().unwrap().hidden_rows = hidden;
    let _ = w.round(added);
    assert!(!w.has(added, "late.md"));
    let gone = w.fingerprint(1);
    assert!(w.noted_removed(added).contains(&gone), "not told");
}

/// The removed device still holds the key of an earlier epoch, so it can write
/// that epoch's record again, naming an honest device as removed.
#[test]
fn a_removed_device_cannot_rewrite_an_older_key_record() {
    let mut w = World::new(4);
    w.remove(0, 3).expect("the first removal");
    w.round(1).expect("follows");
    let held = w.session(1);
    let fork = w.h.backup();
    w.remove(2, 1).expect("removed");
    let added = w.add(0);
    let rows = late_from(&mut w, &fork, 1);
    w.inject(&rows);
    let honest = w.server_records();
    let honest_remover = w.fingerprint(2);
    let remover = w.session(2).identity.fingerprint();
    let rewritten = w.rewrite(&held, &honest[0], remover);
    w.show_records(Some(vec![rewritten, honest[1].clone()]));
    for device in [added, 0, added] {
        let _ = w.round(device);
        assert!(
            !w.noted_removed(device).contains(&honest_remover),
            "device {device} dropped an honest one"
        );
        assert!(!w.has(device, "late.md"), "device {device}");
    }
}

/// The remover has folded the history: the root it sends is made from that,
/// so a tight limit on reading old changes does not reach it.
#[test]
fn a_removal_reads_no_history_it_has_already_folded() {
    let mut w = World::new(3);
    for n in 0..130 {
        w.write(1, "long.md", &format!("edit {n}\n"));
        w.h.wait_a_minute();
        w.round(1).expect("sends");
    }
    for device in [0, 2, 0] {
        w.round(device).expect("reads");
    }
    w.h.server.lock().unwrap().config.limits.get_blob_per_min = 10;
    w.remove(0, 1).expect("removed at the first try");
}

/// Nothing says who made a change from a newer version, so it is not kept: a
/// later build, which reads kept bytes without checking them again, must be
/// handed them and check them then.
#[test]
fn a_change_from_a_newer_version_is_not_kept_unchecked() {
    let mut w = World::new(2);
    let fork = w.h.backup();
    let mut rows = w.pass_on(&fork, |w| {
        w.write(0, "a.md", "real\n");
        w.round(0).expect("sends");
    });
    rows.retain(|(_, kind, _)| *kind != 1);
    let (_, kind, mut bytes) = rows.pop().expect("a manifest");
    bytes[0] = 250;
    let id = BlobId::from_bytes([202; 16]);
    w.inject(&vec![(id, kind, bytes)]);
    w.write(1, "mine.md", "kept\n");
    for _ in 0..2 {
        let report = w
            .with(1, |e| futures::executor::block_on(e.sync_round()))
            .expect("a round that stops short");
        assert!(report.stopped_unknown_version);
    }
    let key = format!("sealed/{}/{id}", w.vault_id);
    let kept = futures::executor::block_on(w.devices[1].state.get(&key)).expect("read");
    assert!(kept.is_none(), "unchecked bytes were kept");
}

/// A device that has not heard goes on writing, and every hundred changes it
/// writes down the whole library, which then lacks what the removed device
/// deleted. That summary is not taken by those who had heard.
#[test]
fn a_summary_from_a_device_that_had_not_heard_deletes_nothing() {
    let mut w = World::new(4);
    for n in 0..8 {
        w.write(0, &format!("other{n}.md"), "stays\n");
    }
    w.write(0, "gone.md", "to be deleted\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    let rows = w.pass_on(&fork, |w| {
        let gone = VaultPath::new("gone.md").unwrap();
        futures::executor::block_on(w.devices[1].vault.remove(&gone)).expect("deleted");
        w.round(1).expect("sends");
        w.round(2).expect("takes it");
        for n in 0..110 {
            w.write(2, "long.md", &format!("edit {n}\n"));
            w.h.wait_a_minute();
            w.round(2).expect("sends");
        }
    });
    assert!(rows.iter().any(|(_, kind, _)| *kind == 3), "a summary");
    w.inject(&rows);
    for device in [0, 3] {
        w.h.wait_a_minute();
        w.round(device).expect("reads");
        assert_eq!(w.read(device, "gone.md"), "to be deleted\n", "{device}");
    }
    let added = w.add(0);
    w.h.wait_a_minute();
    w.round(added).expect("reads");
    assert_eq!(w.read(added, "gone.md"), "to be deleted\n");
    // Once it hears, what was in the summary and was its own is sent again.
    w.settle(&[2, 3, 0, added]).expect("settles");
    for device in [0, 2, 3, added] {
        assert_eq!(w.read(device, "gone.md"), "to be deleted\n", "{device}");
        assert_eq!(w.read(device, "long.md"), "edit 109\n", "{device}");
    }
}

/// A server can name records without end, each naming the one before it.
#[test]
fn a_device_reads_only_so_much_of_key_records() {
    let mut w = World::new(3);
    let held = w.session(0);
    let key = held.key_for(1).expect("held");
    w.remove(0, 1).expect("removed");
    let mut records: Vec<Vec<u8>> = Vec::new();
    let mut rng = w.rng();
    // Forty records of a megabyte each.
    for epoch in 2..42 {
        let previous = records.last().map_or([0; 32], |record| {
            let hex = delu_crypt::sha256_hex(record);
            delu_crypt::hex_decode(&hex)
                .expect("hex")
                .try_into()
                .expect("32 bytes")
        });
        let record = seal_key_record(
            &mut rng,
            w.vault_id,
            &held.identity.signing,
            &key,
            &key,
            epoch,
            previous,
            &held.recovery_public,
            no_root(),
            &[],
            &vec![[0; 16]; 65_535],
        )
        .expect("record");
        records.push(record);
    }
    w.show_records(Some(records));
    let result = w.round(2);
    assert!(
        matches!(result, Err(EngineError::Client(ClientError::BadResponse))),
        "{result:?}"
    );
}
