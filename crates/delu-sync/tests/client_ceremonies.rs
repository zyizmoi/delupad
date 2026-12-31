//! Client ceremony harness (§7.2 acceptance, slice 3): two simulated
//! devices run the real `delu-sync` client ceremonies over ports against
//! the slice-2 in-memory server behind a fake `HttpClient`. No sockets.

use std::sync::{Arc, Mutex};

use delu_crypt::{
    Kind, RecoveryKey, VaultId, canonical_request, generate_manual_code, nonce_text, open,
    sign_request,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore,
    MemorySyncStateStore, MemoryVault, PortFuture, RandomSource, SecretStore, SequenceRandomSource,
    Vault, VaultPath,
};
use delu_sync::client::{
    Client, ClientConfig, ClientError, DeviceIdentity, InviteEnd, ManualApprover,
    ManualJoinProgress, VaultSession,
};
use delu_sync::engine::{NoopHistory, SyncEngine};
use delu_sync::manifest::SnapshotManifest;
use delu_sync::qr::PairingInvite;
use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store, handle};
use futures::executor::block_on;

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

struct FakeClock {
    now: Arc<Mutex<i64>>,
}

fn b64(bytes: &[u8]) -> String {
    delu_crypt::b64_encode(bytes)
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.now.lock().unwrap()
    }
}

/// Xorshift RNG for engine rounds (the ceremony `SequenceRandomSource`
/// repeats blob ids over 100+ rounds).
struct XorShift(u64);

impl XorShift {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
}

impl RandomSource for XorShift {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), delu_ports::PortError> {
        for slot in dest.iter_mut() {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            *slot = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8;
        }
        Ok(())
    }
}

struct FakeServer {
    store: MemoryStore,
    config: ServerConfig,
    now: Arc<Mutex<i64>>,
    rng: SequenceRandomSource,
    /// No upload arrives.
    drop_puts: bool,
}

struct FakeHttp {
    server: Arc<Mutex<FakeServer>>,
}

impl HttpClient for FakeHttp {
    fn send(
        &self,
        request: HttpRequest,
    ) -> PortFuture<'_, Result<HttpResponse, delu_ports::PortError>> {
        let server = self.server.clone();
        Box::pin(async move {
            let path = request
                .url
                .strip_prefix(ORIGIN)
                .unwrap_or(&request.url)
                .to_string();
            let method = match request.method {
                HttpMethod::Get => "GET",
                HttpMethod::Post => "POST",
                HttpMethod::Put => "PUT",
                HttpMethod::Delete => "DELETE",
                _ => "PATCH",
            }
            .to_string();
            let mut guard = server.lock().unwrap();
            let FakeServer {
                store,
                config,
                now,
                rng,
                drop_puts,
            } = &mut *guard;
            if *drop_puts && method == "PUT" {
                return Ok(HttpResponse {
                    status: 503,
                    headers: vec![],
                    body: vec![],
                });
            }
            let now = *now.lock().unwrap();
            let response = handle(
                store,
                config,
                delu_sync_server::Request {
                    method,
                    path,
                    headers: request.headers,
                    body: request.body,
                },
                now,
                rng,
            );
            Ok(HttpResponse {
                status: response.status,
                headers: response.headers,
                body: response.body,
            })
        })
    }
}

struct Harness {
    server: Arc<Mutex<FakeServer>>,
    http: FakeHttp,
    clock: FakeClock,
}

impl Harness {
    fn new() -> Self {
        let now = Arc::new(Mutex::new(NOW));
        let server = Arc::new(Mutex::new(FakeServer {
            store: MemoryStore::new(),
            drop_puts: false,
            config: ServerConfig {
                origin: ORIGIN.into(),
                creation_gate: CreationGate::Open,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            },
            now: now.clone(),
            rng: SequenceRandomSource::new((0u8..=255).cycle().take(8192).collect()),
        }));
        Self {
            http: FakeHttp {
                server: server.clone(),
            },
            server,
            clock: FakeClock { now },
        }
    }

    fn client<'a>(
        &'a self,
        secrets: &'a MemorySecretStore,
        rng: &'a mut SequenceRandomSource,
        device_name: &str,
    ) -> Client<'a, SequenceRandomSource> {
        Client::try_new(
            &self.http,
            secrets,
            &self.clock,
            ClientConfig {
                server_origin: ORIGIN.into(),
                device_name: device_name.into(),
                creation_secret: None,
            },
            rng,
        )
        .expect("valid test origin")
    }

    fn stored_blob(&self, vault_id: &VaultId, blob: &delu_crypt::BlobId) -> Vec<u8> {
        self.server
            .lock()
            .unwrap()
            .store
            .get_blob(vault_id, blob)
            .expect("blob stored")
    }

    fn device_count(&self, vault_id: &VaultId) -> usize {
        self.server.lock().unwrap().store.devices(vault_id).len()
    }
}

/// prepare + commit, returning the prepared vault (session head pinned).
fn create_sync(a: &mut Client<'_, SequenceRandomSource>) -> delu_sync::client::PreparedVault {
    let mut prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    futures::executor::block_on(a.commit_create(&mut prepared)).expect("commit");
    prepared
}

fn setup() -> (
    Harness,
    MemorySecretStore,
    MemorySecretStore,
    SequenceRandomSource,
    SequenceRandomSource,
) {
    (
        Harness::new(),
        MemorySecretStore::new(),
        MemorySecretStore::new(),
        SequenceRandomSource::new((0u8..=255).cycle().take(4096).collect()),
        SequenceRandomSource::new((0..255u8).rev().cycle().take(4096).collect()),
    )
}

#[test]
#[allow(clippy::too_many_lines)]
fn qr_pair_converges() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut a);
    // Committing again (lost response) resumes instead of failing (I2).
    assert_eq!(
        futures::executor::block_on(a.commit_create(&mut created)).expect("resume commit"),
        created.snapshot_blob_id
    );
    let vault_id = created.session.vault_id;
    let made_at = *h.clock.now.lock().unwrap();
    *h.clock.now.lock().unwrap() += 60_000;

    let invite =
        futures::executor::block_on(a.open_pairing(&created.session)).expect("open pairing");
    let qr = invite.encode();
    assert!(qr.starts_with("delu-sync://pair?v=1&u="));
    let decoded = PairingInvite::decode(&qr).expect("decode qr");
    assert_eq!(decoded, invite);

    let identity_b = DeviceIdentity::generate(&mut rng_b).expect("identity b");
    let mut b = h.client(&secrets_b, &mut rng_b, "Phone");
    let progress =
        futures::executor::block_on(b.join_pairing(&decoded, &identity_b, "Phone")).expect("join");
    let join_payload = futures::executor::block_on(a.poll_pairing_join(&created.session, &decoded))
        .expect("poll join");
    assert_eq!(join_payload.device_name, "Phone");
    assert_eq!(join_payload.ed_public, identity_b.ed_pub());
    let head = created.session.head_manifest_id.expect("creator head");
    futures::executor::block_on(a.approve_pairing(
        &mut created.session,
        &decoded,
        &join_payload,
        head,
    ))
    .expect("approve");
    let session_b =
        futures::executor::block_on(b.collect_pairing(&progress, &identity_b)).expect("collect");
    assert_eq!(
        session_b.vault_key.as_bytes(),
        created.session.vault_key.as_bytes()
    );
    assert_eq!(session_b.head_manifest_id, Some(head));
    assert_eq!(h.device_count(&vault_id), 2);

    // RC8: no ceremony publishes a snapshot after creation; the engine
    // owns them. Verified rosters (I4: from wraps, never the server
    // device list): B knows only itself; approve_pairing appended
    // Phone to A's session roster.
    assert_eq!(session_b.roster.len(), 1);
    assert!(session_b.roster.iter().any(|r| r.name == "Phone"));
    assert_eq!(created.session.roster.len(), 2);
    assert!(created.session.roster.iter().any(|r| r.name == "Phone"));
    assert!(created.session.roster.iter().any(|r| r.name == "Laptop"));
    // Each device's entry says when it was added.
    let joined_at = *h.clock.now.lock().unwrap();
    let added = |roster: &[delu_sync::manifest::RosterEntry]| {
        let mut added: Vec<(String, Option<u64>)> = roster
            .iter()
            .map(|r| (r.name.clone(), r.added_ms()))
            .collect();
        added.sort();
        added
    };
    let both = [
        ("Laptop".to_owned(), u64::try_from(made_at).ok()),
        ("Phone".to_owned(), u64::try_from(joined_at).ok()),
    ];
    assert_eq!(added(&created.session.roster), both);
    let vault_key = created.session.vault_key.as_bytes().to_vec();
    let key32: &[u8; 32] = vault_key.as_slice().try_into().unwrap();
    let vault_a = MemoryVault::new();
    let state_a = MemorySyncStateStore::new();
    let mut eng_rng_a = XorShift::new(0x00A1_1CE5);
    let mut ea = SyncEngine::new(
        &h.http,
        &secrets_a,
        &vault_a,
        &state_a,
        &h.clock,
        &mut eng_rng_a,
        NoopHistory,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        },
        created.session,
        false,
    );
    // Deltas until the engine snapshot trigger, then a few more rounds.
    let mut snapshot_roster = None;
    for i in 0..110 {
        *h.clock.now.lock().unwrap() += 5_000;
        futures::executor::block_on(vault_a.write(
            &VaultPath::new("note.md").unwrap(),
            format!("edit {i}\n").as_bytes(),
        ))
        .unwrap();
        let report = futures::executor::block_on(ea.sync_round()).expect("engine round");
        if let Some(blob) = report.published
            && snapshot_roster.is_none()
        {
            let bytes = h.stored_blob(&vault_id, &blob);
            let signed = delu_crypt::verify_change(&bytes, vault_id, blob).expect("signed");
            if let Ok(opened) = open(
                key32,
                Kind::SnapshotManifest,
                vault_id,
                blob,
                signed.envelope,
            ) {
                let manifest = SnapshotManifest::decode(&opened.plaintext).expect("snapshot");
                assert!(
                    manifest.files.contains_key("note.md"),
                    "engine snapshot carries the full folded map"
                );
                snapshot_roster = Some(manifest.roster);
            }
        }
    }
    let roster = snapshot_roster.expect("engine published a snapshot");
    assert_eq!(roster.len(), 2, "roster={roster:?}");
    assert!(roster.iter().any(|r| r.name == "Phone"));
    assert!(roster.iter().any(|r| r.name == "Laptop"));
    // Publishing its own entry again did not lose when the laptop was added.
    assert_eq!(added(&roster), both);
    // B's first engine round pulls the full map and publishes nothing:
    // no partial snapshot can delete note.md.
    let vault_b = MemoryVault::new();
    let state_b = MemorySyncStateStore::new();
    let mut eng_rng_b = XorShift::new(0xB0B5);
    let mut eb = SyncEngine::new(
        &h.http,
        &secrets_b,
        &vault_b,
        &state_b,
        &h.clock,
        &mut eng_rng_b,
        NoopHistory,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Phone".into(),
            creation_secret: None,
        },
        session_b,
        false,
    );
    let report_b = futures::executor::block_on(eb.sync_round()).expect("b engine round");
    assert!(
        report_b.published.is_none(),
        "B publishes no partial snapshot: {report_b:?}"
    );
    assert_eq!(
        futures::executor::block_on(vault_b.read(&VaultPath::new("note.md").unwrap())).unwrap(),
        b"edit 109\n".to_vec()
    );

    // B's persisted session reloads with the same vault key (self-wrap).
    let mut b2 = h.client(&secrets_b, &mut rng_b, "Phone");
    let loaded = futures::executor::block_on(b2.load_session(vault_id))
        .expect("load")
        .expect("stored session");
    assert_eq!(loaded.vault_key.as_bytes(), key32.as_slice());
    assert_eq!(
        loaded.head_manifest_id,
        Some(head),
        "joiner anchor persisted at enrolment (RC8)"
    );
    // The joiner reads the names and times from its saved state.
    let listed = futures::executor::block_on(delu_sync::engine::listed_devices(&state_b, vault_id))
        .expect("listed");
    assert_eq!(added(&listed), both);
}

#[test]
fn recover_from_empty_converges_and_wrong_key_fails() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut a);
    let vault_id = created.session.vault_id;
    let shown = created.recovery_key.to_string();

    let mut c = h.client(&secrets_b, &mut rng_b, "Recovered");
    let wrong = RecoveryKey::from_bytes([8; 16]);
    let err = futures::executor::block_on(c.recover(vault_id, &wrong, &[])).expect_err("wrong key");
    assert!(matches!(
        err,
        delu_sync::client::ClientError::Crypto(delu_crypt::Error::Authentication)
    ));
    assert_eq!(
        h.device_count(&vault_id),
        1,
        "wrong recovery key enrols nobody"
    );

    let parsed = RecoveryKey::parse(&shown).expect("parse shown key");
    let session = futures::executor::block_on(c.recover(vault_id, &parsed, &[])).expect("recover");
    assert_eq!(
        session.vault_key.as_bytes(),
        created.session.vault_key.as_bytes()
    );
    // Keeping none, it leaves this device alone.
    assert_eq!(h.device_count(&vault_id), 1);
    // A retry after a lost enrolment reply (the identity is saved, the keys
    // are not) still finishes (I3).
    let stored = format!("delu-sync/{vault_id}/device");
    let entry = futures::executor::block_on(secrets_b.get(&stored))
        .expect("reads")
        .expect("an entry");
    let entry: serde_json::Value = serde_json::from_str(entry.expose()).expect("JSON");
    let identity = entry["identity"].as_str().expect("an identity");
    futures::executor::block_on(secrets_b.set(
        &format!("delu-sync/{vault_id}/recovering"),
        delu_ports::SecretValue::new(identity),
    ))
    .expect("kept beside");
    futures::executor::block_on(secrets_b.delete(&stored)).expect("forget the keys");
    *h.clock.now.lock().unwrap() += 1000;
    let session2 =
        futures::executor::block_on(c.recover(vault_id, &parsed, &[])).expect("recover retry");
    assert_eq!(
        session2.vault_key.as_bytes(),
        created.session.vault_key.as_bytes()
    );
    assert_eq!(h.device_count(&vault_id), 1);
    // A device that was enrolled comes back with new keys: once removed,
    // its old ones stay out for good.
    *h.clock.now.lock().unwrap() += 1000;
    let session3 =
        futures::executor::block_on(c.recover(vault_id, &parsed, &[])).expect("recover again");
    assert_ne!(session3.identity.ed_pub(), session2.identity.ed_pub());
    assert_eq!(h.device_count(&vault_id), 1);
    // Its saved list is this device alone, added now.
    let saved = futures::executor::block_on(c.load_session(vault_id))
        .expect("load")
        .expect("saved");
    let now = u64::try_from(*h.clock.now.lock().unwrap()).ok();
    assert_eq!(
        saved
            .roster
            .iter()
            .map(delu_sync::manifest::RosterEntry::added_ms)
            .collect::<Vec<_>>(),
        [now]
    );
}

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The key alone deletes, and only the key takes it back.
#[test]
fn a_key_delete_needs_no_device_and_no_device_cancels_it() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut a);
    let vault_id = created.session.vault_id;
    let identity = &created.session.identity;
    let mut c = h.client(&secrets_b, &mut rng_b, "Elsewhere");

    let wrong = RecoveryKey::from_bytes([8; 16]);
    let err = block_on(c.delete_with_recovery_key(vault_id, &wrong)).expect_err("wrong key");
    assert!(matches!(
        err,
        ClientError::Crypto(delu_crypt::Error::Authentication)
    ));
    let asked = *h.clock.now.lock().unwrap();
    let purge =
        block_on(c.delete_with_recovery_key(vault_id, &created.recovery_key)).expect("deletes");
    assert_eq!(purge, asked + WEEK_MS);

    // Each added device is told the date, and that only the key cancels.
    let err = block_on(a.list_devices(identity, vault_id)).expect_err("being deleted");
    let ClientError::Deleting(deleting) = err else {
        panic!("{err:?}");
    };
    assert_eq!((deleting.purge_after_ms, deleting.by_key), (purge, true));
    let err = block_on(a.cancel_delete(identity, vault_id)).expect_err("the key's");
    assert!(
        matches!(&err, ClientError::Rejected { code, .. } if code == "key_delete"),
        "{err:?}"
    );

    // Looking changes nothing; Recover takes the delete back.
    let found = block_on(c.look(vault_id, &created.recovery_key)).expect("looks");
    assert_eq!(found.deleting, Some(deleting));
    let devices = found.devices.expect("listed");
    assert_eq!(devices.len(), 1);
    assert_eq!(h.device_count(&vault_id), 1);
    // A challenge is the server's time signed, and each is used once.
    *h.clock.now.lock().unwrap() += 1;
    let stays: Vec<_> = devices.into_iter().filter_map(|d| d.entry).collect();
    assert_eq!(stays.len(), 1);
    assert_eq!(stays[0].fingerprint, identity_text(identity));
    block_on(c.recover(vault_id, &created.recovery_key, &stays)).expect("recovers");
    assert_eq!(h.device_count(&vault_id), 2);
    block_on(a.list_devices(identity, vault_id)).expect("open again");
}

#[test]
fn an_ordinary_delete_says_when_and_any_added_device_cancels_it() {
    let (h, secrets_a, _, mut rng_a, _) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut a);
    let (vault_id, identity) = (created.session.vault_id, &created.session.identity);
    let asked = *h.clock.now.lock().unwrap();
    let purge = block_on(a.delete_vault(identity, vault_id)).expect("deletes");
    assert_eq!(purge, asked + WEEK_MS);
    let err = block_on(a.list_devices(identity, vault_id)).expect_err("being deleted");
    let ClientError::Deleting(deleting) = err else {
        panic!("{err:?}");
    };
    assert_eq!(
        (deleting.purge_after_ms, deleting.by_key),
        (asked + WEEK_MS, false)
    );
    block_on(a.cancel_delete(identity, vault_id)).expect("cancels");
}

#[test]
fn start_over_with_the_key_makes_the_new_copy_first() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let old = create_sync(&mut a);
    let old_id = old.session.vault_id;
    let mut b = h.client(&secrets_b, &mut rng_b, "Laptop");
    let mut prepared = block_on(b.prepare_vault()).expect("prepare");
    let new_id = prepared.session.vault_id;

    // A wrong key is found out before anything is made.
    let wrong = RecoveryKey::from_bytes([8; 16]);
    block_on(b.start_over_with_key(&mut prepared, old_id, &wrong)).expect_err("wrong key");
    assert!(h.server.lock().unwrap().store.vault(&new_id).is_none());

    // A server that refuses the new copy leaves the old one as it was.
    h.server.lock().unwrap().config.creation_gate = CreationGate::Secret("not given".into());
    block_on(b.start_over_with_key(&mut prepared, old_id, &old.recovery_key)).expect_err("refused");
    block_on(a.list_devices(&old.session.identity, old_id)).expect("untouched");
    h.server.lock().unwrap().config.creation_gate = CreationGate::Open;

    let purge = block_on(b.start_over_with_key(&mut prepared, old_id, &old.recovery_key))
        .expect("starts over");
    assert_eq!(purge, *h.clock.now.lock().unwrap() + WEEK_MS);
    assert!(h.server.lock().unwrap().store.vault(&new_id).is_some());
    let err = block_on(a.list_devices(&old.session.identity, old_id)).expect_err("old");
    assert!(
        matches!(err, ClientError::Deleting(d) if d.by_key),
        "{err:?}"
    );
}

/// The key alone takes a delete back, signing no device out and adding none.
/// The date a delete would have is the server's.
#[test]
fn the_key_keeps_the_copy_and_signs_nobody_out() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut a);
    let vault_id = created.session.vault_id;
    let identity = &created.session.identity;
    let mut c = h.client(&secrets_b, &mut rng_b, "Elsewhere");

    let now = *h.clock.now.lock().unwrap();
    let would = block_on(c.recovery_delete_date(vault_id, &created.recovery_key)).expect("asks");
    assert_eq!(would, now + WEEK_MS);
    block_on(a.list_devices(identity, vault_id)).expect("asking deletes nothing");
    // A device is told the same date, by the server's clock.
    let told = block_on(a.delete_date(identity, vault_id)).expect("a date");
    assert_eq!(told, now + WEEK_MS);
    let purge =
        block_on(c.delete_with_recovery_key(vault_id, &created.recovery_key)).expect("deletes");
    let told = block_on(a.delete_date(identity, vault_id));
    assert!(
        matches!(&told, Err(delu_sync::client::ClientError::Deleting(d)) if d.purge_after_ms == purge),
        "{told:?}"
    );
    // A day on, the date is still the running delete's.
    *h.clock.now.lock().unwrap() += WEEK_MS / 7;
    let would = block_on(c.recovery_delete_date(vault_id, &created.recovery_key)).expect("asks");
    assert_eq!(would, purge);

    block_on(c.keep_with_recovery_key(vault_id, &created.recovery_key)).expect("keeps");
    assert_eq!(h.device_count(&vault_id), 1);
    block_on(a.list_devices(identity, vault_id)).expect("open again");
}

fn identity_text(identity: &DeviceIdentity) -> String {
    delu_crypt::device_fingerprint_text(&identity.ed_pub())
}

#[test]
fn manual_pairing_over_http_and_wrong_code_fails() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut a);
    let vault_id = created.session.vault_id;
    let head = created.session.head_manifest_id.expect("head");

    let invite =
        futures::executor::block_on(a.open_pairing(&created.session)).expect("open pairing");
    let mut code_rng = SequenceRandomSource::new(vec![7u8, 0, 0, 0]);
    let code = generate_manual_code(&mut code_rng).expect("code");
    assert_eq!(code, "00000007");
    let (hello, approver_state) = futures::executor::block_on(a.start_manual_approver(
        &created.session,
        invite.pairing_id,
        head,
        &code,
    ))
    .expect("start manual approver");
    assert_eq!(hello.head_manifest_id, head);
    let ctx = approver_state.ctx();

    let identity_b = DeviceIdentity::generate(&mut rng_b).expect("identity b");
    let mut b = h.client(&secrets_b, &mut rng_b, "Phone");
    // The joiner types the code with display spacing.
    let progress = futures::executor::block_on(b.join_manual(
        vault_id,
        invite.pairing_id,
        "0000 0007",
        &identity_b,
        "Phone",
    ))
    .expect("join manual");

    let msg_a = futures::executor::block_on(a.poll_manual_msg_a(&created.session, ctx))
        .expect("poll msg_a");
    let pake_b = approver_state.finish(&msg_a).expect("finish pake");
    let join_payload =
        futures::executor::block_on(a.poll_manual_join(&created.session, ctx, &pake_b))
            .expect("poll manual join");
    assert_eq!(join_payload.ed_public, identity_b.ed_pub());
    futures::executor::block_on(a.approve_manual(
        &mut created.session,
        ctx,
        &pake_b,
        &join_payload,
        head,
    ))
    .expect("approve manual");
    let session_b = futures::executor::block_on(b.collect_manual(&progress, &identity_b))
        .expect("collect manual");
    assert_eq!(
        session_b.vault_key.as_bytes(),
        created.session.vault_key.as_bytes()
    );

    // Wrong code: a second pairing where the joiner types a different code
    // derives a different PAKE key and the approver cannot open its join.
    let invite2 = futures::executor::block_on(a.open_pairing(&created.session)).expect("open 2");
    let (_hello2, approver2) = futures::executor::block_on(a.start_manual_approver(
        &created.session,
        invite2.pairing_id,
        head,
        &code,
    ))
    .expect("start approver 2");
    let ctx2 = approver2.ctx();
    let progress2 = futures::executor::block_on(b.join_manual(
        vault_id,
        invite2.pairing_id,
        "9999 9999",
        &identity_b,
        "Phone",
    ))
    .expect("wrong-code join still posts");
    let msg_a2 = futures::executor::block_on(a.poll_manual_msg_a(&created.session, ctx2))
        .expect("poll msg_a 2");
    let pake_b2 = approver2.finish(&msg_a2).expect("finish 2");
    assert!(
        futures::executor::block_on(a.poll_manual_join(&created.session, ctx2, &pake_b2)).is_err(),
        "approver must refuse a join sealed under the wrong code's key"
    );
    let _ = progress2;
}

/// A manual invite both sides have reached: the adding device's session and
/// its half of the digit exchange, and what the new device holds.
fn manual_invite<R: RandomSource + Send>(
    a: &mut Client<'_, R>,
    b: &mut Client<'_, R>,
    session: &VaultSession,
    identity_b: &DeviceIdentity,
    typed: &str,
) -> (ManualJoinProgress, ManualApprover) {
    let head = session.head_manifest_id.expect("head");
    let invite = block_on(a.open_pairing(session)).expect("open");
    let (_, approver) =
        block_on(a.start_manual_approver(session, invite.pairing_id, head, "00000007"))
            .expect("hello");
    let progress = block_on(b.join_manual(
        session.vault_id,
        invite.pairing_id,
        typed,
        identity_b,
        "Phone",
    ))
    .expect("join");
    (progress, approver)
}

/// Ending an invite from either side is told to the other, and no key follows.
#[test]
fn an_ended_invite_is_told_to_the_other_side_and_gives_no_key() {
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut a);
    let head = created.session.head_manifest_id.expect("head");
    let identity_b = DeviceIdentity::generate(&mut rng_b).expect("identity b");
    let mut b = h.client(&secrets_b, &mut rng_b, "Phone");
    let ended = |result: Result<VaultSession, ClientError>| match result {
        Err(ClientError::Ended(why)) => Some(why),
        _ => None,
    };

    // Wrong digits, then "They differ": the new device is told which.
    for (typed, why) in [
        ("99999999", InviteEnd::Digits),
        ("00000007", InviteEnd::Refused),
    ] {
        let (progress, approver) =
            manual_invite(&mut a, &mut b, &created.session, &identity_b, typed);
        let ctx = progress.ctx;
        let msg_a = block_on(a.poll_manual_msg_a(&created.session, ctx)).expect("msg a");
        let key = approver.finish(&msg_a).expect("finish");
        let joined = block_on(a.poll_manual_join(&created.session, ctx, &key));
        if why == InviteEnd::Digits {
            assert!(matches!(joined, Err(ClientError::Crypto(_))));
            block_on(a.end_wrong_digits(&created.session, ctx)).expect("end");
        } else {
            let payload = joined.expect("join");
            block_on(a.refuse_invite(&created.session, ctx)).expect("refuse");
            assert!(
                block_on(a.approve_manual(&mut created.session, ctx, &key, &payload, head))
                    .is_err(),
                "an ended invite took a key"
            );
        }
        assert_eq!(
            ended(block_on(b.collect_manual(&progress, &identity_b))),
            Some(why)
        );
    }

    // The new device stops: the adding one is told.
    let (progress, _) = manual_invite(&mut a, &mut b, &created.session, &identity_b, "00000007");
    block_on(b.leave_invite(&progress)).expect("leave");
    assert!(matches!(
        block_on(a.poll_manual_msg_a(&created.session, progress.ctx)),
        Err(ClientError::Ended(InviteEnd::Stopped))
    ));
}

#[test]
fn forged_wrap_is_refused_by_joiner() {
    // A wrap signed by an impostor (not the approver the QR fingerprint
    // names) fails collect_open even if the server carried it: simulate by
    // sealing with the impostor and attempting open_wrap directly through
    // the client-visible path (collect requires the server-stored wrap, so
    // assert at the crypt boundary the joiner uses).
    let (h, secrets_a, secrets_b, mut rng_a, mut rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut a);
    let vault_id = created.session.vault_id;
    let invite = futures::executor::block_on(a.open_pairing(&created.session)).expect("open");

    let identity_b = DeviceIdentity::generate(&mut rng_b).expect("identity b");
    let mut b = h.client(&secrets_b, &mut rng_b, "Phone");
    let progress =
        futures::executor::block_on(b.join_pairing(&invite, &identity_b, "Phone")).expect("join");
    let join_payload =
        futures::executor::block_on(a.poll_pairing_join(&created.session, &invite)).expect("poll");

    // Impostor approver seals a wrap naming the joiner correctly but signs
    // with its own key; the server refuses it at approve (403), and the
    // joiner's open of those bytes also fails the fingerprint check.
    let impostor = DeviceIdentity::generate(&mut rng_b).expect("impostor");
    let ctx = progress.ctx;
    let key = delu_crypt::pair_key(&invite.secret, ctx).expect("pair key");
    let payload = delu_crypt::WrapPayload {
        vault_key: created.session.vault_key.clone(),
        epoch: 1,
        head_manifest_id: created.session.head_manifest_id.expect("head"),
        recovery_public: [7; 32],
    };
    let forged = delu_crypt::seal_wrap(
        &mut rng_b,
        &key,
        ctx,
        &impostor.signing,
        &join_payload,
        &payload,
    )
    .expect("forged seal");
    let fingerprint = delu_crypt::device_fingerprint(&created.session.identity.ed_pub());
    assert!(
        delu_crypt::open_wrap(
            &identity_b.x_secret,
            &progress.ephemeral_secret,
            &identity_b.ed_pub(),
            &key,
            ctx,
            fingerprint,
            &forged,
        )
        .is_err()
    );
    // Posting the forged wrap as the approver is refused by the server too.
    let approve_path = format!(
        "/v1/vaults/{vault_id}/pairings/{}/approve",
        invite.pairing_id
    );
    let body = serde_json::json!({ "sealed_wrap": b64(&forged) })
        .to_string()
        .into_bytes();
    let nonce = [3u8; 16];
    let fp_text = delu_crypt::device_fingerprint_text(&created.session.identity.ed_pub());
    let canonical =
        canonical_request("POST", ORIGIN, &approve_path, &body, NOW, &nonce, &fp_text).unwrap();
    let signature = sign_request(&created.session.identity.signing, &canonical);
    let request = HttpRequest::new(HttpMethod::Post, format!("{ORIGIN}{approve_path}"))
        .header("X-Delu-Device", fp_text)
        .header("X-Delu-Timestamp", NOW.to_string())
        .header("X-Delu-Nonce", nonce_text(&nonce))
        .header("X-Delu-Signature", delu_crypt::b64_encode(&signature))
        .body(body);
    let resp = futures::executor::block_on(h.http.send(request)).expect("send");
    assert_eq!(resp.status, 403);
}

/// A clock that advances 1s on every read: a signed request that reads
/// the clock twice gets a signature the server cannot verify (review I1).
struct TickingClock {
    now: Arc<Mutex<i64>>,
}

impl delu_ports::Clock for TickingClock {
    fn now_ms(&self) -> i64 {
        let mut guard = self.now.lock().unwrap();
        let value = *guard;
        *guard += 1000;
        value
    }
}

#[test]
fn ticking_clock_signed_requests_verify() {
    let h = Harness::new();
    let secrets = MemorySecretStore::new();
    let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(8192).collect());
    let ticking = TickingClock {
        now: Arc::new(Mutex::new(NOW)),
    };
    let mut client = Client::try_new(
        &h.http,
        &secrets,
        &ticking,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        },
        &mut rng,
    )
    .expect("client");
    let mut prepared = futures::executor::block_on(client.prepare_vault()).expect("prepare");
    futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
    let invite = futures::executor::block_on(client.open_pairing(&prepared.session))
        .expect("signed call under ticking clock");
    assert_eq!(invite.vault_id, prepared.session.vault_id);
}

#[test]
fn pending_vault_never_loads_and_finish_pending_resolves() {
    let (h, secrets_a, _secrets_b, mut rng_a, mut _rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    let vault_id = prepared.session.vault_id;
    // Prepared but uncommitted: load_session reports no session (N1).
    assert!(
        futures::executor::block_on(a.load_session(vault_id))
            .unwrap()
            .is_none()
    );
    // finish_pending against a server that has no such vault discards it.
    assert!(
        futures::executor::block_on(a.finish_pending(vault_id))
            .unwrap()
            .is_none()
    );
    drop(a);
    assert_eq!(secrets_a.keys().expect("names"), Vec::<String>::new());
    // Prepare + commit again (new keys): loads fine afterwards.
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut prepared2 = futures::executor::block_on(a.prepare_vault()).expect("prepare2");
    let head = futures::executor::block_on(a.commit_create(&mut prepared2)).expect("commit2");
    assert_eq!(prepared2.session.head_manifest_id, Some(head));
    assert_eq!(head, prepared2.snapshot_blob_id);
    let loaded = futures::executor::block_on(a.load_session(prepared2.session.vault_id))
        .unwrap()
        .expect("committed session loads");
    assert_eq!(
        loaded.vault_key.as_bytes(),
        prepared2.session.vault_key.as_bytes()
    );
    // Simulate crash-after-commit (marker still present): finish_pending
    // asks the server, finds the vault, clears the marker, loads.
    let name = format!("delu-sync/{}/device", prepared2.session.vault_id);
    let entry = futures::executor::block_on(secrets_a.get(&name))
        .unwrap()
        .expect("an entry");
    let mut entry: serde_json::Value = serde_json::from_str(entry.expose()).unwrap();
    entry["pending"] = true.into();
    futures::executor::block_on(
        secrets_a.set(&name, delu_ports::SecretValue::new(entry.to_string())),
    )
    .unwrap();
    assert!(
        futures::executor::block_on(a.load_session(prepared2.session.vault_id))
            .unwrap()
            .is_none()
    );
    let finished = futures::executor::block_on(a.finish_pending(prepared2.session.vault_id))
        .unwrap()
        .expect("finish finds committed vault");
    assert_eq!(
        finished.vault_key.as_bytes(),
        prepared2.session.vault_key.as_bytes()
    );
}

/// A quit between making the vault and sending its first snapshot: this
/// device's records pin a head the server never got, so it is not made.
#[test]
fn finish_pending_drops_a_vault_without_its_first_snapshot() {
    let (h, secrets_a, _secrets_b, mut rng_a, mut _rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    let vault_id = prepared.session.vault_id;
    h.server.lock().unwrap().drop_puts = true;
    futures::executor::block_on(a.commit_create(&mut prepared)).expect_err("no snapshot");
    h.server.lock().unwrap().drop_puts = false;
    assert!(
        futures::executor::block_on(a.finish_pending(vault_id))
            .unwrap()
            .is_none()
    );
    assert!(
        futures::executor::block_on(a.load_session(vault_id))
            .unwrap()
            .is_none()
    );
}

/// The key on screen is the key that works, after a restart too: the prepared
/// copy is kept until it is forgotten.
#[test]
fn a_kept_prepared_copy_survives_a_restart_with_the_same_key() {
    let (h, secrets_a, _secrets_b, mut rng_a, mut _rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    let vault_id = prepared.session.vault_id;
    assert!(
        futures::executor::block_on(a.kept_prepared(vault_id))
            .expect("read")
            .is_none(),
        "nothing is kept until asked"
    );
    futures::executor::block_on(a.keep_prepared(&prepared)).expect("keep");
    drop(a);

    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    // A restart resolves what was pending without throwing the key away.
    assert!(
        futures::executor::block_on(a.finish_pending(vault_id))
            .expect("finish")
            .is_none()
    );
    let mut again = futures::executor::block_on(a.kept_prepared(vault_id))
        .expect("read")
        .expect("still kept");
    assert_eq!(
        again.recovery_key.to_code(),
        prepared.recovery_key.to_code()
    );
    assert_eq!(again.snapshot_blob_id, prepared.snapshot_blob_id);
    assert_eq!(again.snapshot_sealed, prepared.snapshot_sealed);
    assert_eq!(again.slot.slot, prepared.slot.slot);
    assert_eq!(
        again.session.recovery_public,
        prepared.session.recovery_public
    );
    futures::executor::block_on(a.commit_create(&mut again)).expect("commit");
    futures::executor::block_on(a.forget_kept(vault_id)).expect("forget");
    assert!(
        futures::executor::block_on(a.kept_prepared(vault_id))
            .expect("read")
            .is_none()
    );
    assert!(
        futures::executor::block_on(a.load_session(vault_id))
            .expect("load")
            .is_some()
    );
}

#[test]
fn a_discarded_prepared_copy_is_not_kept() {
    let (h, secrets_a, _secrets_b, mut rng_a, mut _rng_b) = setup();
    let mut a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    let vault_id = prepared.session.vault_id;
    futures::executor::block_on(a.keep_prepared(&prepared)).expect("keep");
    futures::executor::block_on(a.discard_prepared(vault_id)).expect("discard");
    assert!(
        futures::executor::block_on(a.kept_prepared(vault_id))
            .expect("read")
            .is_none()
    );
}
