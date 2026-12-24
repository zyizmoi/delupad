//! Recover with the recovery key, against a thief's device and against an
//! attempt that stopped halfway.

use delu_crypt::{BlobId, Kind, device_fingerprint};

use super::*;

/// A list signed by device `by`, sealed as under key `epoch`.
fn signed_list(w: &mut World, by: usize, blob: BlobId, epoch: u16) -> Vec<u8> {
    let session = w.session(by);
    let mut rng = w.rng();
    let list = delu_crypt::seal(
        &mut rng,
        session.vault_key.as_bytes(),
        Kind::SnapshotManifest,
        epoch,
        w.vault_id,
        blob,
        b"{}",
    )
    .expect("seals");
    delu_crypt::sign_change(&session.identity.signing, w.vault_id, blob, list)
        .expect("signs")
        .0
}

/// What a thief holding device 1 can leave on a library that has had no key
/// change: a signed list saying it is sealed with key 5, which does not exist.
/// Put straight into the store, as on a server that takes it: ours does not.
fn add_a_list_of_a_key_that_is_not_there(w: &mut World) {
    let blob = BlobId::from_bytes([61; 16]);
    let list = signed_list(w, 1, blob, 5);
    let sender = device_fingerprint(&w.session(1).identity.ed_pub());
    let mut server = w.h.server.lock().unwrap();
    server
        .store
        .put_blob(&w.vault_id, blob, list, Kind::SnapshotManifest.byte());
    server
        .store
        .commit_blob(&w.vault_id, &blob, &sender)
        .expect("stored");
}

#[test]
fn a_list_of_a_key_that_is_not_there_does_not_hide_the_devices() {
    let mut w = World::new(2);
    add_a_list_of_a_key_that_is_not_there(&mut w);
    let kept = Kept::new();
    let mut rng = w.rng();
    let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
    let found = futures::executor::block_on(client.look(w.vault_id, &w.recovery)).expect("looks");
    assert!(
        found.devices.is_some(),
        "one bad list must not make every device go"
    );
}

#[test]
fn a_list_of_a_key_that_is_not_there_cannot_stop_recover() {
    let mut w = World::new(2);
    add_a_list_of_a_key_that_is_not_there(&mut w);
    // The server signs the others out before the lists are read, so a failure
    // after that leaves the person with no device and no way back in.
    recover_keeping(&mut w, &Kept::new(), &[0]);
}

#[test]
fn a_recover_that_never_reached_the_server_signs_nobody_out_later() {
    let mut w = World::new(3);
    let kept = Kept::new();
    w.h.server.lock().unwrap().refuse_recovery = true;
    {
        let mut rng = w.rng();
        let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
        futures::executor::block_on(client.recover(w.vault_id, &w.recovery, &[]))
            .expect_err("the request fails");
    }
    w.h.server.lock().unwrap().refuse_recovery = false;
    w.h.wait_a_minute();

    // The person gives up on the key and adds this device with a code.
    let mut approver = w.session(0);
    let mut rng_a = w.rng();
    let mut rng_b = w.rng();
    pair_b(
        &w.h,
        &w.devices[0].secrets,
        &kept.secrets,
        &mut rng_a,
        &mut rng_b,
        &mut approver,
    );
    w.devices.push(kept);
    let joined = w.devices.len() - 1;
    w.round(joined).expect("the joined device syncs");
    finish_recovery(&mut w, joined).expect("nothing to finish");

    for device in 0..3 {
        w.round(device)
            .unwrap_or_else(|error| panic!("device {device} was signed out: {error:?}"));
    }
}

/// Recover reads everything it needs first: a server that fails on a list is
/// found out before any device is signed out.
#[test]
fn a_recover_that_cannot_read_the_lists_signs_nobody_out() {
    let mut w = World::new(2);
    let newest = w
        .rows_after(0)
        .into_iter()
        .rev()
        .map(|(_, blob)| blob)
        .find(|blob| {
            let sealed = w.h.stored_blob(&w.vault_id, blob);
            parse_header(&sealed).expect("envelope").kind_byte == Kind::SnapshotManifest.byte()
        })
        .expect("a list");
    w.h.server.lock().unwrap().broken.push(newest);
    let kept = Kept::new();
    {
        let mut rng = w.rng();
        let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
        let error = futures::executor::block_on(client.recover(w.vault_id, &w.recovery, &[]))
            .expect_err("cannot read");
        assert!(!matches!(error, ClientError::Unfinished(_)), "{error:?}");
    }
    w.h.server.lock().unwrap().broken.clear();
    for device in 0..2 {
        w.round(device)
            .unwrap_or_else(|error| panic!("device {device} was signed out: {error:?}"));
    }
}

/// A device that was enrolled keeps the keys it had until the server took the
/// recovery: an older server, or none that answers, leaves it as it was.
#[test]
fn a_refused_recover_keeps_the_keys_this_device_had() {
    let mut w = World::new(2);
    let before = w.fingerprint(0);
    w.h.server.lock().unwrap().refuse_recovery = true;
    {
        let mut rng = w.rng();
        let mut client = w.h.client(&w.devices[0].secrets, &mut rng, "Device");
        futures::executor::block_on(client.recover(w.vault_id, &w.recovery, &[]))
            .expect_err("the request fails");
    }
    w.h.server.lock().unwrap().refuse_recovery = false;
    assert_eq!(w.fingerprint(0), before);
    w.round(0).expect("syncs as before");
}

/// The reply is lost: the same request is sent again, and the key then changes
/// for this device and those kept.
#[test]
fn a_lost_reply_is_asked_again() {
    let mut w = World::new(3);
    let held = w.keys_of(2);
    w.h.server.lock().unwrap().lose_recovery_reply = true;
    let new = w.recover_staying(&[1]).expect("recovered");
    w.round(new).expect("reads");
    finish_recovery(&mut w, new).expect("a new key");
    assert_eq!(w.server_epoch(), 2);
    let since = w.last_seq();
    w.write(new, "a.md", "after\n");
    w.round(new).expect("sends");
    w.round(1).expect("the kept one follows");
    w.assert_closed_to(&held, since);
}

/// A server that leaves a thief's device out when the person chooses, and lists
/// it when the key changes, gets it no key.
#[test]
fn a_device_the_server_hid_gets_no_new_key() {
    let mut w = World::new(3);
    let thief = w.fingerprint(2);
    let thief_key = device_fingerprint(&w.session(2).identity.ed_pub());
    w.h.server.lock().unwrap().hidden_device = Some(thief.clone());
    let new = w.recover_staying(&[1]).expect("recovered");
    w.round(new).expect("reads");
    {
        let mut server = w.h.server.lock().unwrap();
        server.hidden_device = None;
        server.extra_device = Some(thief);
    }
    finish_recovery(&mut w, new).expect("a new key");
    let records = w.server_records();
    let record = KeyRecord::parse(records.last().expect("a record")).expect("record");
    assert!(record.members().all(|member| member != thief_key));
}

/// A device approved here after the recovery, before the key changed, is one
/// the person added: it gets the new key.
#[test]
fn a_device_approved_here_after_a_recovery_keeps_syncing() {
    let mut w = World::new(2);
    let new = w.recover().expect("recovered");
    w.round(new).expect("reads");
    let added = w.add(new);
    w.round(added).expect("joins");
    w.round(new).expect("hears of it");
    finish_recovery(&mut w, new).expect("a new key");
    assert_eq!(w.server_epoch(), 2);
    w.round(added).expect("follows");
    assert_eq!(w.session(added).epoch, 2);
}

/// A device can send lists without end: a recovery key reads the newest of each
/// and no more.
#[test]
fn a_thiefs_lists_without_end_are_not_all_read() {
    let mut w = World::new(2);
    let identity = w.session(1).identity;
    for n in 0..40 {
        let blob = BlobId::from_bytes([100 + n; 16]);
        let list = signed_list(&mut w, 1, blob, 1);
        let now = *w.h.clock.now.lock().unwrap();
        raw_put(&w.h, &identity, w.vault_id, blob, &list, now);
    }
    w.h.wait_a_minute();
    let before = w.h.server.lock().unwrap().single_reads;
    let kept = Kept::new();
    let mut rng = w.rng();
    let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
    let found = futures::executor::block_on(client.look(w.vault_id, &w.recovery)).expect("looks");
    assert_eq!(found.devices.map(|d| d.len()), Some(2));
    let read = w.h.server.lock().unwrap().single_reads - before;
    assert!(read <= 4, "{read} lists read");
}

/// A thief's removal is real: it starts a new history. Its record does not open
/// with the recovery key, so the library comes back as it was before it, and
/// only for reading. Written from the code, to be run.
#[test]
fn recover_after_a_removal_the_key_cannot_open_reads_what_was_there_before() {
    let mut w = World::new(2);
    w.write(0, "one.md", "kept\n");
    w.round(0).expect("sends");
    w.round(1).expect("takes");
    w.remove(1, 0).expect("the thief removes the person");
    let mut record = w.server_records().remove(0);
    *record.last_mut().expect("signed") ^= 1;
    w.h.server.lock().unwrap().shown_records = Some(vec![record]);
    let new = w.recover().expect("recovered");
    assert!(w.session(new).newer_missing);
    w.round(new).expect("reads");
    assert_eq!(w.read(new, "one.md"), "kept\n");
}

/// The sheet shows a kept device as one that can stay, going by every list the
/// key reads. The key change must go by the same, or one list written without
/// it signs it out although the person ticked it.
#[test]
fn a_thiefs_list_cannot_sign_out_a_kept_device() {
    let mut w = World::new(3);
    // Device 2, the thief's, publishes a list without device 1, which is not
    // running, so nothing puts it back. The thief forges it here by taking
    // device 1 for removed in its own store.
    let left_out = vec![w.removed(1)];
    let key = format!("delu-sync/{}/removed", w.vault_id);
    let text = serde_json::to_string(&left_out).expect("serialises");
    futures::executor::block_on(w.devices[2].secrets.set(&key, SecretValue::new(text)))
        .expect("saved");
    w.round(2).expect("publishes its list");

    let new = w.recover_staying(&[1]).expect("recovered");
    w.round(new).expect("reads");
    finish_recovery(&mut w, new).expect("a new key");
    w.round(1).expect("the person kept it");
}

/// The first sync after a Recover waits for a yes, and the key with it. A
/// device a kept one adds meanwhile is the person's own.
#[test]
fn a_device_a_kept_one_added_before_the_new_key_keeps_syncing() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    let added = w.add(1);
    w.round(added).expect("joins");
    w.round(1).expect("hears of it");
    w.round(new).expect("reads");
    finish_recovery(&mut w, new).expect("a new key");
    w.round(added).expect("the person added it");
}

/// A later Recover is the later choice. One left unfinished before it, here by
/// a quit between the first round and the new key, must not undo it.
#[test]
fn an_unfinished_recover_does_not_sign_out_a_later_one() {
    let mut w = World::new(2);
    let first = w.recover().expect("recovered");
    w.round(first).expect("reads");
    w.h.wait_a_minute();
    let second = w.recover_staying(&[first]).expect("recovered again");
    w.round(second).expect("reads");
    finish_recovery(&mut w, second).expect("a new key");
    w.round(first).expect("kept by the second");
    finish_recovery(&mut w, first).expect("nothing left to do");
    w.round(second).expect("the later choice stands");
}
