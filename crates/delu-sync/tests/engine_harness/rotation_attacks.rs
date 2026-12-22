//! Attacks on the key change: what a removed device and a dishonest or
//! restored server try, alone and together.

use delu_ports::SecretStore;

use super::*;

/// Where a record's removed fingerprints start: version, epoch, signer, chain
/// link, recovery wrap, count.
const REMOVED_AT: usize = 1 + 2 + 32 + 75 + 203 + 2;

impl World {
    fn server_records(&self) -> Vec<Vec<u8>> {
        let server = self.h.server.lock().unwrap();
        let records = server.store.key_records(&self.vault_id, 0);
        records.into_iter().map(|(_, bytes)| bytes).collect()
    }

    fn show_records(&self, records: Option<Vec<Vec<u8>>>) {
        self.h.server.lock().unwrap().shown_records = records;
    }

    /// The fingerprints a device has noted as removed.
    fn noted_removed(&self, device: usize) -> String {
        let key = format!("delu-sync/{}/removed", self.vault_id);
        futures::executor::block_on(self.devices[device].secrets.get(&key))
            .expect("read")
            .map(|value| value.expose().to_owned())
            .unwrap_or_default()
    }

    fn fingerprint_bytes(&mut self, device: usize) -> [u8; 16] {
        self.session(device).identity.fingerprint()
    }

    fn merge(&mut self, device: usize) -> Result<(), EngineError> {
        self.with(device, |e| {
            futures::executor::block_on(e.merge_with_server())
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
