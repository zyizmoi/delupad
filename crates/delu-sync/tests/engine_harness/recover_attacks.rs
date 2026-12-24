//! Recover with the recovery key, against a thief's device and against an
//! attempt that stopped halfway.

use delu_crypt::{BlobId, Kind};

use super::*;

/// What a thief holding device 1 can leave on a library that has had no key
/// change: a signed list saying it is sealed with key 5, which does not exist.
fn add_a_list_of_a_key_that_is_not_there(w: &mut World) {
    let thief = w.session(1);
    let blob = BlobId::from_bytes([61; 16]);
    let mut rng = w.rng();
    let list = delu_crypt::seal(
        &mut rng,
        thief.vault_key.as_bytes(),
        Kind::SnapshotManifest,
        5,
        w.vault_id,
        blob,
        b"{}",
    )
    .expect("seals");
    let (list, _) =
        delu_crypt::sign_change(&thief.identity.signing, w.vault_id, blob, list).expect("signs");
    let now = *w.h.clock.now.lock().unwrap();
    // The status is not asserted: a server that refuses the list fixes this
    // as well as a client that passes over it.
    let _ = raw_put_status(&w.h, &thief.identity, w.vault_id, blob, &list, now);
    w.h.wait_a_minute();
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
