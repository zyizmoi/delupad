//! Removing a device changes the key (§7.2): what the removed device can
//! still open, how the others follow, and what a restored or dishonest server
//! can do about it.

use delu_crypt::{
    KeyRecord, Reader, RecoveryKey, VaultKey, device_fingerprint_text, parse_header,
    seal_key_record,
};
use delu_ports::{SecretStore, SecretValue};
use delu_sync::client::{ClientError, RemovedDevice};
use delu_sync::engine::EngineError;
use proptest::prelude::*;

use super::*;

#[path = "rotation_attacks.rs"]
mod attacks;

/// What one device keeps between steps.
struct Kept {
    secrets: MemorySecretStore,
    state: MemorySyncStateStore,
    vault: MemoryVault,
}

impl Kept {
    fn new() -> Self {
        Self {
            secrets: MemorySecretStore::new(),
            state: MemorySyncStateStore::new(),
            vault: MemoryVault::new(),
        }
    }
}

/// A vault and its devices. Each step loads what the device kept and makes a
/// new engine, as the app does.
struct World {
    h: Harness,
    vault_id: VaultId,
    devices: Vec<Kept>,
    recovery: RecoveryKey,
    seeds: u64,
}

impl World {
    /// `count` devices, all added and synced, each in the others' lists.
    fn new(count: usize) -> Self {
        let h = Harness::new();
        let first = Kept::new();
        let mut rng = LcgRandom::new(1001);
        let mut client = h.client(&first.secrets, &mut rng, "Laptop");
        let created = create_sync(&mut client);
        let mut world = Self {
            h,
            vault_id: created.session.vault_id,
            devices: vec![first],
            recovery: created.recovery_key,
            seeds: 0,
        };
        world.round(0).expect("first round");
        for _ in 1..count {
            let device = world.add(0);
            world.round(device).expect("joined round");
        }
        for device in 0..count {
            world.round(device).expect("settle");
        }
        world
    }

    /// A generator no other step has used: blob ids and nonces must not repeat.
    fn rng(&mut self) -> LcgRandom {
        self.seeds += 1;
        LcgRandom::new(self.seeds * 2 + 5001)
    }

    fn session(&mut self, device: usize) -> VaultSession {
        let mut rng = self.rng();
        let mut client = self
            .h
            .client(&self.devices[device].secrets, &mut rng, "Device");
        futures::executor::block_on(client.load_session(self.vault_id))
            .expect("load")
            .expect("enrolled")
    }

    /// Pairs a new device through `approver`.
    fn add(&mut self, approver: usize) -> usize {
        let mut session = self.session(approver);
        let mut rng_a = self.rng();
        let mut rng_b = self.rng();
        let kept = Kept::new();
        pair_b(
            &self.h,
            &self.devices[approver].secrets,
            &kept.secrets,
            &mut rng_a,
            &mut rng_b,
            &mut session,
        );
        self.devices.push(kept);
        self.devices.len() - 1
    }

    fn with<T>(&mut self, device: usize, f: impl FnOnce(&mut Device<'_>) -> T) -> T {
        self.h.wait_a_minute();
        let session = self.session(device);
        let mut rng = self.rng();
        let kept = &self.devices[device];
        let mut engine = engine(
            &self.h,
            &kept.secrets,
            &kept.vault,
            &kept.state,
            &mut rng,
            RecordingHistory::default(),
            "Device",
            session,
        );
        f(&mut engine)
    }

    fn round(&mut self, device: usize) -> Result<(), EngineError> {
        self.with(device, |e| {
            futures::executor::block_on(e.sync_round()).map(drop)
        })
    }

    fn fingerprint(&mut self, device: usize) -> String {
        device_fingerprint_text(&self.session(device).identity.ed_pub())
    }

    fn removed(&mut self, device: usize) -> RemovedDevice {
        RemovedDevice {
            fingerprint: self.fingerprint(device),
            name: "Device".into(),
        }
    }

    /// A round, then the removal, as the app runs them.
    fn remove(&mut self, by: usize, gone: usize) -> Result<(), EngineError> {
        let gone = self.removed(gone);
        self.round(by)?;
        self.with(by, |e| {
            futures::executor::block_on(e.remove_devices(&[gone]))
        })
    }

    fn write(&self, device: usize, path: &str, text: &str) {
        seed(&self.devices[device].vault, path, text.as_bytes());
    }

    fn read(&self, device: usize, path: &str) -> String {
        read_text(&self.devices[device].vault, path)
    }

    fn server_epoch(&self) -> u16 {
        self.h.server.lock().unwrap().store.epoch(&self.vault_id)
    }

    /// The feed number of the newest blob.
    fn last_seq(&self) -> u64 {
        self.rows_after(0).last().map_or(0, |(seq, _)| *seq)
    }

    fn rows_after(&self, since: u64) -> Vec<(u64, BlobId)> {
        let server = self.h.server.lock().unwrap();
        let (rows, more) = server.store.changes(&self.vault_id, since, 10_000);
        assert!(!more);
        rows.iter().map(|r| (r.seq, r.blob_id)).collect()
    }

    /// No blob stored after `since` opens with any of `keys`.
    fn assert_closed_to(&self, keys: &[VaultKey], since: u64) {
        for (seq, blob) in self.rows_after(since) {
            let sealed = self.h.stored_blob(&self.vault_id, &blob);
            let kind = match parse_header(&sealed).expect("envelope").kind_byte {
                1 => Kind::DataBlob,
                2 => Kind::Manifest,
                3 => Kind::SnapshotManifest,
                other => panic!("kind {other}"),
            };
            for key in keys {
                assert!(
                    delu_crypt::open(key.as_bytes(), kind, self.vault_id, blob, &sealed).is_err(),
                    "blob {seq} opens with a removed device's key"
                );
            }
        }
    }

    /// Every key the device can reach with what it has stored.
    fn keys_of(&mut self, device: usize) -> Vec<VaultKey> {
        let session = self.session(device);
        (1..=session.epoch)
            .filter_map(|epoch| session.key_for(epoch).ok())
            .collect()
    }

    /// Adds a key record to the server as nobody enrolled would.
    fn forge(&mut self, signer: &ed25519_dalek::SigningKey, previous: &VaultKey, epoch: u16) {
        let recovery_public = self.session(0).recovery_public;
        let mut rng = self.rng();
        let new = VaultKey::generate(&mut rng).expect("key");
        let record = seal_key_record(
            &mut rng,
            self.vault_id,
            signer,
            previous,
            &new,
            epoch,
            &recovery_public,
            &[],
            &[],
        )
        .expect("record");
        self.h
            .server
            .lock()
            .unwrap()
            .store
            .add_key_record(&self.vault_id, epoch, record)
            .expect("forged");
    }

    /// Recovers onto new storage with the recovery key.
    fn recover(&mut self) -> Result<usize, ClientError> {
        let kept = Kept::new();
        let mut rng = self.rng();
        let mut client = self.h.client(&kept.secrets, &mut rng, "Recovered");
        futures::executor::block_on(client.recover(self.vault_id, &self.recovery))?;
        self.devices.push(kept);
        Ok(self.devices.len() - 1)
    }

    fn changes(&self) -> usize {
        self.h.changes(&self.vault_id)
    }
}

fn is_revoked(result: &Result<(), EngineError>) -> bool {
    matches!(
        result,
        Err(EngineError::Client(ClientError::Rejected { code, .. })) if code == "revoked"
    )
}

#[test]
fn what_is_written_after_a_removal_opens_with_no_key_the_removed_device_has() {
    let mut w = World::new(3);
    w.write(0, "before.md", "seen by all\n");
    for device in 0..3 {
        w.round(device).expect("before");
    }
    let held = w.session(1);
    let keys = w.keys_of(1);
    let laptop = w.session(0).identity.ed_pub();
    w.remove(0, 1).expect("removed");
    let since = w.last_seq();
    w.write(0, "after.md", "not for it\n");
    w.write(2, "before.md", "changed by the third\n");
    for device in [0, 2, 0] {
        w.round(device).expect("after");
    }
    assert_ne!(w.rows_after(since), Vec::new());
    w.assert_closed_to(&keys, since);
    // Nor is it given the new key: the record holds no wrap for it.
    let record = {
        let server = w.h.server.lock().unwrap();
        server.store.key_records(&w.vault_id, 0)[0].1.clone()
    };
    let refused = KeyRecord::parse(&record).expect("record").open(
        w.vault_id,
        2,
        &[laptop],
        &held.vault_key,
        Reader::Device(held.identity.fingerprint()),
        &held.identity.x_secret,
    );
    assert!(
        matches!(refused, Err(delu_crypt::Error::NotWrapped)),
        "{refused:?}"
    );
    assert!(is_revoked(&w.round(1)));
}

#[test]
fn the_remaining_devices_follow_and_keep_every_edit() {
    let mut w = World::new(3);
    w.write(2, "offline.md", "typed before it heard\n");
    w.remove(0, 1).expect("removed");
    w.round(2).expect("follows");
    w.round(0).expect("reads");
    assert_eq!(w.read(0, "offline.md"), "typed before it heard\n");
    w.write(0, "new.md", "under the new key\n");
    w.round(0).expect("sends");
    w.round(2).expect("reads");
    assert_eq!(w.read(2, "new.md"), "under the new key\n");
    assert_eq!(w.session(2).epoch, 2);
    assert_eq!(w.server_epoch(), 2);
}

#[test]
fn a_manifest_sealed_before_the_removal_is_published_afresh() {
    let mut w = World::new(3);
    w.write(2, "half.md", "half sent\n");
    w.h.arm_manifest_failure();
    assert!(w.round(2).is_err(), "the manifest never landed");
    w.remove(0, 1).expect("removed");
    let since = w.last_seq();
    w.round(2).expect("publishes again");
    w.round(0).expect("reads");
    assert_eq!(w.read(0, "half.md"), "half sent\n");
    assert_ne!(w.rows_after(since), Vec::new());
}

#[test]
fn a_key_replaced_during_a_round_leaves_the_change_waiting() {
    let mut w = World::new(2);
    w.write(0, "a.md", "waits\n");
    w.h.refuse_manifests(Some((409, "stale_epoch")));
    let report = w.with(0, |e| futures::executor::block_on(e.sync_round()));
    assert!(report.expect("not a failure").pending_push);
    w.h.refuse_manifests(None);
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    assert_eq!(w.read(1, "a.md"), "waits\n");
}

#[test]
fn removing_a_device_twice_changes_the_key_once() {
    let mut w = World::new(3);
    w.remove(0, 1).expect("removed");
    w.remove(2, 1).expect("already gone");
    assert_eq!(w.server_epoch(), 2);
    w.write(2, "a.md", "still in step\n");
    w.round(2).expect("sends");
    w.round(0).expect("reads");
    assert_eq!(w.read(0, "a.md"), "still in step\n");
}

/// A secret store that will not save the vault keys.
struct NoRoom<'a>(&'a MemorySecretStore);

impl SecretStore for NoRoom<'_> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        self.0.get(key)
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        if key.ends_with("/vault-key") {
            return Box::pin(async { Err(PortError::Io("keychain full".into())) });
        }
        self.0.set(key, value)
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.0.delete(key)
    }
}

#[test]
fn nothing_is_sealed_until_the_new_key_is_saved() {
    let mut w = World::new(2);
    let gone = w.removed(1);
    let session = w.session(0);
    let mut rng = w.rng();
    let full = NoRoom(&w.devices[0].secrets);
    let kept = &w.devices[0];
    let mut engine = SyncEngine::new(
        &w.h.http,
        &full,
        &kept.vault,
        &kept.state,
        &w.h.clock,
        &mut rng,
        RecordingHistory::default(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        },
        session,
        false,
    );
    let removal = futures::executor::block_on(engine.remove_devices(&[gone]));
    assert!(removal.is_err(), "the key could not be saved");
    seed(&kept.vault, "a.md", b"held back\n");
    let before = w.h.changes(&w.vault_id);
    assert!(futures::executor::block_on(engine.sync_round()).is_err());
    assert_eq!(w.h.changes(&w.vault_id), before, "nothing was sent");
    drop(engine);
    assert_eq!(w.server_epoch(), 2, "the removal itself landed");
    w.round(0).expect("picks the key up");
    assert_eq!(w.session(0).epoch, 2);
    assert!(w.changes() > before);
}

#[test]
fn recovery_follows_the_key_through_two_removals() {
    let mut w = World::new(3);
    w.write(0, "one.md", "first key\n");
    w.round(0).expect("one");
    w.remove(0, 1).expect("first removal");
    w.write(0, "two.md", "second key\n");
    w.round(0).expect("two");
    w.remove(0, 2).expect("second removal");
    w.write(0, "three.md", "third key\n");
    w.round(0).expect("three");
    let recovered = w.recover().expect("recovered");
    assert_eq!(w.session(recovered).epoch, 3);
    w.round(recovered).expect("reads");
    for (path, text) in [
        ("one.md", "first key\n"),
        ("two.md", "second key\n"),
        ("three.md", "third key\n"),
    ] {
        assert_eq!(w.read(recovered, path), text);
    }
    // And it can remove with the recovery public key it derived.
    assert_eq!(
        w.session(recovered).recovery_public,
        w.session(0).recovery_public
    );
}

#[test]
fn recovery_refuses_a_key_record_the_server_made_up() {
    let mut w = World::new(2);
    let server_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let mut rng = w.rng();
    let guess = VaultKey::generate(&mut rng).expect("key");
    w.forge(&server_key, &guess, 2);
    assert!(matches!(w.recover(), Err(ClientError::Crypto(_))));
    let before = w.changes();
    w.write(0, "a.md", "not under that key\n");
    assert!(w.round(0).is_err());
    assert_eq!(w.changes(), before, "nothing was sent");
}

/// A removed device still has the first key and its own signing key.
#[test]
fn a_removed_device_cannot_help_the_server_make_up_a_later_record() {
    let mut w = World::new(3);
    let held = w.session(1);
    w.remove(0, 1).expect("removed");
    w.write(0, "a.md", "after\n");
    w.round(0).expect("sends");
    w.forge(&held.identity.signing, &held.vault_key, 3);
    assert!(matches!(w.recover(), Err(ClientError::Crypto(_))));
    assert!(w.round(0).is_err());
    assert_eq!(w.session(0).epoch, 2);
}

#[test]
fn merge_and_sync_removes_again_what_the_restored_server_let_in() {
    let mut w = World::new(3);
    let phone = w.fingerprint(1);
    let held = w.keys_of(1);
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(2).expect("follows");
    w.h.restore(&backup);
    let before = w.changes();
    w.write(0, "a.md", "not for the phone\n");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    let returned = w.with(0, |e| futures::executor::block_on(e.returned_devices()));
    assert_eq!(returned.expect("listed")[0].fingerprint, phone);
    assert_eq!(w.changes(), before, "nothing was sent");

    // A removal the server refuses sends nothing and keeps the stop.
    w.h.server.lock().unwrap().refuse_removals = true;
    let merged = w.with(0, |e| futures::executor::block_on(e.merge_with_server()));
    assert!(merged.is_err());
    assert_eq!(w.session(0).epoch, 2, "keys as they were");
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    assert_eq!(w.changes(), before, "nothing was sent");
    w.h.server.lock().unwrap().refuse_removals = false;

    let since = w.last_seq();
    w.with(0, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    w.round(0).expect("sends");
    assert!(is_revoked(&w.round(1)));
    w.assert_closed_to(&held, since);
    // The other device saw the removal the server lost, under another key.
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.with(2, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    w.round(2).expect("reads");
    assert_eq!(w.read(2, "a.md"), "not for the phone\n");
    assert_eq!(w.server_epoch(), 2);
}

#[test]
fn a_device_no_list_here_names_is_reported_before_a_removal() {
    let mut w = World::new(3);
    // Added by the third device, which has not synced since.
    let new = w.add(2);
    let new_fp = w.fingerprint(new);
    let phone = w.fingerprint(1);
    let ask = |w: &mut World| {
        let gone = vec![phone.clone()];
        w.with(0, |e| {
            futures::executor::block_on(e.unlisted_devices(&gone))
        })
        .expect("asked")
    };
    assert_eq!(ask(&mut w), vec![new_fp]);
    w.round(2).expect("publishes the list");
    w.round(0).expect("reads the list");
    assert_eq!(ask(&mut w), Vec::<String>::new());
}

#[test]
fn a_device_left_out_of_a_key_change_is_told_so() {
    let mut w = World::new(3);
    let backup = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.h.restore(&backup);
    // Added to the restored server by the third device, which the one that
    // merges has not heard from.
    let new = w.add(2);
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    w.with(0, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    let left_out = w.round(new);
    assert!(
        matches!(
            left_out,
            Err(EngineError::Client(ClientError::Crypto(
                delu_crypt::Error::NotWrapped
            )))
        ),
        "{left_out:?}"
    );
}

#[test]
fn a_removed_device_joins_again_with_new_keys() {
    let mut w = World::new(2);
    w.remove(0, 1).expect("removed");
    let again = w.add(0);
    w.write(0, "a.md", "welcome back\n");
    w.round(0).expect("sends");
    w.round(again).expect("reads");
    assert_eq!(w.read(again, "a.md"), "welcome back\n");
    assert_eq!(w.session(again).epoch, 2);
}

#[test]
fn a_device_in_no_list_yet_is_told_to_sync_first() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = paired(&h, &mut stores);
    let laptop = RemovedDevice {
        fingerprint: device_fingerprint_text(&pair.a.session().identity.ed_pub()),
        name: "Laptop".into(),
    };
    let refused = futures::executor::block_on(pair.b.remove_devices(&[laptop]));
    assert!(
        matches!(refused, Err(EngineError::NotListed)),
        "{refused:?}"
    );
}

#[derive(Debug, Clone)]
enum Step {
    Write(usize),
    Round(usize),
    /// A round whose manifest never lands.
    CutRound(usize),
    Remove {
        by: usize,
        gone: usize,
    },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..3usize).prop_map(Step::Write),
        3 => (0..3usize).prop_map(Step::Round),
        1 => (0..3usize).prop_map(Step::CutRound),
        1 => (0..3usize, 0..3usize).prop_map(|(by, gone)| Step::Remove { by, gone }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Edits, rounds, cut rounds and removals in any order: the devices left
    /// converge with every line they wrote, and nothing stored after a
    /// removal opens with what the removed device held.
    #[test]
    fn removals_among_edits_lose_nothing(steps in prop::collection::vec(step(), 1..16)) {
        let mut w = World::new(3);
        let mut gone = [false; 3];
        let mut written: Vec<(usize, String)> = Vec::new();
        let mut closed: Vec<(Vec<VaultKey>, u64)> = Vec::new();
        for (n, step) in steps.into_iter().enumerate() {
            match step {
                Step::Write(d) if !gone[d] => {
                    // One word, which no merge can split.
                    let line = format!("entry{n}from{d}");
                    let text = format!("{}\n{line}\n", w.read(d, "shared.md"));
                    w.write(d, "shared.md", &text);
                    written.push((d, line));
                }
                Step::Round(d) if !gone[d] => {
                    let result = w.round(d);
                    prop_assert!(result.is_ok(), "{result:?}");
                }
                Step::CutRound(d) if !gone[d] => {
                    w.h.arm_manifest_failure();
                    let _ = w.round(d);
                    w.h.disarm_manifest_failure();
                }
                Step::Remove { by, gone: target } if by != target && !gone[by] && !gone[target] => {
                    let keys = w.keys_of(target);
                    let result = w.remove(by, target);
                    prop_assert!(result.is_ok(), "{result:?}");
                    gone[target] = true;
                    let since = w.last_seq();
                    closed.push((keys, since));
                }
                Step::Round(d) => prop_assert!(w.round(d).is_err(), "a removed device synced"),
                _ => {}
            }
        }
        let left: Vec<usize> = (0..3).filter(|d| !gone[*d]).collect();
        for _ in 0..3 {
            for &d in &left {
                let result = w.round(d);
                prop_assert!(result.is_ok(), "{result:?}");
            }
        }
        let text = w.read(left[0], "shared.md");
        for &d in &left {
            prop_assert_eq!(&w.read(d, "shared.md"), &text);
        }
        for (by, line) in &written {
            if !gone[*by] {
                prop_assert!(text.contains(line.as_str()), "{} is lost: {}", line, text);
            }
        }
        let removals = u16::try_from(closed.len()).unwrap();
        prop_assert_eq!(w.server_epoch(), 1 + removals);
        for (keys, since) in closed {
            w.assert_closed_to(&keys, since);
        }
    }
}
