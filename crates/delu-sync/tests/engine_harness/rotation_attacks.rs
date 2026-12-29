//! Attacks on the key change: what a removed device and a dishonest or
//! restored server try, alone and together.

use delu_crypt::b64_encode;
use delu_ports::{SecretStore, SecretValue};

use super::*;

/// Where a record's removed fingerprints start: version, epoch, signer, the
/// record before, chain link, recovery wrap, no root, count.
const REMOVED_AT: usize = 1 + 2 + 32 + 32 + 75 + 203 + 1 + 2;

impl World {
    pub(super) fn server_records(&self) -> Vec<Vec<u8>> {
        let server = self.h.server.lock().unwrap();
        let records = server.store.key_records(&self.vault_id, 0, usize::MAX);
        records.into_iter().map(|(_, bytes)| bytes).collect()
    }

    pub(super) fn show_records(&self, records: Option<Vec<Vec<u8>>>) {
        self.h.server.lock().unwrap().shown_records = records;
    }

    /// The fingerprints a device has noted as removed.
    pub(super) fn noted_removed(&self, device: usize) -> String {
        let key = format!("delu-sync/{}/removed", self.vault_id);
        futures::executor::block_on(self.devices[device].secrets.get(&key))
            .expect("read")
            .map_or_else(String::new, |value| value.expose().to_owned())
    }

    fn fingerprint_bytes(&mut self, device: usize) -> [u8; 16] {
        self.session(device).identity.fingerprint()
    }

    /// A removed device's changed client: its stored device list names its
    /// own wrap key as `victim`'s.
    fn poison_list(&mut self, device: usize, victim: usize) {
        let own = b64_encode(&self.session(device).identity.x_pub());
        let victim = self.fingerprint(victim);
        let key = format!("delu-sync/{}/roster", self.vault_id);
        let secrets = &self.devices[device].secrets;
        let stored = futures::executor::block_on(secrets.get(&key))
            .expect("read")
            .expect("a list");
        let mut list: serde_json::Value = serde_json::from_str(stored.expose()).expect("list");
        let entry = list
            .as_array_mut()
            .expect("entries")
            .iter_mut()
            .find(|e| e["fingerprint"] == victim.as_str())
            .expect("the victim is listed");
        entry["x25519_pub"] = own.into();
        futures::executor::block_on(secrets.set(&key, SecretValue::new(list.to_string())))
            .expect("poisoned");
    }

    /// The removal as the app makes it: the devices it names before the
    /// press go too.
    fn remove_as_shown(&mut self, by: usize, gone: usize) -> Vec<String> {
        let target = self.removed(gone);
        self.round(by).expect("round");
        let ask = vec![target.fingerprint.clone()];
        let named = self
            .with(by, |e| {
                futures::executor::block_on(e.unlisted_devices(&ask))
            })
            .expect("asked");
        let mut all = vec![target];
        all.extend(named.iter().map(|fingerprint| RemovedDevice {
            fingerprint: fingerprint.clone(),
            name: String::new(),
        }));
        self.with(by, |e| futures::executor::block_on(e.remove_devices(&all)))
            .expect("removed");
        named
    }

    pub(super) fn merge(&mut self, device: usize) -> Result<(), EngineError> {
        self.with(device, |e| {
            futures::executor::block_on(e.merge_with_server()).map(drop)
        })
    }
}

/// The record with its first removed fingerprint replaced, the chain link as
/// it was and no valid signature: what a server can write on its own.
fn with_removed(record: &[u8], fingerprint: [u8; 16]) -> Vec<u8> {
    let mut forged = record.to_vec();
    forged[REMOVED_AT..REMOVED_AT + 16].copy_from_slice(&fingerprint);
    forged
}

#[test]
fn a_removal_the_server_wrote_itself_is_not_believed() {
    let mut w = World::new(3);
    let other = w.fingerprint_bytes(2);
    let other_text = w.fingerprint(2);
    w.remove(0, 1).expect("removed");
    w.round(2).expect("follows");
    let honest = w.server_records();
    w.show_records(Some(vec![with_removed(&honest[0], other)]));
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    assert!(
        !w.noted_removed(0).contains(&other_text),
        "an unsigned removal was noted"
    );
    let _ = w.merge(0);
    assert!(!w.noted_removed(0).contains(&other_text));
    w.show_records(None);
    w.round(2).expect("still enrolled");
}

#[test]
fn a_new_device_believes_only_signed_removals() {
    let mut w = World::new(2);
    let laptop = w.fingerprint_bytes(0);
    let laptop_text = w.fingerprint(0);
    w.remove(0, 1).expect("removed");
    let again = w.add(0);
    let honest = w.server_records();
    w.show_records(Some(vec![with_removed(&honest[0], laptop)]));
    let _ = w.round(again);
    assert!(
        !w.noted_removed(again).contains(&laptop_text),
        "an unsigned removal was noted"
    );
}

/// The server is restored from before the removal, so it lets the removed
/// device in again, and that device posts a removal of its own first.
#[test]
fn after_a_restore_a_removed_device_cannot_hand_out_a_key() {
    let mut w = World::new(3);
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.h.restore(&backup);
    w.remove(1, 2).expect("an honest server takes it");
    let theirs = w.session(1).vault_key;
    let before = w.changes();
    w.write(0, "a.md", "not for the phone\n");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    assert!(w.merge(0).is_err(), "a removed device's key was accepted");
    assert_ne!(w.session(0).vault_key, theirs);
    assert!(w.round(0).is_err());
    assert_eq!(w.changes(), before, "nothing was sent");
}

/// The same, signing with a name nobody here has heard of.
#[test]
fn after_a_restore_a_removed_device_cannot_sign_under_a_new_name() {
    let mut w = World::new(3);
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.h.restore(&backup);
    let second = w.add(1);
    w.round(1).expect("publishes the list");
    w.round(second).expect("joins");
    w.remove(second, 2).expect("an honest server takes it");
    let theirs = w.session(second).vault_key;
    w.write(0, "a.md", "not for the phone\n");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    assert!(w.merge(0).is_err(), "its second identity was believed");
    assert_ne!(w.session(0).vault_key, theirs);
}

/// The device that approved another puts its own wrap key in that device's
/// place in the list, then is removed.
#[test]
fn a_removed_device_is_not_wrapped_to_under_another_devices_name() {
    let mut w = World::new(2);
    let second = w.add(1);
    w.poison_list(1, second);
    w.round(1).expect("publishes the poisoned list");
    let held = w.session(1);
    let victim = w.fingerprint_bytes(second);
    let signer = w.session(0).identity.ed_pub();
    w.remove_as_shown(0, 1);
    let record = w.server_records().remove(0);
    let opened = KeyRecord::parse(&record).expect("record").open(
        w.vault_id,
        2,
        &[signer],
        &held.vault_key,
        Reader::Device(victim),
        &held.identity.x_secret,
    );
    assert!(opened.is_err(), "the removed device opened the new key");
}

/// The same with a server that helps: it says the victim registered the
/// removed device's wrap key, and the device removing never added the victim.
#[test]
fn a_removed_device_and_the_server_cannot_take_another_devices_new_key() {
    let mut w = World::new(3);
    let held = w.session(0);
    let victim = w.fingerprint_bytes(2);
    let victim_text = w.fingerprint(2);
    w.poison_list(0, 2);
    w.write(0, "a.md", "sent with the poisoned list\n");
    w.round(0).expect("publishes the poisoned list");
    w.round(1).expect("reads it");
    let signer = w.session(1).identity.ed_pub();
    w.h.server.lock().unwrap().shown_wrap_key = Some((victim_text, held.identity.x_pub()));
    w.remove_as_shown(1, 0);
    let record = w.server_records().remove(0);
    let opened = KeyRecord::parse(&record).expect("record").open(
        w.vault_id,
        2,
        &[signer],
        &held.vault_key,
        Reader::Device(victim),
        &held.identity.x_secret,
    );
    assert!(opened.is_err(), "the removed device opened the new key");
}

/// A device puts its own entry right as soon as it syncs.
#[test]
fn a_device_restores_its_own_entry_in_the_list() {
    let mut w = World::new(2);
    let second = w.add(1);
    w.poison_list(1, second);
    w.round(1).expect("publishes the poisoned list");
    w.round(second).expect("publishes its own entry again");
    assert_eq!(w.remove_as_shown(0, 1), Vec::<String>::new());
    w.round(second).expect("got the new key");
    assert_eq!(w.session(second).epoch, 2);
}

/// A device that was only paired, and has not synced, cannot be given the new
/// key. It is named before the person confirms, and goes with the removal: it
/// does not stay on the server, able to delete the synced copy.
#[test]
fn a_device_left_without_the_key_is_named_and_goes() {
    let mut w = World::new(3);
    let new = w.add(2);
    let fingerprint = w.fingerprint(new);
    assert_eq!(w.remove_as_shown(0, 1), vec![fingerprint]);
    assert!(is_revoked(&w.round(new)));
}

/// One that turns up after the person was shown the others goes too: the
/// removal is not refused for it.
#[test]
fn a_device_nobody_named_does_not_stop_a_removal() {
    let mut w = World::new(3);
    let new = w.add(2);
    w.remove(0, 1).expect("removed");
    assert_eq!(w.server_epoch(), 2);
    assert!(is_revoked(&w.round(new)));
}

/// The removed device was added and removed after the backup, so the restored
/// server has never heard of it. It still holds the key the server is back to.
#[test]
fn a_removal_the_restored_server_never_heard_of_still_changes_the_key() {
    let mut w = World::new(2);
    let backup = w.h.backup();
    let phone = w.add(0);
    w.round(phone).expect("joins");
    w.round(0).expect("hears of it");
    let held = w.keys_of(phone);
    w.remove(0, phone).expect("removed");
    w.h.restore(&backup);
    w.write(0, "a.md", "not for the phone\n");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    let since = w.last_seq();
    w.merge(0).expect("merge");
    w.round(0).expect("sends");
    assert_ne!(w.rows_after(since), Vec::new());
    w.assert_closed_to(&held, since);
}

/// A server that drops a device from its list, with no record, does not get
/// the removal reported done while the key stays.
#[test]
fn a_removal_is_not_done_until_the_key_has_changed() {
    let mut w = World::new(3);
    let phone = w.fingerprint_bytes(1);
    let gone = w.removed(1);
    let held = w.keys_of(1);
    w.round(0).expect("in step");
    w.h.server
        .lock()
        .unwrap()
        .store
        .remove_device(&w.vault_id, &phone)
        .expect("dropped behind the back");
    let result = w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    });
    if result.is_ok() {
        let since = w.last_seq();
        w.write(0, "a.md", "not for the phone\n");
        w.round(0).expect("sends");
        w.assert_closed_to(&held, since);
    }
}

/// A manifest still waiting from before the server went back is sealed under
/// a key that its epoch number no longer means. A deletion sends no other
/// blob, so nothing but the key tells this device that the server went back.
#[test]
fn a_waiting_manifest_from_a_lost_key_is_never_stored() {
    let mut w = World::new(3);
    w.write(0, "goes.md", "deleted later\n");
    w.write(0, "stays.md", "kept\n");
    for device in [0, 1, 2, 0] {
        w.round(device).expect("settle");
    }
    let backup = w.h.backup();
    w.remove(0, 2).expect("removed");
    futures::executor::block_on(
        w.devices[0]
            .vault
            .remove(&VaultPath::new("goes.md").unwrap()),
    )
    .expect("deleted");
    w.h.arm_manifest_failure();
    assert!(w.round(0).is_err(), "the manifest never landed");
    // The other device hears of the removal; this one reads nothing more.
    w.round(1).expect("follows");
    w.h.restore(&backup);
    assert!(matches!(w.round(1), Err(EngineError::Rollback)));
    w.merge(1).expect("removes it again, with another key");
    let before = w.changes();
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    assert_eq!(w.changes(), before, "sealed under a lost key and stored");
    w.write(1, "new.md", "carries on\n");
    w.round(1).expect("nothing it cannot open");
    w.merge(0).expect("merge");
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    assert_eq!(w.read(1, "stays.md"), "kept\n");
    assert_eq!(w.read(0, "new.md"), "carries on\n");
}

#[test]
fn an_older_server_is_named_as_such() {
    let mut w = World::new(1);
    w.h.server.lock().unwrap().old_server = true;
    w.write(0, "a.md", "kept\n");
    let result = w.round(0);
    assert!(
        matches!(result, Err(EngineError::Client(ClientError::OldServer))),
        "{result:?}"
    );
}

/// An older server has no route for the removal either. Nothing is removed.
#[test]
fn a_removal_on_an_older_server_is_named_as_such() {
    let mut w = World::new(2);
    w.h.server.lock().unwrap().old_server = true;
    let result = w.remove(0, 1);
    assert!(
        matches!(result, Err(EngineError::Client(ClientError::OldServer))),
        "{result:?}"
    );
}

impl World {
    /// The recovery public key this device holds.
    fn recovery_copy(&mut self, device: usize) -> [u8; 32] {
        self.session(device).recovery_public
    }

    /// Rewrites the recovery public key a device holds: what a changed client
    /// does to the copy it hands to the next device.
    fn swap_recovery_copy(&mut self, device: usize, public: [u8; 32]) {
        let key = format!("delu-sync/{}/vault-key", self.vault_id);
        let secrets = &self.devices[device].secrets;
        let stored = futures::executor::block_on(secrets.get(&key))
            .expect("read")
            .expect("stored");
        let mut keys: serde_json::Value = serde_json::from_str(stored.expose()).unwrap();
        keys["recovery"] = b64_encode(&public).into();
        futures::executor::block_on(secrets.set(&key, SecretValue::new(keys.to_string())))
            .expect("swapped");
    }
}

/// The device that adds another hands over the recovery public key, and can
/// hand over its own. A removal does not wrap the new key to it, and recovering
/// with the recovery key is the way out.
#[test]
fn a_device_that_hands_over_its_own_recovery_key_gets_no_new_key() {
    let mut w = World::new(1);
    let honest = w.recovery_copy(0);
    let planted = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from([3; 32]));
    w.swap_recovery_copy(0, planted.to_bytes());
    let new = w.add(0);
    w.round(new).expect("joins");
    let refused = w.remove(new, 0);
    assert!(
        // The adder's name as its own rounds give it (`World::with`).
        matches!(&refused, Err(EngineError::RecoveryKeyDiffers { added_by }) if added_by == "Device"),
        "{refused:?}"
    );
    assert_eq!(w.server_epoch(), 1, "nothing was removed");

    let back = w.recover().expect("recovered");
    assert_eq!(w.recovery_copy(back), honest);
    w.round(back).expect("joins");
    w.remove_as_shown(back, 0);
    assert_eq!(w.server_epoch(), 2);
}

/// A server that lies about its copy stops a device that was handed its own,
/// and nothing else: the device that made the vault, and one that recovered,
/// read theirs off the recovery key.
#[test]
fn a_server_that_lies_about_the_recovery_key_does_not_block_a_removal_for_ever() {
    let mut w = World::new(3);
    w.h.server.lock().unwrap().shown_recovery = Some([5; 32]);
    let refused = w.remove(1, 2);
    assert!(
        matches!(refused, Err(EngineError::RecoveryKeyDiffers { .. })),
        "{refused:?}"
    );
    assert_eq!(w.server_epoch(), 1, "nothing was removed");
    let back = w.recover_staying(&[0, 1, 2]).expect("recovered");
    w.round(back).expect("joins");
    w.round(0).expect("hears of it");
    w.remove_as_shown(back, 2);
    // The key the Recover owed, then the removal's.
    assert_eq!(w.server_epoch(), 3);
    w.round(0).expect("follows");
    w.remove(0, 1).expect("the one that made the vault");
}

/// A device added after the backup saw a key the restored server never had.
/// Adding it again replaces its keys, and what it synced is still sealed
/// under the lost one.
#[test]
fn a_device_added_again_after_a_lost_key_can_still_join() {
    let mut w = World::new(2);
    let backup = w.h.backup();
    let phone = w.add(0);
    w.round(phone).expect("joins");
    w.round(0).expect("hears of it");
    w.remove(0, 1).expect("removed");
    w.write(phone, "shared.md", "from the phone\n");
    w.round(phone).expect("sends under the new key");
    w.write(phone, "offline.md", "not yet synced\n");
    w.h.restore(&backup);
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.merge(0).expect("merge");
    w.round(0).expect("sends");
    assert!(w.round(phone).is_err(), "unknown to the restored server");
    w.add_again(phone, &[0]);
    w.round(phone).expect("syncs");
    w.round(0).expect("reads");
    for device in [0, phone] {
        assert_eq!(w.read(device, "shared.md"), "from the phone\n");
        assert_eq!(w.read(device, "offline.md"), "not yet synced\n");
    }
}

/// A removed device added back still has what it synced before, sealed under
/// a key from before its new one.
#[test]
fn a_removed_device_added_back_syncs_again() {
    let mut w = World::new(2);
    w.write(1, "old.md", "from before\n");
    w.round(1).expect("sends");
    w.round(0).expect("reads");
    w.remove(0, 1).expect("removed");
    w.write(1, "offline.md", "written while removed\n");
    w.add_again(1, &[0]);
    w.round(1).expect("syncs");
    w.round(0).expect("reads");
    assert_eq!(w.read(0, "offline.md"), "written while removed\n");
    assert_eq!(w.read(1, "old.md"), "from before\n");
}

/// The server is restored, and a device added since changes the key. An older
/// device cannot tell it from a removed one under a new name, takes nothing,
/// and is told which way leads on. What was written there since the stop is
/// still there, and is sent once it is added again.
#[test]
fn a_key_from_a_device_added_after_a_restore_is_named_as_one_never_seen() {
    let mut w = World::new(3);
    w.write(0, "shared.md", "one\nthe line\nthree\n");
    for device in [0, 1, 2] {
        w.round(device).expect("settle");
    }
    let backup = w.h.backup();
    w.remove(0, 2).expect("removed");
    w.h.restore(&backup);
    let new = w.add(1);
    w.round(new).expect("joins");
    w.remove_as_shown(new, 1);
    w.write(new, "shared.md", "one\nfrom the new device\nthree\n");
    w.round(new).expect("sends");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    let refused = w.merge(0);
    assert!(
        matches!(
            refused,
            Err(EngineError::Client(ClientError::UnfamiliarSigner))
        ),
        "{refused:?}"
    );
    w.write(0, "shared.md", "one\nfrom the old device\nthree\n");
    w.write(0, "offline.md", "written while stopped\n");
    w.add_again(0, &[new]);
    for device in [0, new, 0] {
        w.round(device).expect("syncs");
    }
    for device in [0, new] {
        let text = w.files_text(device);
        for line in [
            "from the old device",
            "from the new device",
            "written while stopped",
        ] {
            assert!(text.contains(line), "{device} lost {line}: {text}");
        }
    }
}

/// A server that went back and then changed the key is told as one that went
/// back, so Merge and sync is offered, not as a key that could not be checked.
#[test]
fn a_server_that_went_back_and_changed_the_key_is_named_as_gone_back() {
    let mut w = World::new(3);
    let backup = w.h.backup();
    w.write(1, "shared.md", "sent after the backup\n");
    w.round(1).expect("sends");
    w.round(1).expect("in step");
    w.h.restore(&backup);
    w.round(2).expect("in step");
    let new = w.add(2);
    w.round(new).expect("joins");
    w.remove_as_shown(new, 2);
    let stopped = w.round(1);
    assert!(matches!(stopped, Err(EngineError::Rollback)), "{stopped:?}");
    assert!(matches!(
        w.merge(1),
        Err(EngineError::Client(ClientError::UnfamiliarSigner))
    ));
    w.add_again(1, &[new]);
    w.round(1).expect("syncs");
    w.round(new).expect("reads");
    assert!(w.files_text(new).contains("sent after the backup"));
}

/// What a device kept from before need not join up with what it reads after
/// being added again: the question before its first round still has an answer.
#[test]
fn a_device_added_again_can_count_what_it_shares() {
    let mut w = World::new(3);
    for device in [0, 1, 2] {
        let text = format!("{}\nentry{device}\n", w.read(device, "shared.md"));
        w.write(device, "shared.md", &text);
    }
    w.h.arm_manifest_failure();
    let _ = w.round(1);
    w.h.disarm_manifest_failure();
    w.round(2).expect("approver");
    let new = w.add(2);
    w.round(new).expect("joins");
    w.round(new).expect("again");
    w.round(1).expect("resends");
    // Both are named: whether the merged list still holds the new device
    // depends on which head's list the merge takes.
    w.round(0).expect("in step");
    let gone = [w.removed(1), w.removed(new)];
    w.with(0, |e| futures::executor::block_on(e.remove_devices(&gone)))
        .expect("removed");
    for device in [0, 2] {
        w.round(device).expect("follows");
    }
    assert!(is_revoked(&w.round(new)));
    w.add_again(new, &[0]);
    w.round(new).expect("syncs");
}

/// History long enough to be trimmed, under three keys: a device that was
/// away for both changes, and one added afterwards, end with every line.
#[test]
fn history_trimmed_under_older_keys_loses_nothing() {
    let mut w = World::new(4);
    let mut lines = Vec::new();
    let mut fill = |w: &mut World, part: &str| {
        for number in 0..105 {
            let line = format!("{part} {number}");
            let text = format!("{}{line}\n", w.read(0, "long.md"));
            w.write(0, "long.md", &text);
            w.round(0).expect("sends");
            lines.push(line);
        }
    };
    w.round(1).expect("in step");
    fill(&mut w, "first key");
    w.round(1).expect("reads");
    w.write(1, "away.md", "written while away\n");
    w.remove(0, 3).expect("removed");
    fill(&mut w, "second key");
    w.remove(0, 2).expect("removed");
    fill(&mut w, "third key");
    w.round(1).expect("catches up");
    w.round(0).expect("reads");
    let new = w.add(0);
    w.round(new).expect("joins");
    let kept = w.stored_manifests(0);
    assert!(kept < lines.len(), "nothing was trimmed: {kept} kept");
    for device in [0, 1, new] {
        let text = w.files_text(device);
        for line in lines
            .iter()
            .map(String::as_str)
            .chain(["written while away"])
        {
            assert!(text.contains(line), "{device} lost {line}");
        }
    }
}
