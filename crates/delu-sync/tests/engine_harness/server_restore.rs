//! A server restored from an older backup, and a server with no room.

use delu_sync::engine::EngineError;

use super::*;

const FILES: [&str; 3] = ["a.md", "b.md", "c.md"];

fn vault_id(device: &Device<'_>) -> VaultId {
    device.session().vault_id
}

fn try_round(device: &mut Device<'_>) -> Result<(), EngineError> {
    futures::executor::block_on(device.sync_round()).map(drop)
}

#[allow(clippy::needless_pass_by_value)] // Reason: reads better at call sites.
fn assert_went_back(result: Result<(), EngineError>) {
    assert!(
        matches!(&result, Err(EngineError::Rollback)),
        "expected the device to notice the older server, got {result:?}"
    );
}

/// Today: the round succeeds and the phone's later edit never arrives.
#[test]
fn a_device_that_synced_after_the_backup_notices_with_nothing_to_send() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut pair.a);
    // Any later round, as on the next focus: it reads its own change back.
    round(&mut pair.a);
    h.restore(&backup);
    seed(pair.vault_b, "b.md", b"phone, after the restore\n");
    round(&mut pair.b);
    assert_went_back(try_round(&mut pair.a));
    assert_eq!(
        read_text(pair.vault_a, "a.md"),
        "laptop, after the backup\n"
    );
    assert_eq!(read_text(pair.vault_a, "b.md"), "the note b.md\n");
}

/// The device only pulled after the backup: nothing of its own is lost,
/// but the history it read is.
#[test]
fn a_device_that_only_pulled_after_the_backup_notices() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut pair.a);
    round(&mut pair.b);
    h.restore(&backup);
    assert_went_back(try_round(&mut pair.b));
}

/// Today: the edit is published on top of lost history, and every other
/// device then fails with a damaged state.
#[test]
fn an_edit_after_a_restore_is_never_sent() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&backup);
    let id = vault_id(&pair.a);
    let before = h.changes(&id);
    seed(pair.vault_a, "c.md", b"laptop, after the restore\n");
    assert_went_back(try_round(&mut pair.a));
    assert_went_back(try_round(&mut pair.a));
    assert_eq!(h.changes(&id), before, "nothing reached the server");
    round(&mut pair.b);
}

/// The server's numbers catch up with the device's: the same number now
/// names something else.
#[test]
fn a_restored_server_that_has_moved_on_is_still_noticed() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut pair.a);
    h.restore(&backup);
    for i in 0..5 {
        seed(pair.vault_b, "b.md", format!("phone edit {i}\n").as_bytes());
        round(&mut pair.b);
    }
    assert_went_back(try_round(&mut pair.a));
}

/// The upload of an edit died half way, and the server then lost the parts
/// it had acknowledged. Sending the rest would name files nobody has.
#[test]
fn a_half_sent_edit_is_not_finished_on_an_older_server() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, half sent\n");
    h.arm_manifest_failure();
    assert!(try_round(&mut pair.a).is_err(), "the manifest never landed");
    h.restore(&backup);
    let id = vault_id(&pair.a);
    let before = h.changes(&id);
    assert_went_back(try_round(&mut pair.a));
    assert_eq!(h.changes(&id), before, "nothing reached the server");
    round(&mut pair.b);
}

#[test]
fn a_device_that_did_not_sync_after_the_backup_carries_on() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    round(&mut pair.a);
    let backup = h.backup();
    h.restore(&backup);
    round(&mut pair.a);
    seed(pair.vault_a, "a.md", b"laptop, after the restore\n");
    round(&mut pair.a);
    seed(pair.vault_b, "b.md", b"phone, after the restore\n");
    round(&mut pair.b);
    round(&mut pair.a);
    for vault in [pair.vault_a, pair.vault_b] {
        assert_eq!(read_text(vault, "a.md"), "laptop, after the restore\n");
        assert_eq!(read_text(vault, "b.md"), "phone, after the restore\n");
    }
}

fn merge(device: &mut Device<'_>) {
    futures::executor::block_on(device.merge_with_server()).expect("merge");
}

/// Sees the message, presses the button, and lets the round run.
fn press(device: &mut Device<'_>) {
    assert_went_back(try_round(device));
    merge(device);
    round(device);
}

fn gone(vault: &MemoryVault, path: &str) {
    futures::executor::block_on(vault.remove(&VaultPath::new(path).unwrap())).expect("remove");
}

/// Every file with its text.
fn library(vault: &MemoryVault) -> Vec<(String, String)> {
    files_in(vault)
        .into_iter()
        .map(|path| {
            let text = read_text(vault, &path);
            (path, text)
        })
        .collect()
}

fn pairs(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
        .collect()
}

/// After a backup, the laptop edits a note, adds one and deletes one, and
/// reads its own changes back. Then the server is restored.
fn restored_under_the_laptop(h: &Harness, pair: &mut Pair<'_>) {
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, newer\n");
    seed(pair.vault_a, "d.md", b"written after the backup\n");
    gone(pair.vault_a, "c.md");
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&backup);
}

const AFTER_THE_PRESS: [(&str, &str); 4] = [
    ("a.md", "laptop, newer\n"),
    ("b.md", "phone, after the restore\n"),
    ("c.md", "the note c.md\n"),
    ("d.md", "written after the backup\n"),
];

#[test]
fn the_press_sends_newer_text_again_and_deletes_nothing() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    restored_under_the_laptop(&h, &mut pair);
    seed(pair.vault_b, "b.md", b"phone, after the restore\n");
    round(&mut pair.b);
    let id = vault_id(&pair.a);
    assert_went_back(try_round(&mut pair.a));
    let before = h.changes(&id);
    merge(&mut pair.a);
    assert_eq!(h.changes(&id), before, "the press itself sends nothing");
    assert_eq!(
        library(pair.vault_a).len(),
        3,
        "the press writes no note: {:?}",
        library(pair.vault_a)
    );
    round(&mut pair.a);
    round(&mut pair.b);
    round(&mut pair.a);
    assert_eq!(library(pair.vault_a), pairs(&AFTER_THE_PRESS));
    assert_eq!(library(pair.vault_b), pairs(&AFTER_THE_PRESS));
    // The pause before mass deletions still applies.
    for (path, _) in AFTER_THE_PRESS {
        gone(pair.vault_a, path);
    }
    assert!(matches!(
        try_round(&mut pair.a),
        Err(EngineError::MassDeletePaused { .. })
    ));
}

#[test]
fn notes_changed_on_both_sides_keep_both_versions() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    restored_under_the_laptop(&h, &mut pair);
    seed(pair.vault_b, "a.md", b"phone, meanwhile\n");
    round(&mut pair.b);
    press(&mut pair.a);
    round(&mut pair.b);
    for vault in [pair.vault_a, pair.vault_b] {
        let note = read_text(vault, "a.md");
        assert!(
            note.contains("laptop, newer") && note.contains("phone, meanwhile"),
            "{note}"
        );
    }
}

/// Three devices; the third never saw what the server lost.
struct Trio {
    h: Harness,
    stores: Stores,
    secrets_c: MemorySecretStore,
    state_c: MemorySyncStateStore,
    vault_c: MemoryVault,
}

#[derive(Debug, Clone, Copy)]
enum Order {
    LaptopFirst,
    PhoneFirst,
    BothAtOnce,
}

// Reason: one story over three devices; names follow the devices.
#[allow(clippy::too_many_lines, clippy::many_single_char_names)]
fn three_devices(order: Order) {
    let mut trio = Trio {
        h: Harness::new(),
        stores: Stores::new(),
        secrets_c: MemorySecretStore::new(),
        state_c: MemorySyncStateStore::new(),
        vault_c: MemoryVault::new(),
    };
    let h = &trio.h;
    let s = &mut trio.stores;
    let mut rng_c = LcgRandom::new(33);
    for path in FILES {
        seed(&s.vault_a, path, format!("the note {path}\n").as_bytes());
    }
    let mut client = h.client(&s.secrets_a, &mut s.rng_a, "Laptop");
    let mut created = create_sync(&mut client);
    let session_b = pair_b(
        h,
        &s.secrets_a,
        &s.secrets_b,
        &mut s.rng_a,
        &mut s.rng_b,
        &mut created.session,
    );
    let session_c = pair_b(
        h,
        &s.secrets_a,
        &trio.secrets_c,
        &mut s.rng_a,
        &mut rng_c,
        &mut created.session,
    );
    let history = RecordingHistory::default;
    let mut a = engine(
        h,
        &s.secrets_a,
        &s.vault_a,
        &s.state_a,
        &mut s.rng_a,
        history(),
        "Laptop",
        created.session,
    );
    let mut b = engine(
        h,
        &s.secrets_b,
        &s.vault_b,
        &s.state_b,
        &mut s.rng_b,
        history(),
        "Phone",
        session_b,
    );
    let mut c = engine(
        h,
        &trio.secrets_c,
        &trio.vault_c,
        &trio.state_c,
        &mut rng_c,
        history(),
        "Tablet",
        session_c,
    );
    round(&mut a);
    round(&mut b);
    round(&mut c);
    let backup = h.backup();
    seed(&s.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut a);
    round(&mut b);
    seed(&s.vault_b, "b.md", b"phone, after the backup\n");
    round(&mut b);
    round(&mut a);
    round(&mut a);
    round(&mut b);
    h.restore(&backup);
    seed(&trio.vault_c, "c.md", b"tablet, after the restore\n");
    round(&mut c);
    assert_went_back(try_round(&mut a));
    assert_went_back(try_round(&mut b));
    match order {
        Order::LaptopFirst => {
            press(&mut a);
            press(&mut b);
        }
        Order::PhoneFirst => {
            press(&mut b);
            press(&mut a);
        }
        Order::BothAtOnce => {
            merge(&mut a);
            merge(&mut b);
            // Neither sees the other's manifest before writing its own.
            h.arm_manifest_failure();
            assert!(try_round(&mut a).is_err());
            h.arm_manifest_failure();
            assert!(try_round(&mut b).is_err());
            round(&mut a);
            round(&mut b);
        }
    }
    for _ in 0..3 {
        round(&mut a);
        round(&mut b);
        round(&mut c);
    }
    let expected = pairs(&[
        ("a.md", "laptop, after the backup\n"),
        ("b.md", "phone, after the backup\n"),
        ("c.md", "tablet, after the restore\n"),
    ]);
    for vault in [&s.vault_a, &s.vault_b, &trio.vault_c] {
        assert_eq!(library(vault), expected, "{order:?}");
    }
}

#[test]
fn either_device_may_press_first() {
    three_devices(Order::LaptopFirst);
    three_devices(Order::PhoneFirst);
}

#[test]
fn two_devices_may_press_at_the_same_time() {
    three_devices(Order::BothAtOnce);
}

/// So much happened after the backup that the device kept none of the
/// history the server still has: the press is then a join.
#[test]
fn with_no_shared_state_both_versions_are_kept() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, only here\n");
    for i in 0..105 {
        seed(pair.vault_a, "b.md", format!("edit {i}\n").as_bytes());
        round(&mut pair.a);
        h.wait_a_minute();
    }
    h.restore(&backup);
    press(&mut pair.a);
    let note = read_text(pair.vault_a, "a.md");
    assert!(
        note.contains("laptop, only here") && note.contains("the note a.md"),
        "nothing replaced either side: {note}"
    );
}

#[test]
fn another_rollback_stops_sync_again() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"one\n");
    round(&mut pair.a);
    h.restore(&backup);
    let id = vault_id(&pair.a);
    assert_went_back(try_round(&mut pair.a));
    merge(&mut pair.a);
    // Back again before the round after the press.
    let moved = h.backup();
    seed(pair.vault_b, "b.md", b"phone\n");
    round(&mut pair.b);
    let newer = h.backup();
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&moved);
    let before = h.changes(&id);
    assert_went_back(try_round(&mut pair.a));
    assert_went_back(try_round(&mut pair.a));
    assert_eq!(h.changes(&id), before);
    // And a different history altogether.
    h.restore(&newer);
    seed(pair.vault_b, "c.md", b"something else\n");
    round(&mut pair.b);
    assert_went_back(try_round(&mut pair.a));
}

#[test]
fn a_rollback_right_after_the_press_is_noticed() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let old = h.backup();
    seed(pair.vault_a, "a.md", b"one\n");
    round(&mut pair.a);
    let middle = h.backup();
    seed(pair.vault_a, "a.md", b"two\n");
    round(&mut pair.a);
    h.restore(&middle);
    assert_went_back(try_round(&mut pair.a));
    merge(&mut pair.a);
    h.restore(&old);
    assert_went_back(try_round(&mut pair.a));
}

#[test]
fn a_server_restored_again_to_a_newer_backup_is_merged_too() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let older = h.backup();
    seed(pair.vault_a, "a.md", b"in the newer backup\n");
    round(&mut pair.a);
    round(&mut pair.a);
    let newer = h.backup();
    h.restore(&older);
    press(&mut pair.a);
    seed(pair.vault_a, "d.md", b"after the first restore\n");
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&newer);
    press(&mut pair.a);
    round(&mut pair.b);
    let expected = pairs(&[
        ("a.md", "in the newer backup\n"),
        ("b.md", "the note b.md\n"),
        ("c.md", "the note c.md\n"),
        ("d.md", "after the first restore\n"),
    ]);
    assert_eq!(library(pair.vault_a), expected);
    assert_eq!(library(pair.vault_b), expected);
}

/// The check rides on the request an idle round already makes.
#[test]
fn an_idle_round_is_still_one_request() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    round(&mut pair.a);
    round(&mut pair.a);
    for _ in 0..3 {
        let before = h.requests();
        let report = round(&mut pair.a);
        assert_eq!(h.requests() - before, 1);
        assert_eq!(report.pulled, 0, "the row checked is not news");
    }
}

#[test]
fn comments_and_library_files_follow_the_same_rules() {
    const LOG: &str = ".delu/annotations/n1.jsonl";
    const META: &str = ".delu/library/meta/n1.json";
    const PICTURE: &str = ".assets/p.png";
    const KEPT: &str = "{\"event_id\":\"a\",\"type\":\"created\",\"at\":1}\n";
    const MINE: &str = "{\"event_id\":\"b\",\"type\":\"replied\",\"at\":2}\n";
    const THEIRS: &str = "{\"event_id\":\"c\",\"type\":\"edited\",\"at\":3}\n";
    let h = Harness::new();
    let mut stores = Stores::new();
    seed(&stores.vault_a, LOG, KEPT.as_bytes());
    seed(&stores.vault_a, META, b"{\"v\":1}");
    seed(&stores.vault_a, PICTURE, b"picture");
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, LOG, format!("{KEPT}{MINE}").as_bytes());
    seed(pair.vault_a, META, b"{\"v\":2}");
    gone(pair.vault_a, PICTURE);
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&backup);
    seed(pair.vault_b, LOG, format!("{KEPT}{THEIRS}").as_bytes());
    round(&mut pair.b);
    press(&mut pair.a);
    round(&mut pair.b);
    for vault in [pair.vault_a, pair.vault_b] {
        let log = read_text(vault, LOG);
        for line in [KEPT, MINE, THEIRS] {
            assert!(log.contains(line.trim()), "{log}");
        }
        assert_eq!(read_text(vault, META), "{\"v\":2}", "newer, not doubled");
        assert_eq!(read_text(vault, PICTURE), "picture", "not deleted");
        assert!(!has_conflict_copy(vault), "{:?}", files_in(vault));
    }
}

/// The restored server lets a removed device in again; the device that
/// removed it can name it and remove it before sending anything.
#[test]
fn a_removed_device_is_named_before_anything_is_sent() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let pair = synced_pair(&h, &mut stores, &FILES);
    let vault = vault_id(&pair.a);
    let phone = delu_crypt::device_fingerprint_text(&pair.b.session().identity.ed_pub());
    drop(pair);
    let backup = h.backup();
    let mut rng = LcgRandom::new(77);
    let mut client = h.client(&stores.secrets_a, &mut rng, "Laptop");
    let mut session = futures::executor::block_on(client.load_session(vault))
        .expect("load")
        .expect("enrolled");
    let path = format!("/v1/vaults/{vault}/devices/{phone}");
    signed_delete(&h, &session.identity, &path);
    futures::executor::block_on(client.remove_from_roster(&mut session, &phone)).expect("roster");
    let mut rng_engine = LcgRandom::new(78);
    let mut a = engine(
        &h,
        &stores.secrets_a,
        &stores.vault_a,
        &stores.state_a,
        &mut rng_engine,
        RecordingHistory::default(),
        "Laptop",
        session,
    );
    seed(&stores.vault_a, "a.md", b"not for the phone\n");
    round(&mut a);
    let returned = futures::executor::block_on(a.returned_devices()).expect("listed");
    assert!(returned.is_empty(), "removed and gone: {returned:?}");
    h.restore(&backup);
    let before = h.changes(&vault);
    assert_went_back(try_round(&mut a));
    let returned = futures::executor::block_on(a.returned_devices()).expect("listed");
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0].fingerprint, phone);
    assert_eq!(h.changes(&vault), before, "nothing was sent to it");
    let identity = a.session().identity.cloned();
    signed_delete(&h, &identity, &path);
    let left = futures::executor::block_on(a.returned_devices()).expect("listed");
    assert_eq!(left.len(), 0, "{left:?}");
}

fn signed_delete(h: &Harness, identity: &DeviceIdentity, path: &str) {
    let now = h.clock.now_ms();
    // A fresh nonce per call: the server refuses a replayed one.
    let mut nonce = [0u8; 16];
    nonce[..8].copy_from_slice(&(h.requests() as u64 + 1).to_le_bytes());
    let fp = delu_crypt::device_fingerprint_text(&identity.ed_pub());
    let canonical = canonical_request("DELETE", ORIGIN, path, b"", now, &nonce, &fp).unwrap();
    let signature = sign_request(&identity.signing, &canonical);
    let request = HttpRequest::new(HttpMethod::Delete, format!("{ORIGIN}{path}"))
        .header("X-Delu-Device", fp)
        .header("X-Delu-Timestamp", now.to_string())
        .header("X-Delu-Nonce", nonce_text(&nonce))
        .header("X-Delu-Signature", b64(&signature));
    let response = futures::executor::block_on(h.http.send(request)).expect("send");
    assert!(response.is_success(), "delete status {}", response.status);
}

#[test]
fn a_full_server_keeps_the_edit_on_the_device_until_there_is_room() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    h.set_full(true);
    seed(pair.vault_a, "a.md", b"written while full\n");
    for _ in 0..2 {
        let refused = try_round(&mut pair.a).expect_err("no room");
        assert!(
            matches!(
                &refused,
                EngineError::Client(delu_sync::client::ClientError::Rejected { code, .. })
                    if code == "storage_full"
            ),
            "{refused:?}"
        );
        assert_eq!(read_text(pair.vault_a, "a.md"), "written while full\n");
    }
    h.set_full(false);
    round(&mut pair.a);
    round(&mut pair.b);
    assert_eq!(read_text(pair.vault_b, "a.md"), "written while full\n");
}

/// A delete sends a manifest only. Once sealed it is resent at the start of a
/// round, and a full server must not read as a round that worked.
#[test]
fn a_full_server_is_still_reported_while_a_change_waits_to_be_resent() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    h.set_full(true);
    remove(pair.vault_a, "c.md");
    try_round(&mut pair.a).expect_err("no room");
    let again = round(&mut pair.a);
    assert!(again.pending_push);
    assert_eq!(again.refusal.map(|r| r.status), Some(507));
    h.set_full(false);
    assert!(!round(&mut pair.a).pending_push);
    round(&mut pair.b);
    assert!(read(pair.vault_b, "c.md").is_none(), "the delete arrives");
}

/// Such a device is told apart from a removed one: the restored server has
/// never heard of it.
#[test]
fn a_device_added_after_the_backup_is_unknown_to_the_restored_server() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let state_b = MemorySyncStateStore::new();
    let vault_b = MemoryVault::new();
    let (mut rng_a, mut rng_b) = (LcgRandom::new(11), LcgRandom::new(22));
    let mut client = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client);
    let backup = h.backup();
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut b = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut b);
    h.restore(&backup);
    let refused = try_round(&mut b).expect_err("not enrolled there");
    assert!(
        matches!(
            &refused,
            EngineError::Client(delu_sync::client::ClientError::Rejected { status: 401, code, .. })
                if code == "bad_signature"
        ),
        "{refused:?}"
    );
}

/// Writes and requests left before the process is taken to have died.
#[derive(Clone)]
struct Fuse(Arc<Mutex<usize>>);

impl Fuse {
    fn burn(&self) -> Result<(), PortError> {
        let mut left = self.0.lock().unwrap();
        *left = left
            .checked_sub(1)
            .ok_or_else(|| PortError::Io("killed".into()))?;
        Ok(())
    }

    fn blew(&self) -> bool {
        *self.0.lock().unwrap() == 0
    }
}

struct Fused<'a, T> {
    inner: &'a T,
    fuse: Fuse,
}

impl HttpClient for Fused<'_, FakeHttp> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.send(request),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
}

impl SyncStateStore for Fused<'_, MemorySyncStateStore> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.inner.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.put(key, bytes),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.delete(key),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
}

impl Vault for Fused<'_, MemoryVault> {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.inner.read(path)
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.write(path, bytes),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.append(path, bytes),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.remove(path),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.rename(from, to),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        match self.fuse.burn() {
            Ok(()) => self.inner.write_if_unchanged(path, expected_hash, bytes),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }
}

/// The press and its round, with the device dying after `steps` writes and
/// requests, then starting again. Returns whether it died and what the
/// server holds at the end.
fn killed_after(steps: usize) -> (bool, usize) {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    restored_under_the_laptop(&h, &mut pair);
    seed(pair.vault_b, "b.md", b"phone, after the restore\n");
    round(&mut pair.b);
    let vault = vault_id(&pair.a);
    assert_went_back(try_round(&mut pair.a));
    drop(pair);
    let load = |rng: &mut LcgRandom| {
        let mut client = h.client(&stores.secrets_a, rng, "Laptop");
        futures::executor::block_on(client.load_session(vault))
            .expect("load")
            .expect("enrolled")
    };
    let config = || ClientConfig {
        server_origin: ORIGIN.into(),
        device_name: "Laptop".into(),
        creation_secret: None,
    };
    let fuse = Fuse(Arc::new(Mutex::new(steps)));
    let http = Fused {
        inner: &h.http,
        fuse: fuse.clone(),
    };
    let state = Fused {
        inner: &stores.state_a,
        fuse: fuse.clone(),
    };
    let folder = Fused {
        inner: &stores.vault_a,
        fuse: fuse.clone(),
    };
    let mut rng = LcgRandom::new(501);
    let session = load(&mut rng);
    let mut dying = SyncEngine::new(
        &http,
        &stores.secrets_a,
        &folder,
        &state,
        &h.clock,
        &mut rng,
        RecordingHistory::default(),
        config(),
        session,
        false,
    );
    let outcome = futures::executor::block_on(async {
        dying.merge_with_server().await?;
        dying.sync_round().await.map(drop)
    });
    let died = outcome.is_err() || fuse.blew();
    drop(dying);
    h.wait_a_minute();
    let mut rng = LcgRandom::new(502);
    let session = load(&mut rng);
    let mut a = engine(
        &h,
        &stores.secrets_a,
        &stores.vault_a,
        &stores.state_a,
        &mut rng,
        RecordingHistory::default(),
        "Laptop",
        session,
    );
    // As the person would: the message again means the button again.
    match try_round(&mut a) {
        Err(EngineError::Rollback) => {
            merge(&mut a);
            round(&mut a);
        }
        other => other.expect("round after the restart"),
    }
    let mut rng = LcgRandom::new(503);
    let mut client = h.client(&stores.secrets_b, &mut rng, "Phone");
    let session = futures::executor::block_on(client.load_session(vault))
        .expect("load")
        .expect("enrolled");
    let mut b = engine(
        &h,
        &stores.secrets_b,
        &stores.vault_b,
        &stores.state_b,
        &mut rng,
        RecordingHistory::default(),
        "Phone",
        session,
    );
    round(&mut b);
    round(&mut a);
    for folder in [&stores.vault_a, &stores.vault_b] {
        assert_eq!(
            library(folder),
            pairs(&AFTER_THE_PRESS),
            "killed after {steps}"
        );
    }
    (died, h.changes(&vault))
}

#[test]
fn killed_at_every_step_of_the_press_it_ends_the_same() {
    let (died, uninterrupted) = killed_after(10_000);
    assert!(!died);
    let mut steps = 0;
    loop {
        let (died, stored) = killed_after(steps);
        assert_eq!(stored, uninterrupted, "sent twice, killed after {steps}");
        if !died {
            break;
        }
        steps += 1;
    }
    assert!(steps > 20, "only {steps} steps were cut");
}

/// A device updated to this build has a saved state but no last row yet. It
/// must still notice, even with nothing new on the server.
#[test]
fn a_device_with_no_saved_row_yet_still_notices() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    seed(pair.vault_a, "a.md", b"laptop, after the backup\n");
    round(&mut pair.a);
    round(&mut pair.a);
    let id = vault_id(&pair.a);
    drop(pair);
    futures::executor::block_on(stores.state_a.delete(&format!("journal/{id}/seen")))
        .expect("forget the row");
    h.restore(&backup);
    let mut rng = LcgRandom::new(91);
    let mut client = h.client(&stores.secrets_a, &mut rng, "Laptop");
    let session = futures::executor::block_on(client.load_session(id))
        .expect("load")
        .expect("enrolled");
    let mut a = engine(
        &h,
        &stores.secrets_a,
        &stores.vault_a,
        &stores.state_a,
        &mut rng,
        RecordingHistory::default(),
        "Laptop",
        session,
    );
    let before = h.changes(&id);
    seed(&stores.vault_a, "c.md", b"laptop, after the restore\n");
    assert_went_back(try_round(&mut a));
    assert_eq!(h.changes(&id), before, "nothing reached the server");
}

/// The one extra look for such a device happens once.
#[test]
fn a_device_with_no_saved_row_checks_once() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    round(&mut pair.a);
    let id = vault_id(&pair.a);
    drop(pair);
    futures::executor::block_on(stores.state_a.delete(&format!("journal/{id}/seen")))
        .expect("forget the row");
    let mut rng = LcgRandom::new(92);
    let mut client = h.client(&stores.secrets_a, &mut rng, "Laptop");
    let session = futures::executor::block_on(client.load_session(id))
        .expect("load")
        .expect("enrolled");
    let mut a = engine(
        &h,
        &stores.secrets_a,
        &stores.vault_a,
        &stores.state_a,
        &mut rng,
        RecordingHistory::default(),
        "Laptop",
        session,
    );
    round(&mut a);
    let before = h.requests();
    round(&mut a);
    assert_eq!(h.requests() - before, 1);
}

/// "Add this device again": joining a second time, with the old state still
/// on the device, ends synced. It must not stop on the same restore again.
#[test]
fn adding_a_device_again_ends_synced() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let (mut rng_a, mut rng_b) = (LcgRandom::new(11), LcgRandom::new(22));
    seed(&vault_a, "a.md", b"the note a.md\n");
    let mut client = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client);
    let vault = created.session.vault_id;
    // The backup knows the laptop's first round, not the phone.
    {
        let session = load(&h, &secrets_a, vault);
        let mut a = engine(
            &h,
            &secrets_a,
            &vault_a,
            &state_a,
            &mut rng_a,
            RecordingHistory::default(),
            "Laptop",
            session,
        );
        round(&mut a);
    }
    let backup = h.backup();
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    {
        let mut b = engine(
            &h,
            &secrets_b,
            &vault_b,
            &state_b,
            &mut rng_b,
            RecordingHistory::default(),
            "Phone",
            session_b,
        );
        round(&mut b);
        seed(&vault_b, "p.md", b"written on the phone\n");
        round(&mut b);
    }
    h.restore(&backup);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut b = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    // The screen before the first round counts the shared notes.
    let preview = futures::executor::block_on(b.join_preview()).expect("preview");
    assert_eq!((preview.same, preview.differ), (1, 0));
    round(&mut b);
    let mut a = engine(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        load(&h, &secrets_a, vault),
    );
    round(&mut a);
    assert_eq!(read_text(&vault_a, "p.md"), "written on the phone\n");
}

fn load(h: &Harness, secrets: &MemorySecretStore, vault: VaultId) -> VaultSession {
    let mut rng = LcgRandom::new(93);
    let mut client = h.client(secrets, &mut rng, "Laptop");
    futures::executor::block_on(client.load_session(vault))
        .expect("load")
        .expect("enrolled")
}

/// Renames, moves, deletes, edits and attachments on both sides of a
/// restore: every text written is still somewhere on both devices.
#[test]
fn renames_deletes_and_attachments_lose_nothing() {
    let h = Harness::new();
    let mut stores = Stores::new();
    for (path, text) in [
        (".assets/pic.png", "picture one"),
        ("moved/keep.md", "keep me\n"),
    ] {
        seed(&stores.vault_a, path, text.as_bytes());
    }
    let mut pair = synced_pair(&h, &mut stores, &FILES);
    let backup = h.backup();
    // Laptop, after the backup: a rename, a delete, an edit, a new picture.
    seed(pair.vault_a, "renamed.md", b"the note a.md\n");
    gone(pair.vault_a, "a.md");
    gone(pair.vault_a, "b.md");
    seed(pair.vault_a, "c.md", b"laptop edit of c\n");
    seed(pair.vault_a, ".assets/pic.png", b"picture two");
    seed(pair.vault_a, "folder/keep.md", b"keep me\n");
    gone(pair.vault_a, "moved/keep.md");
    round(&mut pair.a);
    round(&mut pair.a);
    h.restore(&backup);
    // Phone, after the restore: edits what the laptop renamed and deleted,
    // deletes what the laptop edited, changes the same picture.
    seed(pair.vault_b, "a.md", b"phone edit of a\n");
    seed(pair.vault_b, "b.md", b"phone edit of b\n");
    gone(pair.vault_b, "c.md");
    seed(pair.vault_b, ".assets/pic.png", b"picture three");
    round(&mut pair.b);
    press(&mut pair.a);
    for _ in 0..2 {
        round(&mut pair.b);
        round(&mut pair.a);
    }
    for vault in [pair.vault_a, pair.vault_b] {
        let all: String = library(vault).into_iter().map(|(_, text)| text).collect();
        for text in [
            "the note a.md",
            "phone edit of a",
            "phone edit of b",
            "laptop edit of c",
            "picture two",
            "picture three",
            "keep me",
        ] {
            assert!(all.contains(text), "lost {text:?}: {:?}", library(vault));
        }
    }
    assert_eq!(library(pair.vault_a), library(pair.vault_b));
}

/// Any refused resend is reported with what the server said, not only a full one.
#[test]
fn a_refused_resend_says_what_the_server_answered() {
    for (status, code) in [(429, "rate_limited"), (500, "internal_error")] {
        let h = Harness::new();
        let mut stores = Stores::new();
        let mut pair = synced_pair(&h, &mut stores, &FILES);
        h.refuse_manifests(Some((status, code)));
        remove(pair.vault_a, "c.md");
        try_round(&mut pair.a).expect_err("refused");
        let again = round(&mut pair.a);
        assert!(again.pending_push);
        assert_eq!(again.refusal.map(|r| r.status), Some(status));
    }
}
