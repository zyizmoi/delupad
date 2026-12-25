//! Recover with the recovery key, against a thief's device and against an
//! attempt that stopped halfway.

use std::collections::BTreeMap;

use delu_crypt::{BlobId, Kind, Recipient, device_fingerprint, seal_key_record};
use delu_sync::client::own_roster_entry;
use delu_sync::engine::{KeyOwed, RoundReport};
use delu_sync::manifest::{MANIFEST_VERSION, SnapshotManifest};
use futures::executor::block_on;

use super::super::server_restore::{Fuse, Fused};
use super::*;

/// A round, with what it has to say.
fn report(w: &mut World, device: usize) -> Result<RoundReport, EngineError> {
    w.with(device, |e| block_on(e.sync_round()))
}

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
    change_key(&mut w, joined).expect("nothing to finish");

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
    w.round(new).expect("changes the key and reads");
    change_key(&mut w, new).expect("a new key");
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
    {
        let mut server = w.h.server.lock().unwrap();
        server.hidden_device = None;
        server.extra_device = Some(thief);
    }
    change_key(&mut w, new).expect("a new key");
    let records = w.server_records();
    let record = KeyRecord::parse(records.last().expect("a record")).expect("record");
    assert!(record.members().all(|member| member != thief_key));
}

/// A device approved here after the recovery is one the person added: it has
/// the new key.
#[test]
fn a_device_approved_here_after_a_recovery_keeps_syncing() {
    let mut w = World::new(2);
    let new = w.recover().expect("recovered");
    w.round(new).expect("changes the key and reads");
    let added = w.add(new);
    w.round(added).expect("joins");
    w.round(new).expect("hears of it");
    assert_eq!(w.server_epoch(), 2);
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
    change_key(&mut w, new).expect("a new key");
    w.round(1).expect("the person kept it");
}

/// Until the key changes, a kept device is refused when it adds one. After it,
/// the device is added.
#[test]
fn a_device_a_kept_one_adds_waits_for_the_new_key() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    let session = w.session(1);
    let mut rng = w.rng();
    let mut client = w.h.client(&w.devices[1].secrets, &mut rng, "Device");
    let refused = block_on(client.open_pairing(&session)).expect_err("waits");
    assert!(
        matches!(&refused, ClientError::Rejected { code, .. } if code == "recover_waiting"),
        "{refused:?}"
    );
    w.round(new).expect("changes the key");
    w.round(1).expect("follows");
    let added = w.add(1);
    w.round(added).expect("the person added it");
    assert_eq!(w.session(added).epoch, 2);
}

/// A later Recover is the later choice. One whose key change is still owed
/// does not undo it: it says to use the key again.
#[test]
fn an_unfinished_recover_does_not_sign_out_a_later_one() {
    let mut w = World::new(2);
    let first = w.recover().expect("recovered");
    // Its list and new copy arrive, and the key change itself does not.
    w.h.server.lock().unwrap().refuse_removals = true;
    w.round(first).expect("reads only");
    w.h.server.lock().unwrap().refuse_removals = false;
    w.h.wait_a_minute();
    let second = w.recover_staying(&[first]).expect("recovered again");
    let waiting = report(&mut w, first).expect("reads");
    assert_eq!(waiting.key_owed, Some(KeyOwed::RecoveredElsewhere));
    w.round(second).expect("changes the key");
    let refused = w.round(first);
    assert!(
        matches!(
            refused,
            Err(EngineError::Client(ClientError::RecoveredElsewhere))
        ),
        "{refused:?}"
    );
    w.round(second).expect("the later choice stands");
}

/// A record for the next key signed by device `signer`, wrapped to device
/// `to`, on a server that helps.
fn forge_for(w: &mut World, signer: usize, to: usize) {
    let thief = w.session(signer);
    let reader = w.session(to);
    let mut rng = w.rng();
    let new = VaultKey::generate(&mut rng).expect("key");
    let recipient = Recipient {
        fingerprint: reader.identity.fingerprint(),
        x25519_public: reader.identity.x_pub(),
    };
    let record = seal_key_record(
        &mut rng,
        w.vault_id,
        &thief.identity.signing,
        &thief.vault_key,
        &new,
        2,
        [0; 32],
        &reader.recovery_public,
        no_root(),
        &[recipient],
        &[],
    )
    .expect("record");
    let mut server = w.h.server.lock().unwrap();
    server
        .store
        .add_key_record(&w.vault_id, 2, record)
        .expect("forged");
}

#[test]
fn a_waiting_recover_takes_no_key_from_a_device_not_ticked() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[0]).expect("recovered");
    forge_for(&mut w, 1, new);
    let refused = w.round(new);
    assert!(
        matches!(
            refused,
            Err(EngineError::Client(ClientError::RecoveredElsewhere))
        ),
        "{refused:?}"
    );
    let session = w.session(new);
    assert_eq!(session.epoch, 1);
    assert!(session.recover.is_some());
}

/// A server that ignores the shut door gains nothing by it.
#[test]
fn a_device_let_in_during_the_wait_gets_no_key() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    w.h.server
        .lock()
        .unwrap()
        .store
        .set_recovering(&w.vault_id, None)
        .expect("opens");
    let added = w.add(1);
    let fingerprint = w.fingerprint(added);
    let key = device_fingerprint(&w.session(added).identity.ed_pub());
    let done = report(&mut w, new).expect("changes the key");
    assert_eq!(done.signed_out, [fingerprint]);
    let records = w.server_records();
    let record = KeyRecord::parse(records.last().expect("a record")).expect("record");
    assert!(record.members().all(|member| member != key));
    assert!(is_revoked(&w.round(added)));
}

/// A removal wraps its key to whoever the server lists, so what a Recover
/// owes is made first.
#[test]
fn a_removal_while_the_change_waits_makes_it_first() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    w.h.server.lock().unwrap().refuse_removals = true;
    w.round(new).expect("reads only");
    {
        let mut server = w.h.server.lock().unwrap();
        server.refuse_removals = false;
        server
            .store
            .set_recovering(&w.vault_id, None)
            .expect("opens");
    }
    let added = w.add(1);
    w.round(added).expect("joins");
    let key = device_fingerprint(&w.session(added).identity.ed_pub());
    w.remove(new, 1).expect("removed");
    for bytes in w.server_records() {
        let record = KeyRecord::parse(&bytes).expect("record");
        assert!(record.members().all(|member| member != key));
    }
}

/// Whether the server is full or refuses the change every time, nothing of this
/// device's is sent, and reading works.
#[test]
fn a_waiting_recover_sends_no_notes() {
    for full in [true, false] {
        let mut w = World::new(2);
        w.write(1, "b.md", "theirs\n");
        w.round(1).expect("sends");
        let refuse = |w: &World, on: bool| {
            if full {
                w.h.set_full(on);
            } else {
                w.h.server.lock().unwrap().refuse_removals = on;
            }
        };
        refuse(&w, true);
        let new = w.recover_staying(&[1]).expect("recovered");
        w.write(new, "a.md", "waits\n");
        for _ in 0..2 {
            let waiting = report(&mut w, new).expect("reads");
            let why = if full {
                KeyOwed::ServerFull
            } else {
                KeyOwed::NotMade
            };
            assert_eq!(waiting.key_owed, Some(why));
            assert_eq!(waiting.published, None);
        }
        assert_eq!(w.read(new, "b.md"), "theirs\n");
        refuse(&w, false);
        w.round(1).expect("takes what there is");
        assert!(!w.has(1, "a.md"), "full: {full}");
        assert_eq!(w.server_epoch(), 1);
        w.round(new).expect("changes the key and sends");
        w.round(1).expect("follows");
        assert_eq!(w.read(1, "a.md"), "waits\n");
    }
}

#[test]
fn a_thiefs_newer_version_does_not_stop_the_new_key() {
    let mut w = World::new(3);
    w.send_newer(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    w.round(new).expect("changes the key");
    assert_eq!(w.server_epoch(), 2);

    // One from a kept device still does.
    let mut w = World::new(3);
    w.send_newer(1);
    let new = w.recover_staying(&[1]).expect("recovered");
    let waiting = report(&mut w, new).expect("reads");
    assert_eq!(waiting.key_owed, Some(KeyOwed::NotMade));
    assert_eq!(w.server_epoch(), 1);
}

/// More devices than one removal names: the change names as many as it may.
#[test]
fn a_list_of_a_hundred_devices_does_not_stop_the_new_key() {
    let mut w = World::new(3);
    let thief = w.session(2);
    let roster = (100..200_u8)
        .map(|n| {
            let ghost = DeviceIdentity {
                signing: ed25519_dalek::SigningKey::from_bytes(&[n; 32]),
                x_secret: thief.identity.x_secret.clone(),
            };
            own_roster_entry(&ghost, "Ghost")
        })
        .collect();
    let list = SnapshotManifest {
        v: MANIFEST_VERSION,
        key_epoch: 1,
        at: 0,
        device: w.fingerprint(2),
        device_name: "Device".into(),
        parents: Vec::new(),
        parent_hashes: BTreeMap::new(),
        files: BTreeMap::new(),
        roster,
        left_out: BTreeMap::new(),
        extra: serde_json::Map::new(),
    }
    .encode();
    let blob = BlobId::from_bytes([98; 16]);
    let mut rng = w.rng();
    let sealed = delu_crypt::seal(
        &mut rng,
        thief.vault_key.as_bytes(),
        Kind::SnapshotManifest,
        1,
        w.vault_id,
        blob,
        &list,
    )
    .expect("seals");
    let (sealed, _) =
        delu_crypt::sign_change(&thief.identity.signing, w.vault_id, blob, sealed).expect("signs");
    let now = *w.h.clock.now.lock().unwrap();
    raw_put(&w.h, &thief.identity, w.vault_id, blob, &sealed, now);
    w.h.wait_a_minute();

    let new = w.recover_staying(&[1]).expect("recovered");
    w.round(new).expect("changes the key");
    assert_eq!(w.server_epoch(), 2);
    let records = w.server_records();
    let record = KeyRecord::parse(records.last().expect("a record")).expect("record");
    assert_eq!(record.removed().len(), 64);
}

/// The key has changed by the time the person is asked about the first sync,
/// and nothing of the folder was read for it or written.
#[test]
fn the_key_changes_before_the_first_sync_is_confirmed() {
    let mut w = World::new(2);
    w.write(0, "theirs.md", "synced\n");
    w.round(0).expect("sends");
    let new = w.recover_staying(&[0]).expect("recovered");
    w.write(new, "mine.md", "local\n");
    w.with(new, |e| block_on(e.join_preview()))
        .expect("counted");
    assert_eq!(w.server_epoch(), 2);
    assert!(!w.has(new, "theirs.md"), "nothing was written");
    let (_, root) = w.root(new);
    assert!(root.files.contains_key("theirs.md"));
    assert!(!root.files.contains_key("mine.md"));
}

#[test]
fn the_key_changes_when_everyone_stays() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[0, 1]).expect("recovered");
    w.round(new).expect("changes the key");
    assert_eq!(w.server_epoch(), 2);
    for device in [0, 1] {
        w.round(device).expect("stays");
        assert_eq!(w.session(device).epoch, 2);
    }
}

/// The keys and the choice are one write: a device that opens with its new
/// identity and the key from before still knows the change is owed. `before`
/// is the identity it had, empty for a new device.
fn assert_choice_kept(w: &mut World, device: usize, before: &str, steps: usize) {
    let mut rng = w.rng();
    let mut client = w.h.client(&w.devices[device].secrets, &mut rng, "Device");
    let Ok(Some(session)) = block_on(client.load_session(w.vault_id)) else {
        return;
    };
    let own = device_fingerprint_text(&session.identity.ed_pub());
    let devices = w.h.server.lock().unwrap().store.devices(&w.vault_id);
    let taken = own != before
        && devices
            .iter()
            .any(|d| device_fingerprint_text(&d.ed_pub) == own);
    assert!(
        !(taken && session.epoch == 1 && session.recover.is_none()),
        "the choice was lost, killed after {steps}"
    );
}

/// The list to choose from holds no try of this device's own that stopped
/// halfway.
fn assert_no_row_for_itself(w: &mut World, device: usize, originals: &[String], steps: usize) {
    let mut rng = w.rng();
    let mut client = w.h.client(&w.devices[device].secrets, &mut rng, "Device");
    let found = block_on(client.look(w.vault_id, &w.recovery)).expect("looks");
    for row in found.devices.into_iter().flatten() {
        assert!(
            originals.contains(&row.fingerprint),
            "a row for itself, killed after {steps}"
        );
    }
}

/// Recover and the key change on a device that was added, or on a new one,
/// which dies after `steps` writes and requests and starts again. The person
/// uses the key again where the device no longer opens. Says whether it died.
fn recover_killed(enrolled: bool, steps: usize) -> bool {
    let mut w = World::new(2);
    w.write(0, "a.md", "kept\n");
    w.round(0).expect("sends");
    w.round(1).expect("takes");
    let device = if enrolled {
        0
    } else {
        w.devices.push(Kept::new());
        w.devices.len() - 1
    };
    let ticked = w.fingerprint(1);
    let originals = [w.fingerprint(0), ticked.clone()];
    let before = if enrolled {
        w.fingerprint(0)
    } else {
        String::new()
    };

    let died = {
        let fuse = Fuse(Arc::new(Mutex::new(steps)));
        let (mut rng, mut engine_rng) = (w.rng(), w.rng());
        let http = Fused {
            inner: &w.h.http,
            fuse: fuse.clone(),
        };
        let secrets = Fused {
            inner: &w.devices[device].secrets,
            fuse: fuse.clone(),
        };
        let state = Fused {
            inner: &w.devices[device].state,
            fuse: fuse.clone(),
        };
        let config = ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        };
        let mut client = Client::try_new(&http, &secrets, &w.h.clock, config.clone(), &mut rng)
            .expect("valid test origin");
        let outcome = block_on(async {
            let found = client.look(w.vault_id, &w.recovery).await?;
            let stays: Vec<_> = found
                .devices
                .into_iter()
                .flatten()
                .filter(|found| found.fingerprint == ticked)
                .filter_map(|found| found.entry)
                .collect();
            let session = client.recover(w.vault_id, &w.recovery, &stays).await?;
            let mut engine = SyncEngine::new(
                &http,
                &secrets,
                &w.devices[device].vault,
                &state,
                &w.h.clock,
                &mut engine_rng,
                w.devices[device].history.clone(),
                config,
                session,
                false,
            );
            engine.change_key_after_recover().await.map(drop)
        });
        outcome.is_err() || fuse.blew()
    };

    w.h.wait_a_minute();
    assert_choice_kept(&mut w, device, &before, steps);
    assert_no_row_for_itself(&mut w, device, &originals, steps);
    // As the person would: a round where this device opens, and the key again
    // where it does not, or where nothing changed.
    let opens = {
        let mut rng = w.rng();
        let mut client = w.h.client(&w.devices[device].secrets, &mut rng, "Device");
        matches!(block_on(client.load_session(w.vault_id)), Ok(Some(_)))
    };
    let done = opens && w.round(device).is_ok() && w.server_epoch() == 2;
    if !done {
        w.h.wait_a_minute();
        let kept = std::mem::replace(&mut w.devices[device], Kept::new());
        recover_onto(&mut w, &kept, &[1]).expect("finishes at the first try");
        w.devices[device] = kept;
        w.round(device).expect("changes the key");
    }

    let session = w.session(device);
    assert_eq!(
        session.epoch, 2,
        "enrolled: {enrolled}, killed after {steps}"
    );
    assert!(session.recover.is_none());
    let devices = w.h.server.lock().unwrap().store.devices(&w.vault_id).len();
    assert_eq!(devices, 2, "enrolled: {enrolled}, killed after {steps}");
    w.round(1).expect("the kept one follows");
    assert_eq!(w.session(1).epoch, 2);
    w.write(device, "b.md", "after\n");
    w.round(device).expect("sends");
    w.round(1).expect("reads");
    assert_eq!(w.read(1, "b.md"), "after\n");
    assert_eq!(w.read(1, "a.md"), "kept\n");
    died
}

#[test]
fn recover_killed_at_every_write() {
    for enrolled in [false, true] {
        let mut steps = 0;
        while recover_killed(enrolled, steps) {
            steps += 1;
        }
        assert!(steps > 20, "only {steps} steps were cut");
    }
}

/// "The new key goes to this device and the ticked devices, and to nobody
/// else." A kept device that was told nothing removes another, on a server
/// that lets it and still lists the thief to it: its record wraps the new key
/// to the thief. That a ticked device signed it does not make the key safe.
#[test]
fn a_waiting_recover_takes_no_key_that_a_device_not_ticked_is_given() {
    // 0 is kept, 1 is a third device, 2 is the thief's.
    let mut w = World::new(3);
    let thief = w.fingerprint(2);
    let thief_key = device_fingerprint(&w.session(2).identity.ed_pub());
    let third = w.removed(1);
    let new = w.recover_staying(&[0]).expect("recovered");
    // The server refuses the change, so the wait goes on; the list arrives.
    w.h.server.lock().unwrap().refuse_removals = true;
    w.round(new).expect("reads only");
    {
        let mut server = w.h.server.lock().unwrap();
        server.refuse_removals = false;
        server
            .store
            .set_recovering(&w.vault_id, None)
            .expect("opens");
        server.extra_device = Some(thief);
    }
    w.round(0).expect("syncs");
    w.with(0, |e| block_on(e.remove_devices(&[third])))
        .expect("removes");
    w.h.server.lock().unwrap().extra_device = None;
    let records = w.server_records();
    let record = KeyRecord::parse(records.last().expect("a record")).expect("record");
    assert!(
        record.members().any(|member| member == thief_key),
        "the scene: the thief is given the key"
    );

    // Refusing the record or stopping are both right; taking its key is not.
    let _ = w.round(new);
    assert_eq!(
        w.session(new).epoch,
        1,
        "the waiting device took a key the thief holds"
    );
}

/// The removal itself makes the change first, with no round before it: a
/// removal wraps its key to whoever the server lists.
#[test]
fn a_removal_with_no_round_before_it_makes_the_change_first() {
    let mut w = World::new(2);
    let new = w.recover_staying(&[1]).expect("recovered");
    // A server that lets a device in during the wait; this one reads its list
    // while the server refuses the change.
    w.h.server
        .lock()
        .unwrap()
        .store
        .set_recovering(&w.vault_id, None)
        .expect("opens");
    let added = w.add(1);
    w.round(added).expect("joins");
    // The change is refused: once for this device's own list to arrive, then,
    // with the server full, so that it reads the other's list and sends none
    // over it.
    w.h.server.lock().unwrap().refuse_removals = true;
    w.round(new).expect("reads only");
    w.round(new).expect("reads only");
    w.round(added).expect("lists itself again");
    w.h.set_full(true);
    w.round(new).expect("reads only");
    w.h.set_full(false);
    w.h.server.lock().unwrap().refuse_removals = false;
    let key = device_fingerprint(&w.session(added).identity.ed_pub());
    let kept = w.removed(1);
    w.with(new, |e| block_on(e.remove_devices(&[kept])))
        .expect("removed");
    for bytes in w.server_records() {
        let record = KeyRecord::parse(&bytes).expect("record");
        assert!(record.members().all(|member| member != key));
    }
}

/// A device let in during the wait is signed out by the change, and whatever
/// makes the change says so: the first-sync check, or a removal.
#[test]
fn the_change_says_who_it_signed_out() {
    for removal in [false, true] {
        let mut w = World::new(2);
        let new = w.recover_staying(&[1]).expect("recovered");
        w.h.server.lock().unwrap().refuse_removals = true;
        w.round(new).expect("reads only");
        {
            let mut server = w.h.server.lock().unwrap();
            server.refuse_removals = false;
            server
                .store
                .set_recovering(&w.vault_id, None)
                .expect("opens");
        }
        let added = w.add(1);
        let fingerprint = w.fingerprint(added);
        if removal {
            let kept = w.removed(1);
            let went = w
                .with(new, |e| block_on(e.remove_devices(&[kept])))
                .expect("removes");
            assert!(went.contains(&fingerprint), "{went:?}");
        } else {
            let preview = w.with(new, |e| block_on(e.join_preview())).expect("counts");
            assert_eq!(preview.signed_out, 1);
        }
    }
}

/// A kept device removed while the person was still choosing is said with
/// those the change signed out.
#[test]
fn a_kept_device_removed_while_the_person_chose_is_said() {
    let mut w = World::new(3);
    let ticked = w.fingerprint(1);
    let kept = Kept::new();
    let stays: Vec<_> = {
        let mut rng = w.rng();
        let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
        block_on(client.look(w.vault_id, &w.recovery))
            .expect("looks")
            .devices
            .into_iter()
            .flatten()
            .filter(|device| device.fingerprint == ticked)
            .filter_map(|device| device.entry)
            .collect()
    };
    w.remove(0, 1).expect("removed");
    {
        let mut rng = w.rng();
        let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
        block_on(client.recover(w.vault_id, &w.recovery, &stays)).expect("recovers");
    }
    w.devices.push(kept);
    let new = w.devices.len() - 1;
    let went = w
        .with(new, |e| block_on(e.change_key_after_recover()))
        .expect("changes the key");
    assert!(went.contains(&ticked), "{went:?}");
}

/// A record the recovery key cannot open leaves no key change to wait for, so
/// the server holds nobody back.
#[test]
fn a_library_opened_in_part_holds_nobody() {
    let mut w = World::new(2);
    let server_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let mut rng = w.rng();
    let guess = VaultKey::generate(&mut rng).expect("key");
    w.forge(&server_key, &guess, 2);
    let new = w.recover_staying(&[1]).expect("recovered");
    assert!(w.session(new).newer_missing);
    let server = w.h.server.lock().unwrap();
    assert_eq!(server.store.recovering(&w.vault_id), None);
}
