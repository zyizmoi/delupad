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
