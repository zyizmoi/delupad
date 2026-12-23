//! Scenes of the fifth security review: whether the fixes for the fourth hold,
//! and the two gaps the test check found. Each asserts what the spec (§7.2,
//! §7.6) promises. Five fail on b61b89b87: the lost side of a clash, the two
//! of a second removal and the two of a removal only heard of.

use std::collections::BTreeMap;
use std::sync::Mutex;

use delu_crypt::{seal, sign_change};
use delu_ports::{Meta, SecretStore};
use delu_sync::engine::RoundReport;
use delu_sync::manifest::{DeltaManifest, MANIFEST_VERSION};

use super::*;

/// The server lost a file only the phone and the tablet had. The removal keeps
/// it out of the new history and names it. A second removal builds its history
/// from the first and names nothing, so a tablet that was away for both takes
/// the missing entry for a deletion.
#[test]
fn a_second_removal_does_not_delete_the_note_the_first_could_not_read() {
    let mut w = World::new(4);
    w.ballast();
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.write(1, "new.md", "only the phone and tablet have this\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.server_loses(2, "new.md");
    w.remove(0, 1).expect("removed");
    w.remove(0, 3).expect("removed again");
    w.round(2).expect("follows");
    assert!(
        w.all_of(2).contains("only the phone"),
        "the only copy was deleted: {:?}",
        files_in(&w.devices[2].vault)
    );
}

/// The same where the server lost a newer version: the tablet's is replaced by
/// the older one the root kept.
#[test]
fn a_second_removal_does_not_put_an_older_version_over_a_newer_one() {
    let mut w = World::new(4);
    w.ballast();
    w.write(0, "old.md", "first\n");
    for device in [0, 1, 2, 3] {
        w.round(device).expect("shared");
    }
    w.write(1, "old.md", "second\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.server_loses(2, "old.md");
    w.remove(0, 1).expect("removed");
    w.remove(0, 3).expect("removed again");
    w.round(2).expect("follows");
    assert!(
        w.all_of(2).contains("second"),
        "the newer text was replaced: {:?}",
        w.read(2, "old.md")
    );
}

/// One removal, then the summary a joined device or a long run writes, read by
/// the tablet only afterwards. Guard for the two above: it is the second
/// removal that drops the name, not anything said after the first.
#[test]
fn a_note_the_new_history_could_not_read_stays_after_later_changes() {
    let mut w = World::new(3);
    w.ballast();
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(1, "new.md", "only the phone and tablet have this\n");
    w.round(1).expect("sends");
    w.round(2).expect("reads");
    w.server_loses(2, "new.md");
    w.remove(0, 1).expect("removed");
    let added = w.add(0);
    w.round(added).expect("reads");
    w.write(0, "later.md", "later\n");
    w.round(0).expect("sends");
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("only the phone"));
}

/// Whether nothing `device` sent after `since` opens with a key `gone` holds.
fn closed_to(w: &mut World, gone: usize, since: u64) -> bool {
    let keys = w.keys_of(gone);
    w.rows_after(since).iter().all(|(_, blob)| {
        let sealed = w.h.stored_blob(&w.vault_id, blob);
        let Ok(change) = delu_crypt::verify_change(&sealed, w.vault_id, *blob) else {
            return true;
        };
        keys.iter().all(|key| {
            delu_crypt::open(
                key.as_bytes(),
                Kind::Manifest,
                w.vault_id,
                *blob,
                change.envelope,
            )
            .is_err()
        })
    })
}

/// The server goes back to `fork`, where the phone is still in, and the phone
/// removes `victim` there. `device` presses Merge and sync and writes. Returns
/// whether the phone can read what was written.
fn taken_over(w: &mut World, fork: &MemoryStore, device: usize, victim: usize) -> bool {
    w.h.restore(fork);
    w.remove(1, victim)
        .expect("on the fork the phone removes it");
    assert!(matches!(w.round(device), Err(EngineError::Rollback)));
    if w.merge(device).is_err() {
        return false;
    }
    let since = w.last_seq();
    w.write(
        device,
        "secret.md",
        "written long after the phone was removed\n",
    );
    w.round(device).expect("sends");
    assert!(w.rows_after(since).len() > 1, "nothing was sent");
    !closed_to(w, 1, since)
}

/// §7.2: "a removal the person made on this device still does" bar the device.
/// The laptop removes the phone and the server's reply is lost. The laptop
/// reads its own record the next round and notes the removal as only heard of.
#[test]
fn a_removal_made_here_still_bars_when_its_reply_was_lost() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    let gone = w.removed(1);
    w.h.server.lock().unwrap().lose_removal_reply = true;
    let result = w.with(0, |e| {
        futures::executor::block_on(e.remove_devices(&[gone]))
    });
    assert!(result.is_err(), "the reply was lost");
    w.round(0).expect("follows its own removal");
    assert_eq!(w.server_epoch(), 2);
    assert!(
        !taken_over(&mut w, &fork, 0, 2),
        "the laptop took the removed phone's key"
    );
}

/// The same promise for a removal made by pressing Merge and sync: the tablet
/// heard of the phone's removal, the server went back, and the tablet's press
/// removed the phone again. It still counts as only heard of.
#[test]
fn a_removal_made_by_merge_and_sync_still_bars_the_next_time() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    w.round(2).expect("the tablet hears of it");
    w.h.restore(&fork);
    assert!(matches!(w.round(2), Err(EngineError::Rollback)));
    w.merge(2).expect("the tablet removes the phone again");
    assert_eq!(w.server_epoch(), 2);
    assert!(
        !taken_over(&mut w, &fork, 2, 0),
        "the tablet took the removed phone's key"
    );
}

/// The control: the remover, whose reply arrived, refuses the phone's key.
#[test]
fn a_removal_made_here_bars_the_removed_device_for_good() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let fork = w.h.backup();
    w.remove(0, 1).expect("removed");
    assert!(!taken_over(&mut w, &fork, 0, 2));
}

/// §7.2: who made a removal is read from its signed record. The laptop presses
/// Remove for the phone and the tablet's removal of it lands first. The laptop
/// signed nothing, so it has only heard of this one and, the server gone back,
/// takes it back (limit 7).
#[test]
fn another_devices_removal_that_lands_first_is_only_heard_of() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let before = w.h.backup();
    w.remove(2, 1).expect("the tablet removes the phone");
    let after = w.h.backup();
    w.h.restore(&before);
    // The laptop's request finds the server as the tablet's removal left it.
    w.before_removal(move |store| *store = after);
    w.remove(0, 1).expect("the phone is out either way");
    assert!(w.h.server.lock().unwrap().before_removal.is_none());
    assert_eq!(w.server_epoch(), 2);
    let phone = w.fingerprint(1);
    assert!(w.noted_removed(0).contains(&phone), "not noted");
    assert!(
        taken_over(&mut w, &before, 0, 2),
        "the laptop barred it as its own removal"
    );
    assert!(!w.noted_removed(0).contains(&phone), "not taken back");
}

// Second ways in: the first held, the second did not.

/// The phone's lie as a change instead of a summary: it names the tablet's
/// newest change as a parent, and the server will not give that one to the
/// remover at all. A change cannot be folded without its parents, so the
/// remover's history does not name it and the tablet keeps its line.
#[test]
fn a_removed_devices_change_naming_an_unread_one_does_not_count_as_seen() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    let head = w.saved_state(1)["head"]
        .as_str()
        .expect("a head")
        .to_owned();
    w.write(2, "top.md", "start\nfrom the tablet\n");
    w.round(2).expect("sends");
    let newest = w.rows_after(0).last().expect("a row").1;
    let head_hash = w.hash_hex(head.parse().expect("an id"));
    let parent_hashes = BTreeMap::from([
        (head.clone(), head_hash),
        (newest.to_string(), w.hash_hex(newest)),
    ]);
    let change = DeltaManifest {
        v: MANIFEST_VERSION,
        parents: vec![head, newest.to_string()],
        parent_hashes,
        key_epoch: 1,
        at: NOW,
        device: w.fingerprint(1),
        device_name: "Phone".into(),
        upserts: BTreeMap::new(),
        deletes: Vec::new(),
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    let session = w.session(1);
    let blob = BlobId::from_bytes([85; 16]);
    let mut rng = w.rng();
    let sealed = seal(
        &mut rng,
        session.vault_key.as_bytes(),
        Kind::Manifest,
        session.epoch,
        w.vault_id,
        blob,
        &change.encode(),
    )
    .expect("sealed");
    let (sealed, _) =
        sign_change(&session.identity.signing, w.vault_id, blob, sealed).expect("signed");
    let now = *w.h.clock.now.lock().unwrap();
    raw_put(&w.h, &session.identity, w.vault_id, blob, &sealed, now);
    {
        let mut server = w.h.server.lock().unwrap();
        server.hidden_rows.push(newest);
        server.served.push((newest, None));
    }
    w.remove(0, 1).expect("removed");
    {
        let mut server = w.h.server.lock().unwrap();
        server.hidden_rows.clear();
        server.served.clear();
    }
    w.round(2).expect("follows");
    assert!(w.all_of(2).contains("from the tablet"), "{:?}", w.all_of(2));
}

/// Two devices changed one line, and the server lost one side before a third
/// read them. Neither text is taken off the device that wrote it, and the
/// third ends with what could be read.
#[test]
fn a_clash_with_a_side_the_server_lost_leaves_the_writers_text() {
    let mut w = World::new(3);
    w.write(0, "top.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    w.write(0, "top.md", "from the laptop\n");
    w.write(1, "top.md", "from the phone\n");
    // Two heads: the phone does not see the laptop's change before it sends.
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
    w.server_loses(1, "top.md");
    for device in [2, 2, 0, 1, 0, 1, 2] {
        // A round may stop on the lost file: that replaces nothing.
        let _ = w.round(device);
    }
    assert!(w.all_of(0).contains("from the laptop"), "{:?}", w.all_of(0));
    assert!(w.all_of(1).contains("from the phone"), "{:?}", w.all_of(1));
}

// The test check's two gaps.

/// A vault that cannot make the second copy of a note.
struct NoCopies(MemoryVault);

impl Vault for NoCopies {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.0.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.0.read(path)
    }
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.0.write(path, bytes)
    }
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.0.append(path, bytes)
    }
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        self.0.remove(path)
    }
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.0.rename(from, to)
    }
    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        self.0.stat(path)
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        if path.as_str().contains("(conflict") {
            return Box::pin(async { Err(PortError::Io("no room".into())) });
        }
        self.0.write_if_unchanged(path, expected_hash, bytes)
    }
}

/// A round of `device` on a vault that refuses second copies. `MemoryVault`
/// clones share their files.
fn round_without_copies(w: &mut World, device: usize) -> RoundReport {
    w.h.wait_a_minute();
    let session = w.session(device);
    let mut rng = w.rng();
    let kept = &w.devices[device];
    let vault = NoCopies(kept.vault.clone());
    let mut engine = SyncEngine::new(
        &w.h.http,
        &kept.secrets,
        &vault,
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
    futures::executor::block_on(engine.sync_round()).expect("round")
}

/// §7.6: a file that is not text, changed on two devices, is kept twice. Where
/// the second copy cannot be written, nothing is written here or sent over the
/// other device's.
#[test]
fn a_file_is_not_given_up_when_its_conflict_copy_is_refused() {
    let mut w = World::new(2);
    let path = "assets/pic.png";
    seed(&w.devices[0].vault, path, &[0xff, 1]);
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    seed(&w.devices[0].vault, path, &[0xff, 2]);
    w.round(0).expect("sends");
    seed(&w.devices[1].vault, path, &[0xff, 3]);
    let report = round_without_copies(&mut w, 1);
    assert!(report.skipped_dirty.iter().any(|p| p == path), "{report:?}");
    assert_eq!(read(&w.devices[1].vault, path), Some(vec![0xff, 3]));
    w.round(0).expect("reads");
    assert_eq!(
        read(&w.devices[0].vault, path),
        Some(vec![0xff, 2]),
        "sent over the other device's"
    );
}

/// §7.6: a note with clash marks and no common copy is moved aside before the
/// other one takes its place. Where the copy cannot be written, it stays.
#[test]
fn a_note_is_not_replaced_when_its_set_aside_copy_is_refused() {
    let marked = "one\n\n<!-- delu-clash -->\n\nmine\n\n<!-- delu-clash-also -->\n\ntheirs\n\n<!-- /delu-clash -->\n";
    let mine = "one\nthird\n";
    let mut w = World::new(2);
    w.write(0, "a.md", marked);
    w.round(0).expect("sends");
    w.write(1, "a.md", mine);
    let report = round_without_copies(&mut w, 1);
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.md"),
        "{report:?}"
    );
    assert_eq!(w.read(1, "a.md"), mine, "replaced without its copy");
    w.round(0).expect("reads");
    assert_eq!(w.read(0, "a.md"), marked);
}

/// A sync state store that keeps every byte ever written to it.
#[derive(Default)]
struct Written {
    inner: MemorySyncStateStore,
    all: Mutex<Vec<(String, Vec<u8>)>>,
}

impl SyncStateStore for Written {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.inner.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        self.all.lock().unwrap().push((key.into(), bytes.to_vec()));
        self.inner.put(key, bytes)
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.delete(key)
    }
}

/// Every way a key could be spelled in a file.
fn spellings(key: &[u8]) -> Vec<Vec<u8>> {
    let hex = delu_crypt::hex_encode(key);
    let b64 = delu_crypt::b64_encode(key);
    let listed = serde_json::to_string(key).expect("a list");
    vec![
        key.to_vec(),
        hex.to_uppercase().into_bytes(),
        hex.into_bytes(),
        b64.replace('-', "+").replace('_', "/").into_bytes(),
        b64.into_bytes(),
        listed.into_bytes(),
    ]
}

fn holds_bytes(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

/// No key of the sync reaches the engine's own files or the library, through
/// a first sync, a change, a removal and what follows it. Only the secret store
/// holds them. This is about what the library writes: the app's own stores are
/// not reached from here.
#[test]
fn no_sync_key_is_written_outside_the_secret_store() {
    let mut w = World::new(3);
    let watched = [Written::default(), Written::default()];
    let watch = |w: &mut World, device: usize, state: &Written| {
        w.h.wait_a_minute();
        let session = w.session(device);
        let mut rng = w.rng();
        let kept = &w.devices[device];
        let mut engine = SyncEngine::new(
            &w.h.http,
            &kept.secrets as &(dyn SecretStore + Send + Sync),
            &kept.vault,
            state,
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
        futures::executor::block_on(engine.sync_round()).expect("round");
    };
    w.write(0, "top.md", "start\n");
    watch(&mut w, 0, &watched[0]);
    watch(&mut w, 1, &watched[1]);
    w.write(1, "top.md", "start\nmore\n");
    watch(&mut w, 1, &watched[1]);
    watch(&mut w, 0, &watched[0]);
    w.remove(0, 2).expect("removed");
    watch(&mut w, 0, &watched[0]);
    watch(&mut w, 1, &watched[1]);

    let mut keys: Vec<Vec<u8>> = vec![w.recovery.as_bytes().to_vec()];
    keys.push(w.recovery.to_code().into_bytes());
    for device in [0, 1] {
        keys.extend(w.keys_of(device).iter().map(|key| key.as_bytes().to_vec()));
        let identity = w.session(device).identity;
        keys.push(identity.signing.to_bytes().to_vec());
        keys.push(identity.x_secret.to_bytes().to_vec());
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for state in &watched {
        files.extend(state.all.lock().unwrap().iter().cloned());
    }
    assert!(files.len() > 5, "nothing was watched");
    for device in [0, 1] {
        for path in files_in(&w.devices[device].vault) {
            let bytes = read(&w.devices[device].vault, &path).expect("a file");
            files.push((path, bytes));
        }
    }
    for (name, bytes) in &files {
        for key in &keys {
            for spelled in spellings(key) {
                assert!(!holds_bytes(bytes, &spelled), "a key is written in {name}");
            }
        }
    }
}
