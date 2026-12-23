//! What sync could not read (§7.2): a version left out of the shared list is
//! named there until a device that holds it has merged it, and a device whose
//! copy is a named version keeps both.

use delu_sync::engine::RoundReport;

use super::*;

/// A round of `device` on `vault`, which stands in for its own.
fn round_on<V: Vault + Sync>(w: &mut World, device: usize, vault: &V) -> RoundReport {
    w.h.wait_a_minute();
    let session = w.session(device);
    let mut rng = w.rng();
    let kept = &w.devices[device];
    let mut engine = SyncEngine::new(
        &w.h.http,
        &kept.secrets,
        vault,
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

/// The first two devices change the line of `path` and send at once: two
/// heads.
fn clash(w: &mut World, path: &str) {
    w.write(0, path, "from the laptop\n");
    w.write(1, path, "from the phone\n");
    w.round(0).expect("sends");
    let first = w.rows_after(0).last().expect("a row").1;
    w.h.server.lock().unwrap().hidden_rows.push(first);
    w.round(1).expect("sends beside it");
    w.h.server.lock().unwrap().hidden_rows.clear();
}

/// The third device merges two heads while the file is being typed in, so it
/// writes neither side. What it publishes must not lose one of them.
#[test]
fn a_clash_in_a_file_being_typed_in_drops_neither_side() {
    let mut w = World::new(3);
    w.write(0, "a.md", "start\n");
    for device in [0, 1, 2] {
        w.round(device).expect("shared");
    }
    clash(&mut w, "a.md");
    let typing = TypingVault {
        inner: w.devices[2].vault.clone(),
        armed: Arc::new(AtomicBool::new(true)),
    };
    let report = round_on(&mut w, 2, &typing);
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.md"),
        "{report:?}"
    );
    for device in [0, 1, 2, 0, 1, 2] {
        w.round(device).expect("settles");
    }
    assert!(w.all_of(0).contains("from the laptop"), "{:?}", w.all_of(0));
    assert!(w.all_of(1).contains("from the phone"), "{:?}", w.all_of(1));
}

/// A restore after a paused mass delete cannot fetch a picture the server
/// lost. That is not the person deleting it.
#[test]
fn a_file_restore_could_not_fetch_is_not_deleted_elsewhere() {
    let mut w = World::new(2);
    let path = "assets/pic.png";
    w.ballast();
    seed(&w.devices[0].vault, path, &[0xff, 1]);
    w.round(0).expect("sends");
    w.round(1).expect("reads");
    w.server_loses(1, path);
    for gone in files_in(&w.devices[0].vault) {
        let gone = VaultPath::new(gone).expect("a path");
        futures::executor::block_on(w.devices[0].vault.remove(&gone)).expect("removed");
    }
    assert!(matches!(
        w.round(0),
        Err(EngineError::MassDeletePaused { .. })
    ));
    w.with(0, |e| futures::executor::block_on(e.restore_from_base()))
        .expect("restored");
    w.round(0).expect("syncs on");
    w.round(1).expect("reads");
    assert_eq!(
        read(&w.devices[1].vault, path),
        Some(vec![0xff, 1]),
        "the only copy was deleted"
    );
}
