//! The watcher against a real folder: other programs edit files, the workspace follows.

use std::fs;
use std::time::Duration;

use delu_core::{Author, Kind, NewAnnotation, State, VaultPath, Workspace};
use delu_native::{ChangeKind, FsVault, SystemClock, UlidGen, VaultWatcher, WatchBatch, apply};
use futures::executor::block_on;

const NOTE: &str =
    "# Parking\n\nDevelopers will build exactly as much parking as tenants pay for.\n";
const QUOTE: &str = "exactly as much parking";
const WAIT: Duration = Duration::from_secs(15);
const DEBOUNCE: Duration = Duration::from_millis(100);

fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

/// Waits until a batch names `path`, then returns it.
fn wait_for(w: &VaultWatcher, path: &str, kind: ChangeKind) -> WatchBatch {
    for _ in 0..30 {
        let Some(batch) = w.next_timeout(WAIT / 30) else {
            continue;
        };
        match &batch {
            WatchBatch::Changes(c)
                if c.iter().any(|c| c.path.as_str() == path && c.kind == kind) =>
            {
                return batch;
            }
            WatchBatch::Rescan => return batch,
            _ => {}
        }
    }
    panic!("no {kind:?} event for {path} within {WAIT:?}");
}

#[test]
fn an_external_edit_and_a_delete_are_reported_once() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Essays")).unwrap();
    let watcher = VaultWatcher::start(dir.path(), DEBOUNCE).unwrap();

    // Several quick saves, as editors do, arrive as one change.
    let file = dir.path().join("Essays/a.md");
    for i in 0..3 {
        fs::write(&file, format!("# A\n\nversion {i}\n")).unwrap();
    }
    fs::create_dir(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/HEAD"), "ref").unwrap();
    let batch = wait_for(&watcher, "Essays/a.md", ChangeKind::Changed);
    if let WatchBatch::Changes(c) = &batch {
        assert_eq!(
            c.iter()
                .filter(|c| c.path.as_str() == "Essays/a.md")
                .count(),
            1
        );
        assert!(
            c.iter().all(|c| !c.path.as_str().starts_with(".git")),
            "{c:?}"
        );
    }

    fs::remove_file(&file).unwrap();
    wait_for(&watcher, "Essays/a.md", ChangeKind::Removed);
}

#[test]
fn annotations_re_anchor_after_an_outside_edit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("essay.md"), NOTE).unwrap();
    let vault = FsVault::open(dir.path()).unwrap();
    let mut ws = block_on(Workspace::open(vault, SystemClock, UlidGen::new())).unwrap();
    let path = p("essay.md");

    let start = NOTE.find(QUOTE).unwrap();
    let mut n = NewAnnotation::new(
        Kind::Assumption,
        Author::Ai {
            model: "mock".into(),
        },
        start,
        start + QUOTE.len(),
    );
    n.title = "Who pays?".into();
    block_on(ws.add_annotation(&path, n)).unwrap();
    // Adding the first annotation gave the note an id line; this is the text on disk now.
    let on_disk = fs::read_to_string(dir.path().join("essay.md")).unwrap();
    assert!(on_disk.contains("id:"), "{on_disk}");

    let watcher = VaultWatcher::start(dir.path(), DEBOUNCE).unwrap();

    // Obsidian inserts a paragraph above the annotated one.
    let edited = on_disk.replacen(
        "# Parking\n\n",
        "# Parking\n\nA new paragraph, written elsewhere, that moves everything below it.\n\n",
        1,
    );
    assert_ne!(edited, on_disk);
    fs::write(dir.path().join("essay.md"), &edited).unwrap();

    let batch = wait_for(&watcher, "essay.md", ChangeKind::Changed);
    assert_eq!(block_on(apply(&mut ws, &batch)).unwrap(), 1);
    assert_eq!(ws.text(&path), Some(edited.as_str()));

    let anns = block_on(ws.annotations(&path)).unwrap();
    assert_eq!(anns.len(), 1);
    let a = &anns[0];
    assert_eq!(a.state, State::Open, "{a:?}");
    let chars: Vec<char> = edited.chars().collect();
    let quoted: String = chars[a.anchor.start..a.anchor.end].iter().collect();
    assert_eq!(quoted, QUOTE);
    assert_eq!(
        fs::read_to_string(dir.path().join("essay.md")).unwrap(),
        edited,
        "Delu never rewrites the note"
    );
}

#[test]
fn a_rescan_catches_up_with_everything() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("keep.md"), "# Keep\n\nold text here\n").unwrap();
    fs::write(dir.path().join("gone.md"), "# Gone\n").unwrap();
    let vault = FsVault::open(dir.path()).unwrap();
    let mut ws = block_on(Workspace::open(vault, SystemClock, UlidGen::new())).unwrap();
    assert_eq!(ws.note_count(), 2);

    fs::write(dir.path().join("keep.md"), "# Keep\n\nnew text here\n").unwrap();
    fs::write(dir.path().join("new.md"), "# New\n").unwrap();
    fs::remove_file(dir.path().join("gone.md")).unwrap();
    fs::write(dir.path().join("photo.png"), [0_u8, 159, 146, 150]).unwrap();

    assert_eq!(block_on(apply(&mut ws, &WatchBatch::Rescan)).unwrap(), 3);
    assert_eq!(ws.note_count(), 2);
    assert!(ws.text(&p("keep.md")).unwrap().contains("new text"));
    assert!(ws.text(&p("new.md")).is_some());
    assert!(ws.text(&p("gone.md")).is_none());
}

#[test]
fn a_file_removed_before_it_is_read_leaves_the_index() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "# A\n").unwrap();
    let vault = FsVault::open(dir.path()).unwrap();
    let mut ws = block_on(Workspace::open(vault, SystemClock, UlidGen::new())).unwrap();
    fs::remove_file(dir.path().join("a.md")).unwrap();
    let stale = WatchBatch::Changes(vec![delu_native::Change {
        path: p("a.md"),
        kind: ChangeKind::Changed,
    }]);
    assert_eq!(block_on(apply(&mut ws, &stale)).unwrap(), 1);
    assert_eq!(ws.note_count(), 0);
}

/// The watcher reports no file change while the folder is calm, so an app that waits on the
/// wake-up (instead of looking every half second) sleeps while idle. A late start-up rescan is
/// the OS's recovery notice, not an edit: it is drained, and the owner looks once.
#[test]
fn a_calm_folder_reports_no_change_and_an_edit_wakes_the_owner() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};

    let dir = tempfile::tempdir().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    let count = Arc::clone(&woken);
    let watcher = VaultWatcher::start_notifying(dir.path(), DEBOUNCE, move || {
        count.fetch_add(1, Ordering::SeqCst);
        let _ = tx.send(());
    })
    .unwrap();

    // Let any start-up noise from creating the folder settle, then drain it. FSEvents can
    // deliver that first batch late on a loaded machine, so wait in 50 ms ticks until the
    // watcher has been calm for a debounce plus a margin (300 ticks bounds the wait at 15 s).
    let calm_ticks = (DEBOUNCE + Duration::from_secs(1)).as_millis() / 50;
    let mut calm = 0_u128;
    for _ in 0..300 {
        if rx.recv_timeout(Duration::from_millis(50)).is_ok() {
            calm = 0;
        } else {
            calm += 1;
            if calm >= calm_ticks {
                break;
            }
        }
    }
    while rx.try_recv().is_ok() {}
    while watcher.try_next().is_some() {}
    let before = woken.load(Ordering::SeqCst);

    // Idle for 2 s (40 ticks of 50 ms): no file changes. A late start-up rescan (the OS
    // noticing it lost track) is drained, not counted as an edit.
    let mut changed = Vec::new();
    for _ in 0..40 {
        if rx.recv_timeout(Duration::from_millis(50)).is_ok() {
            while let Some(batch) = watcher.try_next() {
                if let WatchBatch::Changes(c) = batch {
                    changed.extend(c);
                }
            }
        }
    }
    while let Some(batch) = watcher.try_next() {
        if let WatchBatch::Changes(c) = batch {
            changed.extend(c);
        }
    }
    assert!(
        changed.is_empty(),
        "an idle folder reported a change: {changed:?}"
    );

    fs::write(dir.path().join("a.md"), "# A\n").unwrap();
    rx.recv_timeout(WAIT).expect("an edit wakes the owner");
    assert!(woken.load(Ordering::SeqCst) > before);
    assert!(
        watcher.try_next().is_some(),
        "the batch is there when the owner wakes"
    );
}
