//! A device that syncs while another sends a large library gets all of it, at the server's real
//! limit of 120 files a minute, and rounds with nothing new send nothing.

use super::*;

/// The notes in `vault`, the app's own files left out.
fn notes_in(vault: &MemoryVault) -> usize {
    files_in(vault)
        .iter()
        .filter(|path| !path.starts_with(".delu/"))
        .count()
}

/// `notes` notes of `device`, and what the app keeps about them: 64 metadata files.
fn library(vault: &MemoryVault, device: &str, notes: usize) {
    for n in 0..notes {
        let path = format!("{device}/{n:03}.md");
        seed(vault, &path, format!("note {n} of {device}\n").as_bytes());
    }
    for n in 0..64 {
        let path = format!(".delu/library/meta/{device}/{n:02x}.json");
        let text = format!("{{\"v\":1,\"items\":{{\"{device}{n}\":{{\"path\":[\"x\",1]}}}}}}");
        seed(vault, &path, text.as_bytes());
    }
}

/// Rounds with a minute between them until nothing is left to send: how many it took.
fn send_all(h: &Harness, device: &mut Device<'_>) -> usize {
    for n in 1..20 {
        let report = round(device);
        if !report.pending_push && !report.more {
            return n;
        }
        h.wait_a_minute();
    }
    panic!("still not sent after 20 rounds");
}

/// What goes wrong while the phone sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    Nothing,
    /// The reply to the phone's list never arrives.
    LostReply,
    /// The laptop's read of the change list fails, round after round.
    FailedRead,
}

#[test]
fn a_device_syncing_meanwhile_gets_every_note() {
    for trouble in [Trouble::Nothing, Trouble::LostReply, Trouble::FailedRead] {
        syncing_meanwhile(&Harness::new(), trouble);
    }
}

/// The same over the self-host server and its data folder.
#[test]
fn a_device_syncing_meanwhile_gets_every_note_from_a_real_server() {
    let dir = tempfile::tempdir().expect("temp");
    let h = Harness::new();
    let _server = real_server::Running::start(&h, &dir.path().join("data"));
    syncing_meanwhile(&h, Trouble::Nothing);
}

fn syncing_meanwhile(h: &Harness, trouble: Trouble) {
    let mut s = Stores::new();
    library(&s.vault_a, "laptop", 104);
    library(&s.vault_b, "phone", 319);
    let mut pair = paired(h, &mut s);
    h.wait_a_minute();
    send_all(h, &mut pair.a);
    h.wait_a_minute();
    h.server.lock().unwrap().lose_manifest_reply = trouble == Trouble::LostReply;

    // The laptop syncs over and over while the phone sends.
    let done = AtomicBool::new(false);
    let (a, b, vault_a, vault_b) = (&mut pair.a, &mut pair.b, pair.vault_a, pair.vault_b);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                if trouble == Trouble::FailedRead {
                    h.server.lock().unwrap().fail_feed_read = true;
                }
                // A round that fails is tried again, as the app does.
                let _ = futures::executor::block_on(a.sync_round());
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
        for _ in 0..20 {
            let sent = futures::executor::block_on(b.sync_round());
            if sent.is_ok_and(|r| !r.pending_push && !r.more) {
                break;
            }
            h.wait_a_minute();
        }
        done.store(true, Ordering::SeqCst);
    });

    h.server.lock().unwrap().fail_feed_read = false;
    h.wait_a_minute();
    round(&mut pair.a);
    assert_eq!(notes_in(vault_a), 423, "{trouble:?}");
    assert_eq!(files_in(vault_a), files_in(vault_b), "{trouble:?}");
    // A start with nothing new sends nothing, on either device.
    round(&mut pair.b);
    for device in [&mut pair.a, &mut pair.b] {
        let report = round(device);
        assert!(report.published.is_none() && report.upload.is_none());
    }
}
