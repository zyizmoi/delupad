//! What a synced library keeps in the secret store is one entry, written once
//! for one step (§7.2): a crash leaves all of it or none, and an entry that
//! cannot be read is never written over.

use delu_sync::client::Client;
use futures::executor::block_on;

use super::super::server_restore::{Fuse, Fused};
use super::*;

/// The names of everything a device keeps for the library.
fn names(secrets: &MemorySecretStore) -> Vec<String> {
    secrets.keys().expect("names")
}

#[test]
fn one_entry_holds_all_a_synced_library_needs() {
    let mut w = World::new(3);
    let gone = w.removed(1);
    w.remove(0, 1).expect("removed");
    assert_eq!(names(&w.devices[0].secrets), [w.entry_name()]);
    let entry = w.entry(0);
    assert_eq!(entry["v"], 1);
    assert!(entry["identity"].is_string());
    assert!(entry["keys"]["wrap"].is_string());
    assert_eq!(
        entry["removed"][0]["fingerprint"],
        gone.fingerprint.as_str()
    );
    assert_eq!(entry["roster"].as_array().map(Vec::len), Some(2));
    assert!(entry["head"].is_string());
    assert_eq!(entry["pending"], false);
    // A device that joined keeps the one entry too.
    assert_eq!(names(&w.devices[2].secrets), [w.entry_name()]);
}

/// A store that refuses to read the entry, and counts what is written to it.
struct Refused<'a> {
    inner: &'a MemorySecretStore,
    writes: Mutex<usize>,
}

impl SecretStore for Refused<'_> {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        if key.ends_with("/device") {
            return Box::pin(async { Err(PortError::Locked("cancelled".into())) });
        }
        self.inner.get(key)
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        if key.ends_with("/device") {
            *self.writes.lock().unwrap() += 1;
        }
        self.inner.set(key, value)
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        if key.ends_with("/device") {
            *self.writes.lock().unwrap() += 1;
        }
        self.inner.delete(key)
    }
}

#[test]
fn a_refused_or_unreadable_entry_is_never_written_over() {
    for unreadable in [Some("not JSON"), Some(r#"{"v":2}"#), None] {
        let mut w = World::new(2);
        let mut session = w.session(0);
        let gone = w.removed(1);
        let head = w.head_to_give(0);
        let name = w.entry_name();
        if let Some(text) = unreadable {
            block_on(w.devices[0].secrets.set(&name, SecretValue::new(text))).expect("set");
        }
        let before = w.stored(0);
        let refused = Refused {
            inner: &w.devices[0].secrets,
            writes: Mutex::new(0),
        };
        let store: &(dyn SecretStore + Send + Sync) = if unreadable.is_some() {
            &w.devices[0].secrets
        } else {
            &refused
        };
        let mut rng = LcgRandom::new(77);
        let config = ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        };
        let mut client = Client::try_new(&w.h.http, store, &w.h.clock, config.clone(), &mut rng)
            .expect("valid test origin");
        let devices = w.h.server.lock().unwrap().store.devices(&w.vault_id).len();
        assert!(block_on(client.load_session(w.vault_id)).is_err());
        assert!(block_on(client.finish_pending(w.vault_id)).is_err());
        assert!(block_on(client.recover(w.vault_id, &w.recovery, &[])).is_err());
        assert_eq!(
            w.h.server.lock().unwrap().store.devices(&w.vault_id).len(),
            devices,
            "nobody is signed out on the way to an entry that does not open"
        );
        let invite = block_on(client.open_pairing(&session)).expect("invite");
        let other = MemorySecretStore::new();
        let mut other_rng = LcgRandom::new(78);
        let identity = DeviceIdentity::generate(&mut other_rng).expect("identity");
        let mut joiner = w.h.client(&other, &mut other_rng, "Phone");
        let progress = block_on(joiner.join_pairing(&invite, &identity, "Phone")).expect("joins");
        let payload = block_on(client.poll_pairing_join(&session, &invite)).expect("polls");
        // Approving saves the list: it must fail, not start a new one.
        assert!(block_on(client.approve_pairing(&mut session, &invite, &payload, head)).is_err());
        drop(progress);
        let kept = &w.devices[0];
        let mut engine_rng = LcgRandom::new(79);
        let mut engine = SyncEngine::new(
            &w.h.http,
            store,
            &kept.vault,
            &kept.state,
            &w.h.clock,
            &mut engine_rng,
            RecordingHistory::default(),
            config,
            session,
            false,
        );
        assert!(block_on(engine.remove_devices(&[gone])).is_err());
        drop(engine);
        assert_eq!(w.stored(0), before, "{unreadable:?}");
        assert_eq!(*refused.writes.lock().unwrap(), 0);
    }
}

/// The sync running beside an approval holds a session from before it: what
/// it writes afterwards keeps the device just added.
#[test]
fn an_approval_during_a_key_change_keeps_both() {
    let mut w = World::new(3);
    let stale = w.session(0);
    // Another device changes the key; then this one adds a fourth.
    let gone = w.removed(2);
    w.remove(1, 2).expect("removed");
    let added = w.add(0);
    let added = w.fingerprint(added);
    let mut rng = w.rng();
    let kept = &w.devices[0];
    w.h.wait_a_minute();
    let mut engine = engine(
        &w.h,
        &kept.secrets,
        &kept.vault,
        &kept.state,
        &mut rng,
        kept.history.clone(),
        "Device",
        stale,
    );
    block_on(engine.sync_round()).expect("follows the key");
    drop(engine);
    let entry = w.entry(0);
    let listed: Vec<&str> = entry["roster"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|d| d["fingerprint"].as_str())
        .collect();
    assert!(listed.contains(&added.as_str()), "the approval was undone");
    assert!(!listed.contains(&gone.fingerprint.as_str()));
    assert_eq!(
        entry["removed"][0]["fingerprint"],
        gone.fingerprint.as_str()
    );
    assert_eq!(w.session(0).epoch, 2);
}

#[test]
fn a_late_write_does_not_bring_back_a_forgotten_device() {
    let mut w = World::new(2);
    let mut session = w.session(0);
    let head = w.head_to_give(0);
    let gone = w.removed(1);
    let mut rng = w.rng();
    let mut joiner_rng = w.rng();
    let secrets = &w.devices[0].secrets;
    let other = MemorySecretStore::new();
    let identity = DeviceIdentity::generate(&mut joiner_rng).expect("identity");
    let mut client = w.h.client(secrets, &mut rng, "Device");
    let invite = block_on(client.open_pairing(&session)).expect("invite");
    let mut joiner = w.h.client(&other, &mut joiner_rng, "Phone");
    block_on(joiner.join_pairing(&invite, &identity, "Phone")).expect("joins");
    let payload = block_on(client.poll_pairing_join(&session, &invite)).expect("polls");
    block_on(delu_sync::client::forget_device(secrets, w.vault_id)).expect("forgets");
    assert!(block_on(client.approve_pairing(&mut session, &invite, &payload, head)).is_err());
    let mut engine_rng = LcgRandom::new(79);
    let kept = &w.devices[0];
    let mut engine = engine(
        &w.h,
        secrets,
        &kept.vault,
        &kept.state,
        &mut engine_rng,
        kept.history.clone(),
        "Device",
        session,
    );
    assert!(block_on(engine.remove_devices(&[gone])).is_err());
    drop(engine);
    assert_eq!(names(secrets), Vec::<String>::new());
}

/// A new device dies after `steps` writes and requests while it takes the key.
/// Says whether it died.
fn join_killed(steps: usize) -> bool {
    let mut w = World::new(1);
    let head = w.head_to_give(0);
    let mut session = w.session(0);
    let mut rng = w.rng();
    let mut joiner_rng = w.rng();
    let phone_store = MemorySecretStore::new();
    let identity = DeviceIdentity::generate(&mut joiner_rng).expect("identity");
    let mut client = w.h.client(&w.devices[0].secrets, &mut rng, "Device");
    let invite = block_on(client.open_pairing(&session)).expect("invite");
    let fuse = Fuse(Arc::new(Mutex::new(usize::MAX)));
    let http = Fused {
        inner: &w.h.http,
        fuse: fuse.clone(),
    };
    let secrets = Fused {
        inner: &phone_store,
        fuse: fuse.clone(),
    };
    let config = ClientConfig {
        server_origin: ORIGIN.into(),
        device_name: "Phone".into(),
        creation_secret: None,
    };
    let mut joiner = Client::try_new(&http, &secrets, &w.h.clock, config, &mut joiner_rng)
        .expect("valid test origin");
    let progress = block_on(joiner.join_pairing(&invite, &identity, "Phone")).expect("joins");
    let payload = block_on(client.poll_pairing_join(&session, &invite)).expect("polls");
    block_on(client.approve_pairing(&mut session, &invite, &payload, head)).expect("approves");
    *fuse.0.lock().unwrap() = steps;
    let outcome = block_on(joiner.collect_pairing(&progress, &identity));
    let died = fuse.blew();
    drop(joiner);
    if !names(&phone_store).is_empty() {
        assert_eq!(
            names(&phone_store),
            [w.entry_name()],
            "killed after {steps}"
        );
        let mut rng = w.rng();
        let mut client = w.h.client(&phone_store, &mut rng, "Phone");
        let session = block_on(client.load_session(w.vault_id)).expect("reads");
        assert!(session.is_some(), "half a device, killed after {steps}");
    }
    assert!(died || outcome.is_ok(), "{:?}", outcome.err());
    died
}

#[test]
fn joining_killed_at_every_write_leaves_all_or_nothing() {
    let mut steps = 0;
    while join_killed(steps) {
        steps += 1;
    }
    assert!(steps >= 3, "only {steps} steps were cut");
}

/// The removing device dies after `steps` writes and requests: its entry holds
/// the old key with nothing noted, or the new one with the removal.
fn key_change_killed(steps: usize) -> bool {
    let mut w = World::new(3);
    let gone = w.removed(1);
    let session = w.session(0);
    let mut rng = w.rng();
    let fuse = Fuse(Arc::new(Mutex::new(steps)));
    let http = Fused {
        inner: &w.h.http,
        fuse: fuse.clone(),
    };
    let secrets = Fused {
        inner: &w.devices[0].secrets,
        fuse: fuse.clone(),
    };
    let kept = &w.devices[0];
    let mut engine = SyncEngine::new(
        &http,
        &secrets,
        &kept.vault,
        &kept.state,
        &w.h.clock,
        &mut rng,
        kept.history.clone(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Device".into(),
            creation_secret: None,
        },
        session,
        false,
    );
    let outcome = block_on(engine.remove_devices(std::slice::from_ref(&gone)));
    let died = fuse.blew();
    drop(engine);
    assert!(died || outcome.is_ok(), "{:?}", outcome.err());
    let epoch = w.session(0).epoch;
    let noted = w.entry(0)["removed"]
        .as_array()
        .is_some_and(|removed| !removed.is_empty());
    assert_eq!(noted, epoch == 2, "half a key change, killed after {steps}");
    w.round(0).expect("finishes");
    assert_eq!(w.session(0).epoch, w.server_epoch(), "killed after {steps}");
    died
}

#[test]
fn a_key_change_killed_at_every_write_leaves_all_or_nothing() {
    let mut steps = 0;
    while key_change_killed(steps) {
        steps += 1;
    }
    assert!(steps >= 3, "only {steps} steps were cut");
}
