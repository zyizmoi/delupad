//! The watcher against a real folder: other programs edit files, the workspace follows.

use std::fs;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use delu_core::{Author, Kind, NewAnnotation, State, VaultPath, Workspace};
use delu_native::{ChangeKind, FsVault, SystemClock, UlidGen, VaultWatcher, WatchBatch, apply};
use futures::executor::block_on;

const NOTE: &str =
    "# Parking\n\nDevelopers will build exactly as much parking as tenants pay for.\n";
const QUOTE: &str = "exactly as much parking";
/// One test's delivery budget. `FSEvents` has taken over a minute to deliver on this machine under
/// a full build, so this bounds the *lateness* a test tolerates; the tests do not widen it, they
/// re-issue their change instead (a lost event never arrives, however long the wait).
const WAIT: Duration = Duration::from_secs(15);
const DEBOUNCE: Duration = Duration::from_millis(100);

fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

/// `FSEvents` serves every watcher in the process and the backends share OS resources: tests that
/// start a watcher take turns, so a delayed batch under load cannot starve a sibling test. Same
/// rule as the app's watcher tests (`apps/delu-pad/src/fs_watch.rs`, `watcher_test_serial`).
fn watcher_test_serial() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Waits up to [`WAIT`] for a batch that names `path` with `kind` (or a rescan, which covers it),
/// then returns it. Delivery is eventual, and a write raced against the stream starting can be
/// lost for good, which no deadline brings back: `again` re-issues the change at the end of every
/// half-second slice, so a fresh event replaces a lost one. `None` if nothing came within the one
/// budget. The app's watcher tests do the same (`apps/delu-pad/src/fs_watch.rs`).
fn wait_for(
    w: &VaultWatcher,
    path: &str,
    kind: ChangeKind,
    mut again: impl FnMut(),
) -> Option<WatchBatch> {
    for _ in 0..(WAIT.as_millis() / 500) {
        if let Some(batch) = w.next_timeout(Duration::from_millis(500)) {
            match &batch {
                WatchBatch::Changes(c)
                    if c.iter().any(|c| c.path.as_str() == path && c.kind == kind) =>
                {
                    return Some(batch);
                }
                WatchBatch::Rescan => return Some(batch),
                _ => {}
            }
        }
        again();
    }
    None
}

fn missing(kind: ChangeKind, path: &str) -> ! {
    panic!("no {kind:?} event for {path} within {WAIT:?}, with the change re-issued while waiting")
}

#[test]
fn an_external_edit_and_a_delete_are_reported_once() {
    let _serial = watcher_test_serial();
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Essays")).unwrap();
    let watcher = VaultWatcher::start(dir.path(), DEBOUNCE).unwrap();

    let file = dir.path().join("Essays/a.md");
    fs::create_dir(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/HEAD"), "ref").unwrap();
    // Several quick saves, as editors do, arrive as one change.
    for i in 0..3 {
        fs::write(&file, format!("# A\n\nversion {i}\n")).unwrap();
    }
    let Some(batch) = wait_for(&watcher, "Essays/a.md", ChangeKind::Changed, || {
        fs::write(&file, "# A\n\nanother save\n").unwrap();
    }) else {
        missing(ChangeKind::Changed, "Essays/a.md");
    };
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
    // A delete cannot be repeated, so re-issue the pair that makes a fresh event: the note
    // reappears and goes again.
    let removed = wait_for(&watcher, "Essays/a.md", ChangeKind::Removed, || {
        fs::write(&file, "# A\n").unwrap();
        fs::remove_file(&file).unwrap();
    });
    assert!(
        removed.is_some(),
        "no Removed event for Essays/a.md within {WAIT:?}, with the delete re-issued while waiting"
    );
}

#[test]
fn annotations_re_anchor_after_an_outside_edit() {
    let _serial = watcher_test_serial();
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
    let Some(batch) = wait_for(&watcher, "essay.md", ChangeKind::Changed, || {
        fs::write(dir.path().join("essay.md"), &edited).unwrap();
    }) else {
        missing(ChangeKind::Changed, "essay.md");
    };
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

    let _serial = watcher_test_serial();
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

    // Write, then wait in half-second slices. The write is re-issued each slice: a write raced
    // against the stream starting can be lost, and a fresh one replaces it. A batch naming the
    // note, or a rescan (the OS's recovery notice, which covers everything), is the edit landing.
    let mut heard = false;
    for _ in 0..(WAIT.as_millis() / 500) {
        fs::write(dir.path().join("a.md"), "# A\n").unwrap();
        if rx.recv_timeout(Duration::from_millis(500)).is_err() {
            continue;
        }
        while let Some(batch) = watcher.try_next() {
            match batch {
                WatchBatch::Changes(c) => {
                    heard |= c.iter().any(|c| c.path.as_str() == "a.md");
                }
                WatchBatch::Rescan => heard = true,
                _ => {}
            }
        }
        if heard {
            break;
        }
    }
    assert!(
        heard,
        "an edit wakes the owner with a batch that covers it, within {WAIT:?} of re-issuing the \
         write"
    );
    assert!(woken.load(Ordering::SeqCst) > before);
}
