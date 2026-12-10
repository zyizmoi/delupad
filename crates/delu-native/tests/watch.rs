//! The watcher pipeline on synthetic batches: other programs edit files, the workspace follows.
//!
//! No OS watcher and no clock: these tests feed [`WatchEventSource::scripted`] with the batches
//! notify's debouncer would report after its window, so they assert the mapping, the full re-read
//! and [`apply`]'s re-anchoring, not fseventsd's schedule. The one live stream is
//! `tests/watch_live.rs`, a smoke test that never gates on OS delivery.

use std::fs;

use delu_core::{Author, Kind, NewAnnotation, State, VaultPath, Workspace};
use delu_native::{
    Change, ChangeKind, FsVault, SystemClock, UlidGen, VaultWatcher, WatchBatch, WatchEventSource,
    apply,
};
use futures::executor::block_on;

const NOTE: &str =
    "# Parking\n\nDevelopers will build exactly as much parking as tenants pay for.\n";
const QUOTE: &str = "exactly as much parking";

fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

/// The scripted stream and its writer, as the app holds a live watcher and notify holds its
/// debouncer.
fn scripted() -> (VaultWatcher, delu_native::ScriptedEvents<WatchBatch>) {
    let (source, events) = WatchEventSource::scripted();
    (VaultWatcher::from_source(source), events)
}

/// One outside save, as the debouncer reports it: the path and what happened, no timing.
fn changed(
    watcher: &VaultWatcher,
    events: &delu_native::ScriptedEvents<WatchBatch>,
    path: &str,
) -> WatchBatch {
    events.send(Ok(WatchBatch::Changes(vec![Change {
        path: p(path),
        kind: ChangeKind::Changed,
    }])));
    let batch = watcher.try_next().expect("the scripted save is delivered");
    assert!(
        matches!(&batch, WatchBatch::Changes(changes) if changes.len() == 1),
        "{batch:?}"
    );
    batch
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

    let (watcher, events) = scripted();

    // Obsidian inserts a paragraph above the annotated one.
    let edited = on_disk.replacen(
        "# Parking\n\n",
        "# Parking\n\nA new paragraph, written elsewhere, that moves everything below it.\n\n",
        1,
    );
    assert_ne!(edited, on_disk);

    fs::write(dir.path().join("essay.md"), &edited).unwrap();
    let batch = changed(&watcher, &events, "essay.md");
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
    // A lost stream reads the vault exactly as a coalesced batch does.
    assert_eq!(
        block_on(apply(&mut ws, &WatchBatch::StreamLost)).unwrap(),
        0
    );
    assert_eq!(ws.note_count(), 2);
}

#[test]
fn a_file_removed_before_it_is_read_leaves_the_index() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "# A\n").unwrap();
    let vault = FsVault::open(dir.path()).unwrap();
    let mut ws = block_on(Workspace::open(vault, SystemClock, UlidGen::new())).unwrap();
    fs::remove_file(dir.path().join("a.md")).unwrap();
    let stale = WatchBatch::Changes(vec![Change {
        path: p("a.md"),
        kind: ChangeKind::Changed,
    }]);
    assert_eq!(block_on(apply(&mut ws, &stale)).unwrap(), 1);
    assert_eq!(ws.note_count(), 0);
}
