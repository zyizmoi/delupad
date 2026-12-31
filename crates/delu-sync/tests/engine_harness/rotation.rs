//! Removing a device changes the key (§7.2): what the removed device can
//! still open, how the others follow, and what a restored or dishonest server
//! can do about it.

use std::collections::{BTreeMap, BTreeSet};

use delu_crypt::{
    KeyRecord, Reader, RecoveryKey, VaultKey, device_fingerprint_text, parse_header,
    seal_key_record,
};
use delu_ports::{SecretStore, SecretValue};
use delu_sync::client::{ClientError, RemovedDevice};
use delu_sync::engine::EngineError;
use delu_sync::manifest::RosterEntry;
use delu_sync::{CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN};
use proptest::prelude::*;

use super::*;

#[path = "rotation_attacks.rs"]
mod attacks;
#[path = "batched_reads.rs"]
mod batched;
#[path = "clearing.rs"]
mod clearing;
#[path = "conflict_copies.rs"]
mod copies;
#[path = "cuts.rs"]
mod cuts;
#[path = "removed_deletions.rs"]
mod deletions;
#[path = "new_history.rs"]
mod history;
#[path = "left_out.rs"]
mod left_out;
#[path = "one_entry.rs"]
mod one_entry;
#[path = "pin.rs"]
mod pin;
#[path = "recover_attacks.rs"]
mod recover_attacks;
#[path = "restored_twice.rs"]
mod restored;
#[path = "review4.rs"]
mod review4;
#[path = "review5.rs"]
mod review5;
#[path = "removal_rule.rs"]
mod rule;
#[path = "signed_changes.rs"]
mod signed;
#[path = "honest_twin.rs"]
mod twin;

/// What one device keeps between steps.
struct Kept {
    secrets: MemorySecretStore,
    state: MemorySyncStateStore,
    vault: MemoryVault,
    history: RecordingHistory,
}

impl Kept {
    fn new() -> Self {
        let vault = MemoryVault::new();
        let history = RecordingHistory {
            numbers: Some(vault.clone()),
            ..RecordingHistory::default()
        };
        Self {
            secrets: MemorySecretStore::new(),
            state: MemorySyncStateStore::new(),
            vault,
            history,
        }
    }
}

fn entry_name(vault_id: VaultId) -> String {
    format!("delu-sync/{vault_id}/device")
}

fn stored_entry(secrets: &MemorySecretStore, vault_id: VaultId) -> Option<String> {
    let found = futures::executor::block_on(secrets.get(&entry_name(vault_id)));
    found.expect("reads").map(|v| v.expose().to_owned())
}

/// What a Restore leaves when it dies before its one write: the identity
/// waiting, and no entry.
fn lose_the_entry(secrets: &MemorySecretStore, vault_id: VaultId) {
    let entry: serde_json::Value =
        serde_json::from_str(&stored_entry(secrets, vault_id).expect("an entry")).expect("JSON");
    let identity = entry["identity"].as_str().expect("an identity");
    let spare = format!("delu-sync/{vault_id}/recovering");
    futures::executor::block_on(secrets.set(&spare, SecretValue::new(identity)))
        .expect("kept beside");
    futures::executor::block_on(secrets.delete(&entry_name(vault_id))).expect("forgets");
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

    /// The head `device` signs into an invite made now.
    fn head_to_give(&mut self, device: usize) -> BlobId {
        // Loaded with a generator of its own: looking must not move the seeds
        // on, which set the order of ids in the scenes.
        let mut rng = LcgRandom::new(1);
        let mut client = self
            .h
            .client(&self.devices[device].secrets, &mut rng, "Device");
        let session = futures::executor::block_on(client.load_session(self.vault_id))
            .expect("load")
            .expect("enrolled");
        futures::executor::block_on(delu_sync::engine::approver_head(
            &self.devices[device].state,
            &session,
        ))
        .expect("a head")
    }

    /// Pairs a new device through `approver`.
    fn add(&mut self, approver: usize) -> usize {
        let head = self.head_to_give(approver);
        self.add_given(approver, head)
    }

    /// Pairs a new device through `approver`, which signs `head` into the
    /// invite.
    fn add_given(&mut self, approver: usize, head: BlobId) -> usize {
        let mut session = self.session(approver);
        let mut rng_a = self.rng();
        let mut rng_b = self.rng();
        let kept = Kept::new();
        pair_b_with_head(
            &self.h,
            &self.devices[approver].secrets,
            &kept.secrets,
            &mut rng_a,
            &mut rng_b,
            &mut session,
            head,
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
            kept.history.clone(),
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
            futures::executor::block_on(e.remove_devices(&[gone])).map(drop)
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

    fn entry_name(&self) -> String {
        entry_name(self.vault_id)
    }

    fn stored(&self, device: usize) -> Option<String> {
        stored_entry(&self.devices[device].secrets, self.vault_id)
    }

    /// What a device keeps in the secret store.
    fn entry(&self, device: usize) -> serde_json::Value {
        serde_json::from_str(&self.stored(device).expect("an entry")).expect("JSON")
    }

    fn put_entry(&self, device: usize, entry: &serde_json::Value) {
        let value = SecretValue::new(entry.to_string());
        let secrets = &self.devices[device].secrets;
        futures::executor::block_on(secrets.set(&self.entry_name(), value)).expect("saved");
    }

    /// What a device saved of its syncing.
    fn saved_state(&self, device: usize) -> serde_json::Value {
        let key = format!("state/{}", self.vault_id);
        let saved = futures::executor::block_on(self.devices[device].state.get(&key))
            .expect("state reads")
            .expect("state saved");
        serde_json::from_slice(&saved).expect("state parses")
    }

    /// How many manifests a device keeps after trimming.
    fn stored_manifests(&self, device: usize) -> usize {
        self.saved_state(device)["manifest_ids"]
            .as_array()
            .map_or(0, Vec::len)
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
                5 => Kind::RootManifest,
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
        // Named as an honest record would name the one before it.
        let before = self
            .server_records()
            .last()
            .map_or([0; 32], |record| hash_of(record));
        let mut rng = self.rng();
        let new = VaultKey::generate(&mut rng).expect("key");
        let record = seal_key_record(
            &mut rng,
            self.vault_id,
            signer,
            previous,
            &new,
            epoch,
            before,
            &recovery_public,
            no_root(),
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
        self.recover_staying(&[])
    }

    /// Recovers, keeping the named devices.
    fn recover_staying(&mut self, stay: &[usize]) -> Result<usize, ClientError> {
        let kept = Kept::new();
        recover_onto(self, &kept, stay)?;
        self.devices.push(kept);
        Ok(self.devices.len() - 1)
    }

    fn changes(&self) -> usize {
        self.h.changes(&self.vault_id)
    }
}

impl World {
    /// The server loses the content of the file `device` holds at `path`.
    fn server_loses(&mut self, device: usize, path: &str) {
        let blob: BlobId = self.saved_state(device)["snapshot"][path]["b"][0]
            .as_str()
            .expect("a chunk")
            .parse()
            .expect("an id");
        let mut server = self.h.server.lock().unwrap();
        server.bend = Some(Bend::Gone([blob, blob]));
        server.served.push((blob, None));
    }

    /// Five files nothing happens to, so that losing one is no mass delete.
    fn ballast(&mut self) {
        for n in 0..5 {
            self.write(0, &format!("still{n}.md"), "still\n");
        }
    }

    /// Every file of `device`, whole: a scene whose end is known compares all
    /// of it, so that a line twice or out of place shows.
    fn library(&self, device: usize) -> Vec<(String, String)> {
        files_in(&self.devices[device].vault)
            .into_iter()
            .map(|path| {
                let text = self.read(device, &path);
                (path, text)
            })
            .collect()
    }

    fn all_of(&self, device: usize) -> String {
        files_in(&self.devices[device].vault)
            .iter()
            .map(|path| self.read(device, path))
            .collect()
    }
}

/// A root for a record made by hand, naming nothing on the server.
fn no_root() -> delu_crypt::HistoryRoot {
    delu_crypt::HistoryRoot {
        blob_id: BlobId::from_bytes([0xee; 16]),
        hash: [0xee; 32],
    }
}

/// The hash a later record names `record` by.
/// What [`World::library`] answers for exactly these files, in path order.
fn files(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

/// A marked clash of two versions, as a merge writes it.
fn clash(first: &str, second: &str) -> String {
    format!("{CLASH_OPEN}\n{first}{CLASH_ALSO}\n{second}{CLASH_CLOSE}\n")
}

/// A line of a note that a reader gets twice: there twice outside every marked
/// clash, twice on one side of one, or once outside and once on a side. The
/// random tests write no line twice, so no merge may either.
fn doubled(text: &str) -> Option<&str> {
    let (mut outside, mut inside, mut side) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut in_clash = false;
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        match line {
            CLASH_OPEN => {
                in_clash = true;
                side.clear();
            }
            CLASH_ALSO => side.clear(),
            CLASH_CLOSE => in_clash = false,
            _ if in_clash => {
                if outside.contains(line) || !side.insert(line) {
                    return Some(line);
                }
                inside.insert(line);
            }
            _ => {
                if inside.contains(line) || !outside.insert(line) {
                    return Some(line);
                }
            }
        }
    }
    None
}

/// The one double a restore may leave (sync-protocol §3 "What both sides
/// added"): what a device had synced and the server lost, where the device had
/// typed a line of its own on top of it that no other device had yet.
#[derive(Default)]
struct LostText {
    /// The lines of the note each device had after its last whole round.
    synced: BTreeMap<usize, BTreeSet<String>>,
    in_backup: BTreeSet<String>,
    lost: BTreeSet<String>,
}

impl LostText {
    fn round_ended(&mut self, w: &World, device: usize) {
        let text = w.read(device, "shared.md");
        // A pair's marks are no text: without them its two versions would read
        // as one.
        let lines = text
            .lines()
            .filter(|line| !line.is_empty() && !line.contains("delu-clash"));
        self.synced
            .insert(device, lines.map(str::to_owned).collect());
    }

    fn backed_up(&mut self) {
        self.in_backup = self.synced.values().flatten().cloned().collect();
    }

    fn restored(&mut self) {
        let gone = self.synced.values().flatten();
        self.lost
            .extend(gone.filter(|line| !self.in_backup.contains(*line)).cloned());
    }

    /// The lines that may stand twice once the devices have settled.
    fn may_double(&self, w: &World, devices: &[usize]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for device in devices {
            let Some(synced) = self.synced.get(device) else {
                continue;
            };
            let own = format!("from{device}");
            let text = w.read(*device, "shared.md");
            if text
                .lines()
                .any(|line| line.ends_with(&own) && !synced.contains(line))
            {
                out.extend(synced.intersection(&self.lost).cloned());
            }
        }
        out
    }
}

/// The lines a restore may double are lines, never the marks of a pair that was
/// lost with them: the check would then read the pair's versions as one text.
#[test]
fn the_marks_of_a_lost_pair_are_not_lost_text() {
    let mut w = World::new(2);
    let backup = w.h.backup();
    for d in 0..2 {
        w.write(d, "shared.md", &format!("only from{d}\n"));
        w.round(d).expect("sent");
    }
    assert!(w.read(1, "shared.md").contains(CLASH_OPEN));
    let mut lost = LostText::default();
    lost.backed_up();
    lost.round_ended(&w, 1);
    w.h.restore(&backup);
    lost.restored();
    w.write(
        1,
        "shared.md",
        &format!("{}\nnew from1\n", w.read(1, "shared.md")),
    );
    let lines = lost.may_double(&w, &[1]);
    let expected = ["only from0", "only from1"].map(str::to_owned);
    assert_eq!(lines, BTreeSet::from(expected));
}

#[test]
fn a_line_a_reader_gets_twice_is_found_and_one_on_both_sides_is_not() {
    let both = clash("same\nmine\n", "same\ntheirs\n");
    assert_eq!(doubled(&format!("# Plan\n\n{both}\nlast\n")), None);
    for text in [
        "one\n\none\n".to_owned(),
        clash("one\none\n", "two\n"),
        format!("one\n\n{}", clash("one\n", "two\n")),
        format!("{}\none\n", clash("two\n", "one\n")),
    ] {
        assert_eq!(doubled(&text), Some("one"), "{text:?}");
    }
}

fn hash_of(record: &[u8]) -> [u8; 32] {
    let hex = delu_crypt::sha256_hex(record);
    let bytes = delu_crypt::hex_decode(&hex).expect("hex");
    bytes.try_into().expect("32 bytes")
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
        server.store.key_records(&w.vault_id, 0, 1)[0].1.clone()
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

/// A secret store that will not save the entry.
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
        if key.ends_with("/device") {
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

/// The head a device signs into the wrap of one it adds comes from its first
/// round when it joined with none.
#[test]
fn a_device_back_by_the_recovery_key_can_add_another() {
    let mut w = World::new(1);
    w.write(0, "one.md", "a note\n");
    w.round(0).expect("sent");
    let recovered = w.recover().expect("recovered");
    assert_eq!(w.session(recovered).head_manifest_id, None);
    w.round(recovered).expect("reads");
    let added = w.add(recovered);
    w.round(added).expect("reads");
    assert_eq!(w.read(added, "one.md"), "a note\n");
}

#[test]
fn recovery_refuses_a_key_record_the_server_made_up() {
    let mut w = World::new(2);
    let server_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let mut rng = w.rng();
    let guess = VaultKey::generate(&mut rng).expect("key");
    w.forge(&server_key, &guess, 2);
    // The recovery takes nothing from it.
    let recovered = w.recover().expect("recovered");
    assert_eq!(w.session(recovered).epoch, 1);
    assert!(w.session(recovered).newer_missing);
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
    let recovered = w.recover().expect("recovered");
    assert_eq!(w.session(recovered).epoch, 2);
    assert!(w.session(recovered).newer_missing);
    assert!(w.round(0).is_err());
    assert_eq!(w.session(0).epoch, 2);
}

/// Recovers onto `kept` as the person does: looks, then ticks the devices
/// `stay`.
fn recover_onto(w: &mut World, kept: &Kept, stay: &[usize]) -> Result<VaultSession, ClientError> {
    let ticks: Vec<String> = stay.iter().map(|device| w.fingerprint(*device)).collect();
    let mut rng = w.rng();
    let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
    let found = futures::executor::block_on(client.look(w.vault_id, &w.recovery))?;
    let stays: Vec<RosterEntry> = found
        .devices
        .into_iter()
        .flatten()
        .filter(|device| ticks.contains(&device.fingerprint))
        .filter_map(|device| device.entry)
        .collect();
    futures::executor::block_on(client.recover(w.vault_id, &w.recovery, &stays))
}

/// Recovers onto `kept`, keeping the devices `stay`.
fn recover_keeping(w: &mut World, kept: &Kept, stay: &[usize]) -> VaultSession {
    recover_onto(w, kept, stay).expect("recovers")
}

/// Makes the key change a Recover owes, as a round or a first-sync check does
/// first.
fn change_key(w: &mut World, device: usize) -> Result<(), EngineError> {
    w.with(device, |e| {
        futures::executor::block_on(e.change_key_after_recover()).map(drop)
    })
}

#[test]
fn recover_keeps_only_the_devices_named() {
    let mut w = World::new(3);
    w.write(0, "one.md", "before\n");
    w.round(0).expect("sends");
    w.round(1).expect("takes");
    let dropped = w.keys_of(2);
    let stays = w.fingerprint(1);

    let kept = Kept::new();
    let mut rng = w.rng();
    let mut client = w.h.client(&kept.secrets, &mut rng, "Recovered");
    let found = futures::executor::block_on(client.look(w.vault_id, &w.recovery)).expect("looks");
    let devices = found.devices.expect("listed");
    assert_eq!(found.deleting, None);
    assert_eq!(devices.len(), 3);
    assert!(
        devices.iter().all(|d| d.can_stay() && d.name.is_some()),
        "{devices:?}"
    );
    assert!(devices.is_sorted_by_key(|d| d.added_ms), "{devices:?}");

    recover_keeping(&mut w, &kept, &[1]);
    w.devices.push(kept);
    let new = w.devices.len() - 1;
    // The others are signed out at once, and the key changes before anything
    // is sent.
    assert!(is_revoked(&w.round(0)));
    assert!(is_revoked(&w.round(2)));
    assert_eq!(w.server_epoch(), 1);
    w.round(new).expect("changes the key and reads");
    assert_eq!(w.server_epoch(), 2);
    assert_eq!(w.read(new, "one.md"), "before\n");
    let since = w.last_seq();
    w.write(new, "two.md", "after\n");
    w.round(new).expect("sends");
    w.round(1).expect("the kept one follows");
    assert_eq!(w.read(1, "two.md"), "after\n");
    assert_eq!(w.session(1).epoch, 2);
    w.assert_closed_to(&dropped, since);
    assert_ne!(stays, w.fingerprint(new));
}

#[test]
fn recover_then_starts_a_new_key() {
    let mut w = World::new(2);
    let held = w.keys_of(1);
    let new = w.recover().expect("recovered");
    w.round(new).expect("changes the key and reads");
    assert_eq!(w.server_epoch(), 2);
    // Made once.
    change_key(&mut w, new).expect("nothing to do");
    assert_eq!(w.server_epoch(), 2);
    let since = w.last_seq();
    w.write(new, "a.md", "after\n");
    w.round(new).expect("sends");
    w.assert_closed_to(&held, since);
}

/// The reply to the recovery is lost and the server no longer lists the
/// devices it signed out: they are still remembered, and get no new key.
#[test]
fn a_recovery_asked_twice_still_changes_the_key() {
    let mut w = World::new(2);
    let held = w.keys_of(1);
    let kept = Kept::new();
    let first = recover_keeping(&mut w, &kept, &[]);
    lose_the_entry(&kept.secrets, w.vault_id);
    w.h.wait_a_minute();
    let again = recover_keeping(&mut w, &kept, &[]);
    assert_eq!(first.identity.ed_pub(), again.identity.ed_pub());
    w.devices.push(kept);
    let new = w.devices.len() - 1;
    w.round(new).expect("changes the key and reads");
    assert_eq!(w.server_epoch(), 2);
    let since = w.last_seq();
    w.write(new, "a.md", "after\n");
    w.round(new).expect("sends");
    w.assert_closed_to(&held, since);
}

/// A record that does not open, or more records than a device reads: the
/// library comes back as far as the last good one, and only for reading.
#[test]
fn recover_opens_the_library_up_to_the_last_good_record() {
    for huge in [false, true] {
        let mut w = World::new(2);
        w.write(0, "one.md", "kept\n");
        w.round(0).expect("sends");
        if huge {
            let record = vec![0; 33 * 1024 * 1024];
            w.h.server
                .lock()
                .unwrap()
                .store
                .add_key_record(&w.vault_id, 2, record)
                .expect("added");
        } else {
            let server_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
            let mut rng = w.rng();
            let guess = VaultKey::generate(&mut rng).expect("key");
            w.forge(&server_key, &guess, 2);
        }
        let new = w.recover().expect("recovered");
        assert!(w.session(new).newer_missing, "huge {huge}");
        let changes = w.changes();
        w.write(new, "mine.md", "stays here\n");
        w.round(new).expect("reads");
        assert_eq!(w.read(new, "one.md"), "kept\n", "huge {huge}");
        change_key(&mut w, new).expect("nothing to do");
        assert_eq!(w.changes(), changes, "nothing is sent");
        assert_eq!(w.server_epoch(), 2, "huge {huge}");
    }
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

/// The first two devices each add one, and the two device lists are stored side
/// by side: neither is built on the other. Each new device has synced while
/// only the list naming it was there. Returns them.
fn two_lists_side_by_side(w: &mut World) -> [usize; 2] {
    let first = w.add(0);
    let second = w.add(1);
    // The first list is written before the second arrives, and sent after it.
    w.h.arm_manifest_failure();
    let _ = w.round(0);
    let before = w.last_seq();
    w.round(1).expect("the second list");
    let sent: Vec<BlobId> = w.rows_after(before).iter().map(|(_, id)| *id).collect();
    w.round(second).expect("listed");
    w.h.server.lock().unwrap().hidden_rows = sent;
    w.round(0).expect("sends the first list");
    w.round(first).expect("listed");
    w.h.server.lock().unwrap().hidden_rows.clear();
    [first, second]
}

/// Whether the list `device` saved names `other`.
fn lists(w: &mut World, device: usize, other: usize) -> bool {
    let fingerprint = w.fingerprint(other);
    w.saved_state(device)["roster"]
        .as_array()
        .expect("list saved")
        .iter()
        .any(|entry| entry["fingerprint"] == fingerprint.as_str())
}

#[test]
fn a_device_either_of_two_lists_names_keeps_its_place_through_a_removal() {
    let mut w = World::new(3);
    let added = two_lists_side_by_side(&mut w);
    w.round(2).expect("reads both lists");
    let phone = w.fingerprint(1);
    let unlisted = w
        .with(2, |e| {
            futures::executor::block_on(e.unlisted_devices(std::slice::from_ref(&phone)))
        })
        .expect("asked");
    assert_eq!(
        unlisted,
        Vec::<String>::new(),
        "to be removed and added again"
    );
    w.remove(2, 1)
        .expect("removed, and no other device with it");
    for device in added {
        w.round(device).expect("has the new key");
        assert_eq!(w.session(device).epoch, 2);
    }
    // The removed one, which both lists name, leaves the list.
    w.round(2).expect("publishes the list");
    assert!(!lists(&mut w, 2, 1), "a removed device is still listed");
    assert!(added.iter().all(|device| lists(&mut w, 2, *device)));
}

#[test]
fn a_removal_made_by_a_device_either_of_two_lists_names_is_followed() {
    for which in 0..2 {
        let mut w = World::new(3);
        let added = two_lists_side_by_side(&mut w);
        let by = added[which];
        w.round(2).expect("reads both lists");
        // No round first, as when one could not finish: what it names is all
        // there is to go by.
        let mut gone = vec![w.removed(1)];
        let ask = vec![gone[0].fingerprint.clone()];
        let named = w
            .with(by, |e| {
                futures::executor::block_on(e.unlisted_devices(&ask))
            })
            .expect("asked");
        gone.extend(named.into_iter().map(|fingerprint| RemovedDevice {
            fingerprint,
            name: String::new(),
        }));
        w.with(by, |e| futures::executor::block_on(e.remove_devices(&gone)))
            .expect("removed");
        let followed = w.round(2);
        assert!(followed.is_ok(), "by new device {which}: {followed:?}");
        assert_eq!(w.session(2).epoch, 2);
    }
}

#[test]
fn a_device_merge_and_sync_cannot_give_the_key_is_signed_out_and_said() {
    let mut w = World::new(3);
    let backup = w.h.backup();
    let phone = w.fingerprint(1);
    w.remove(0, 1).expect("removed");
    w.h.restore(&backup);
    // Added to the restored server by the third device, which the one that
    // merges has not heard from.
    let new = w.add(2);
    let added = w.fingerprint(new);
    assert!(matches!(w.round(0), Err(EngineError::Rollback)));
    let mut went = w
        .with(0, |e| futures::executor::block_on(e.merge_with_server()))
        .expect("merge");
    went.sort();
    let mut both = [phone, added];
    both.sort();
    assert_eq!(went, both);
    assert!(is_revoked(&w.round(new)));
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
        /// The server does it and the device never hears.
        lost_reply: bool,
    },
    /// A device pairs another.
    Add(usize),
    Backup,
    /// The server goes back to the last backup.
    Restore,
    /// A dishonest server takes what a removed device writes, on a copy from
    /// before the removal, and shows it as its own.
    PassOn {
        which: usize,
        /// Every device still here syncs first, so all have heard.
        heard_first: bool,
    },
    /// The server shows again what it passed on before.
    Replay(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let device = || 0..MOST_DEVICES;
    prop_oneof![
        5 => device().prop_map(Step::Write),
        5 => device().prop_map(Step::Round),
        2 => device().prop_map(Step::CutRound),
        3 => (device(), device(), any::<bool>())
            .prop_map(|(by, gone, lost_reply)| Step::Remove { by, gone, lost_reply }),
        1 => device().prop_map(Step::Add),
        1 => Just(Step::Backup),
        1 => Just(Step::Restore),
        3 => (device(), any::<bool>())
            .prop_map(|(which, heard_first)| Step::PassOn { which, heard_first }),
        1 => device().prop_map(Step::Replay),
    ]
}

const MOST_DEVICES: usize = 5;

/// Whether the person has to add this device again.
fn left_behind(error: &EngineError) -> bool {
    match error {
        EngineError::Client(ClientError::Rejected { code, .. }) => {
            code == "revoked" || code == "bad_signature"
        }
        EngineError::Client(
            ClientError::Crypto(delu_crypt::Error::NotWrapped) | ClientError::UnfamiliarSigner,
        ) => true,
        _ => false,
    }
}

impl World {
    /// Adds a device again, keeping its notes and what it had synced, as the
    /// app does: through another device, or with the recovery key.
    fn add_again(&mut self, device: usize, honest: &[usize]) {
        let approver = honest
            .iter()
            .copied()
            .find(|a| *a != device && self.round(*a).is_ok());
        let secrets = MemorySecretStore::new();
        if let Some(approver) = approver {
            let mut session = self.session(approver);
            let mut rng_a = self.rng();
            let mut rng_b = self.rng();
            pair_b(
                &self.h,
                &self.devices[approver].secrets,
                &secrets,
                &mut rng_a,
                &mut rng_b,
                &mut session,
            );
        } else {
            let mut rng = self.rng();
            let mut client = self.h.client(&secrets, &mut rng, "Recovered");
            futures::executor::block_on(client.recover(self.vault_id, &self.recovery, &[]))
                .expect("recovered");
        }
        self.devices[device].secrets = secrets;
        let joined = self.with(device, |e| {
            futures::executor::block_on(e.join_preview()).map(drop)
        });
        assert!(joined.is_ok(), "{joined:?}");
    }

    /// Syncs until every device in `honest` is in step, pressing what a
    /// person would press: Merge and sync, or adding the device again.
    fn settle(&mut self, honest: &[usize]) -> Result<(), String> {
        let mut calm_rounds = 0;
        let mut last = String::new();
        for _ in 0..12 {
            let mut all = true;
            for &device in honest {
                let mut result = self.round(device);
                if matches!(result, Err(EngineError::Rollback)) {
                    result = self.merge(device).and_then(|()| self.round(device));
                }
                match result {
                    Ok(()) => {}
                    Err(error) if left_behind(&error) => {
                        all = false;
                        self.add_again(device, honest);
                    }
                    Err(error) => {
                        all = false;
                        last = format!("device {device}: {error:?}");
                    }
                }
            }
            calm_rounds = if all { calm_rounds + 1 } else { 0 };
            if calm_rounds == 3 {
                return Ok(());
            }
        }
        Err(last)
    }

    fn files_text(&self, device: usize) -> String {
        files_in(&self.devices[device].vault)
            .iter()
            .map(|path| self.read(device, path))
            .collect()
    }

    /// The removal as the app makes it, naming the devices it would leave
    /// without the key.
    fn try_remove(&mut self, by: usize, gone: usize) -> Result<(), EngineError> {
        let target = self.removed(gone);
        self.round(by)?;
        let ask = vec![target.fingerprint.clone()];
        let named = self.with(by, |e| {
            futures::executor::block_on(e.unlisted_devices(&ask))
        })?;
        let mut all = vec![target];
        all.extend(named.into_iter().map(|fingerprint| RemovedDevice {
            fingerprint,
            name: String::new(),
        }));
        self.with(by, |e| {
            futures::executor::block_on(e.remove_devices(&all)).map(drop)
        })
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Edits, rounds, cut rounds, removals (some with the reply lost), new
    /// devices, restored servers and a server that passes on and replays what
    /// removed devices write, in any order: the devices left converge, every
    /// line they wrote is on each of them, what they write at the end opens
    /// with nothing a removed device holds, and no line a removed device wrote
    /// after every device had heard of its removal is on any of them.
    // Reason: one list of steps and what must hold after any of them.
    #[allow(clippy::too_many_lines)]
    #[test]
    fn removals_among_edits_lose_nothing(steps in prop::collection::vec(step(), 1..24)) {
        let mut w = World::new(3);
        let mut gone = vec![false; 3];
        let mut written: Vec<(usize, String)> = Vec::new();
        let mut backup = w.h.backup();
        let mut removed_at_backup = gone.clone();
        // Each removed device and the server as it was before its removal.
        let mut forks: Vec<(usize, MemoryStore)> = Vec::new();
        let mut shown = Vec::new();
        // A restore from before its removal lets a device back in.
        let mut back_in = std::collections::BTreeSet::new();
        let mut late: Vec<(usize, String)> = Vec::new();
        let mut lost_text = LostText::default();
        for (n, step) in steps.into_iter().enumerate() {
            let count = gone.len();
            match step {
                Step::Write(d) if !gone[d % count] => {
                    let d = d % count;
                    // One word, which no merge can split.
                    let line = format!("entry{n}from{d}");
                    let text = format!("{}\n{line}\n", w.read(d, "shared.md"));
                    w.write(d, "shared.md", &text);
                    written.push((d, line));
                }
                // What a round answers after a restore is settled at the end.
                Step::Round(d) => {
                    if w.round(d % count).is_ok() {
                        lost_text.round_ended(&w, d % count);
                    }
                }
                Step::CutRound(d) => {
                    w.h.arm_manifest_failure();
                    let _ = w.round(d % count);
                    w.h.disarm_manifest_failure();
                }
                Step::Remove { by, gone: target, lost_reply } => {
                    let (by, target) = (by % count, target % count);
                    if by == target || gone[by] || gone[target] {
                        continue;
                    }
                    let fork = w.h.backup();
                    w.h.server.lock().unwrap().lose_removal_reply = lost_reply;
                    let before = w.server_epoch();
                    let _ = w.try_remove(by, target);
                    w.h.server.lock().unwrap().lose_removal_reply = false;
                    // The server did it, heard or not.
                    gone[target] = w.server_epoch() > before;
                    if gone[target] {
                        forks.push((target, fork));
                    }
                }
                Step::PassOn { which, heard_first } if !forks.is_empty() => {
                    if heard_first {
                        for h in (0..count).filter(|h| !gone[*h]) {
                            if w.round(h).is_ok() {
                                lost_text.round_ended(&w, h);
                            }
                        }
                    }
                    let at = which % forks.len();
                    let (d, fork) = (forks[at].0, forks[at].1.clone());
                    let fingerprint = w.fingerprint(d);
                    let heard = (0..count)
                        .filter(|h| !gone[*h])
                        .all(|h| w.noted_removed(h).contains(&fingerprint));
                    let line = format!("late{n}from{d}");
                    let written_now = w.pass_on(&fork, |w| {
                        let text = format!("{}\n{line}\n", w.read(d, "shared.md"));
                        w.write(d, "shared.md", &text);
                        let _ = w.round(d);
                        forks[at].1 = w.h.backup();
                    });
                    if !written_now.is_empty() {
                        let rows = w.missing_from_server(&forks[at].1);
                        w.inject(&rows);
                        shown.push(rows);
                        if heard {
                            late.push((d, line));
                        }
                    }
                }
                Step::Replay(which) if !shown.is_empty() => {
                    // Again, or after a restore took it away.
                    w.inject(&shown[which % shown.len()]);
                }
                Step::Add(by) if count < MOST_DEVICES && !gone[by % count] => {
                    if w.round(by % count).is_ok() {
                        lost_text.round_ended(&w, by % count);
                        let new = w.add(by % count);
                        gone.push(false);
                        if w.round(new).is_ok() {
                            lost_text.round_ended(&w, new);
                        }
                    }
                }
                Step::Backup => {
                    backup = w.h.backup();
                    removed_at_backup.clone_from(&gone);
                    lost_text.backed_up();
                }
                Step::Restore => {
                    w.h.restore(&backup);
                    lost_text.restored();
                    // What was written on top of the history now lost would
                    // stop any device, whoever had written it.
                    forks.clear();
                    shown.clear();
                    back_in.extend((0..count).filter(|d| {
                        gone[*d] && !removed_at_backup.get(*d).copied().unwrap_or(false)
                    }));
                }
                _ => {}
            }
        }
        let honest: Vec<usize> = (0..gone.len()).filter(|d| !gone[*d]).collect();
        let may_double = lost_text.may_double(&w, &honest);
        let settled = w.settle(&honest);
        prop_assert!(settled.is_ok(), "{settled:?}");

        // A removal some device still here knows of holds.
        let noted: Vec<String> = honest.iter().map(|d| w.noted_removed(*d)).collect();
        let removed: Vec<usize> = (0..gone.len())
            .filter(|d| gone[*d])
            .filter(|d| {
                let fingerprint = w.fingerprint(*d);
                noted.iter().any(|n| n.contains(&fingerprint))
            })
            .collect();
        let held: Vec<Vec<VaultKey>> = removed.iter().map(|d| w.keys_of(*d)).collect();
        let since = w.last_seq();
        for &d in &honest {
            let line = format!("lastfrom{d}");
            let text = format!("{}\n{line}\n", w.read(d, "shared.md"));
            w.write(d, "shared.md", &text);
            written.push((d, line));
        }
        let settled = w.settle(&honest);
        prop_assert!(settled.is_ok(), "{settled:?}");

        for &d in &honest {
            for (path, text) in w.library(d) {
                let once: Vec<&str> =
                    text.lines().filter(|line| !may_double.contains(*line)).collect();
                let once = once.join("\n");
                prop_assert_eq!(
                    doubled(&once), None,
                    "{}: {} holds a line twice: {}", d, path, text
                );
            }
            let text = w.files_text(d);
            for (by, line) in &late {
                prop_assert!(
                    back_in.contains(by) || !text.contains(line.as_str()),
                    "{d} took {line} from a removed device: {text}"
                );
            }
            for (by, line) in &written {
                if !gone[*by] {
                    prop_assert!(text.contains(line.as_str()), "{d} lost {line}: {text}");
                }
            }
        }
        for keys in &held {
            w.assert_closed_to(keys, since);
        }
        for d in removed {
            let result = w.round(d);
            prop_assert!(result.is_err(), "a removed device synced");
        }
    }
}

/// What a leaving device sends after the remover's last read is not in the new
/// history, and no device loses it: whoever has the words keeps them, and they
/// reach the others from there.
#[test]
fn what_a_leaving_device_sent_last_is_never_deleted_elsewhere() {
    const NEW: &str = "sent at the last moment";
    const ADDED: &str = "a line typed on the phone";
    // Whether the third device had taken it before the removal.
    for taken in [false, true] {
        let mut w = World::new(3);
        w.write(0, "old.md", "first\n");
        for device in [0, 1, 2] {
            w.round(device).expect("shared");
        }
        let fork = w.h.backup();
        let rows = w.pass_on(&fork, |w| {
            w.write(1, "just.md", &format!("{NEW}\n"));
            w.write(1, "old.md", &format!("first\n\n{ADDED}\n"));
            w.round(1).expect("sends");
            if taken {
                w.round(2).expect("takes it");
            }
        });
        let vault = w.vault_id;
        w.before_removal(move |store| signed::inject_into(store, vault, &rows));
        w.remove(0, 1).expect("removed");
        assert!(
            !files_in(&w.devices[0].vault).contains(&"just.md".to_string()),
            "the removal waited for it"
        );
        let holds = |w: &World, device: usize| {
            assert!(w.read(device, "just.md").contains(NEW), "{taken} {device}");
            assert!(w.read(device, "old.md").contains(ADDED), "{taken} {device}");
        };
        for device in [2, 0, 2, 0] {
            w.round(device).expect("in step");
        }
        holds(&w, 1);
        if taken {
            holds(&w, 2);
            holds(&w, 0);
        }
        w.add_again(1, &[0, 2]);
        for device in [1, 0, 2, 1, 0, 2] {
            w.round(device).expect("in step");
        }
        for device in [0, 1, 2] {
            holds(&w, device);
        }
    }
}
