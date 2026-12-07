//! The library watcher: `delu_native::VaultWatcher` on the open library's folder, and what
//! the app does with a batch.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_native::{Change, ChangeKind, VaultWatcher, WatchBatch};

/// How long a file must be calm before the watcher reports it.
const DEBOUNCE: Duration = Duration::from_millis(800);

/// One replacement stream per loss, re-armed only by a batch from a working stream.
///
/// A loss (`WatchBatch::StreamLost`: a drop flag or a backend error) can be one bad batch or a
/// dead stream. Every loss rescanning the library is cheap and correct; replacing the stream on
/// each one would churn `fseventsd` and never stop if replacements are also silent. So: replace
/// once, then wait for the new stream to prove itself before arming another replacement.
#[derive(Debug, Default)]
struct Recovery {
    armed: bool,
    restarts: u32,
}

impl Recovery {
    /// Arms the first replacement (a fresh watcher has not been tested).
    fn new() -> Self {
        Self {
            armed: true,
            restarts: 0,
        }
    }

    /// True when this loss should replace the stream.
    fn lost(&mut self) -> bool {
        if !self.armed {
            return false;
        }
        self.armed = false;
        self.restarts = self.restarts.saturating_add(1);
        true
    }

    /// A delivered batch proves the stream works: the next loss may replace it.
    fn heard(&mut self) {
        self.armed = true;
    }
}

/// A watcher and the folder it watches.
pub(crate) struct LibraryWatch {
    pub(crate) root: PathBuf,
    watcher: VaultWatcher,
    /// How to wake the sync loop when a replacement stream reports a batch.
    wake: Arc<dyn Fn() + Send + Sync>,
    recovery: Recovery,
    /// When a batch last arrived, in the app's clock. At focus this is compared with the previous
    /// focus: nothing since then may be a calm library or a silent stream, and only a rescan can
    /// tell (no timer at rest can).
    last_delivery_ms: u64,
}

/// What a batch means for the app.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Digest {
    /// Notes (`.md`) that were created or changed, relative to the library.
    pub(crate) notes: Vec<String>,
    /// Notes that are gone.
    pub(crate) removed: Vec<String>,
    /// True if anything at all changed: sync's debounce counts it as an edit.
    pub(crate) any: bool,
    /// The system lost events: look at everything again.
    pub(crate) rescan: bool,
    /// The stream itself was lost (a drop flag or a backend error), not merely coalesced: the
    /// watcher replaces it once. Implies [`rescan`](Self::rescan).
    pub(crate) lost: bool,
    /// A file whose name says another tool left a conflict copy.
    pub(crate) conflict_copy: bool,
}

impl LibraryWatch {
    /// Starts watching `root` at `now_ms` (the app's clock).
    /// `wake` runs on the watcher's thread when a batch is ready; it must only signal.
    pub(crate) fn start(
        root: &Path,
        now_ms: u64,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, delu_native::Error> {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let watcher = {
            let wake = Arc::clone(&wake);
            VaultWatcher::start_notifying(root, DEBOUNCE, move || wake())?
        };
        Ok(Self {
            root: root.to_path_buf(),
            watcher,
            wake,
            recovery: Recovery::new(),
            last_delivery_ms: now_ms,
        })
    }

    /// Everything that arrived since the last call, replacing the stream once when the OS says
    /// it dropped events (the paired full scan is the digest's `rescan`; a replacement stream is
    /// never resumed from a concrete event id without one).
    pub(crate) fn poll(&mut self, now_ms: u64) -> Digest {
        let mut d = Digest::default();
        let mut heard = false;
        while let Some(batch) = self.watcher.try_next() {
            heard = true;
            if matches!(batch, WatchBatch::Changes(_) | WatchBatch::Rescan) {
                self.recovery.heard();
            }
            d.merge(&batch);
        }
        if heard {
            self.last_delivery_ms = now_ms;
        }
        if d.lost && self.recovery.lost() {
            crate::logging::write("The library event stream was lost: replacing it once");
            self.restart();
            self.last_delivery_ms = now_ms;
        }
        d
    }

    /// The app's clock when the last batch arrived. At focus, a value at or before the previous
    /// focus means the stream has said nothing since: a calm library or a dead stream.
    pub(crate) fn last_delivery_ms(&self) -> u64 {
        self.last_delivery_ms
    }

    /// A fresh `VaultWatcher` on the same root: its first stream starts from now, so it cannot
    /// resume a stale concrete id. The caller's digest rescan is the paired full read.
    fn restart(&mut self) {
        let wake = Arc::clone(&self.wake);
        match VaultWatcher::start_notifying(&self.root, DEBOUNCE, move || wake()) {
            Ok(watcher) => self.watcher = watcher,
            Err(e) => crate::logging::write(&format!("Could not restart the library watcher: {e}")),
        }
    }
}

impl Digest {
    fn merge(&mut self, batch: &WatchBatch) {
        self.any = true;
        match batch {
            WatchBatch::Rescan => self.rescan = true,
            WatchBatch::StreamLost => {
                self.rescan = true;
                self.lost = true;
            }
            WatchBatch::Changes(changes) => changes.iter().for_each(|c| self.add(c)),
            _ => self.rescan = true,
        }
    }

    fn add(&mut self, c: &Change) {
        let p = c.path.as_str();
        self.conflict_copy |= delu_sync::detect_conflict_copy(p).is_some();
        // Only the library's own notes: nothing inside a hidden folder (`.delu`, `.obsidian`,
        // `.assets`) is one. The app writes its history and metadata there, and the reader treats
        // a path it cannot index as new and writes it back, which the watcher reports again: a
        // loop that kept the window drawing once a second after a single keystroke.
        if !p.ends_with(".md") || is_hidden(p) {
            return;
        }
        match c.kind {
            // A file can be reported twice (created, then modified, or in two batches): once is enough.
            ChangeKind::Removed if !self.removed.iter().any(|r| r == p) => {
                self.removed.push(p.to_owned())
            }
            ChangeKind::Removed => {}
            _ if !self.notes.iter().any(|n| n == p) => self.notes.push(p.to_owned()),
            _ => {}
        }
    }
}

/// True when a component of the library-relative `path` starts with a dot.
fn is_hidden(path: &str) -> bool {
    path.split('/').any(|c| c.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-watch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A library watcher fed by hand: no OS stream, no sleep, no deadline.
    fn scripted(dir: &Path) -> (LibraryWatch, delu_native::ScriptedEvents<WatchBatch>) {
        use delu_native::WatchEventSource;
        let (source, events) = WatchEventSource::scripted();
        let w = LibraryWatch {
            root: dir.to_path_buf(),
            watcher: VaultWatcher::from_source(source),
            wake: Arc::new(|| {}),
            recovery: Recovery::new(),
            last_delivery_ms: 0,
        };
        (w, events)
    }

    #[test]
    fn an_outside_edit_reaches_the_reader_with_annotations_re_anchored() {
        use crate::delu_reader::bridge::Bridge;
        use delu_annot::Kind;

        let dir = temp();
        let note = "# Cities\n\nParking mandates raise the price of housing a lot.\n";
        std::fs::write(dir.join("Cities.md"), note).unwrap();
        let (mut w, events) = scripted(&dir);
        let mut bridge = Bridge::open(
            &[("Cities.md".into(), note.into())],
            Some(dir.clone()),
            delu_ai::ReaderSettings::default(),
        )
        .unwrap();
        bridge.sync_note("Cities.md", note).unwrap();
        let id = bridge
            .annotate_user(
                "Cities.md",
                Kind::Highlight,
                "raise the price",
                "Parking mandates ",
                " of housing a lot.",
                "",
            )
            .unwrap();
        assert_eq!(bridge.annotations("Cities.md").len(), 1);

        // Another program (Obsidian, say) puts a new paragraph above and edits the line; the
        // debounced batch names the note.
        let edited = "# Cities\n\nA new first paragraph.\n\nParking mandates raise the price of housing a lot, by far.\n";
        std::fs::write(dir.join("Cities.md"), edited).unwrap();
        events.send(Ok(WatchBatch::Changes(vec![Change {
            path: delu_core::VaultPath::new("Cities.md").unwrap(),
            kind: ChangeKind::Changed,
        }])));
        let digest = w.poll(1);
        assert_eq!(digest.notes, ["Cities.md"], "{digest:?}");
        assert!(!digest.rescan && !digest.lost);

        // What the app does with the digest: read the file and hand it to the reader.
        for p in &digest.notes {
            let text = std::fs::read_to_string(dir.join(p)).unwrap();
            assert!(bridge.sync_note(p, &text).unwrap());
        }
        let anns = bridge.annotations("Cities.md");
        assert_eq!(anns.len(), 1);
        assert_eq!(anns[0].id, id);
        assert_eq!(anns[0].anchor.exact, "raise the price");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lost_stream_rescans_and_is_replaced_once_per_episode() {
        let mut lost = Digest::default();
        lost.merge(&WatchBatch::StreamLost);
        assert!(lost.any && lost.rescan && lost.lost, "{lost:?}");
        // A coalesced batch is a rescan but not a lost stream: the stream is fine.
        let mut coalesced = Digest::default();
        coalesced.merge(&WatchBatch::Rescan);
        assert!(coalesced.rescan && !coalesced.lost, "{coalesced:?}");

        let mut r = Recovery::new();
        assert!(r.lost(), "the first loss replaces the stream");
        assert!(
            !r.lost(),
            "a second loss waits for the replacement to deliver"
        );
        r.heard();
        assert!(r.lost(), "a delivered batch arms the next replacement");
        assert_eq!(r.restarts, 2);
    }

    #[test]
    fn a_batch_stamps_the_stream_and_a_calm_poll_does_not() {
        let dir = temp();
        let (mut w, events) = scripted(&dir);
        assert!(!w.poll(20).any, "a calm stream reports nothing");
        assert_eq!(w.last_delivery_ms(), 0);
        events.send(Ok(WatchBatch::Changes(vec![Change {
            path: delu_core::VaultPath::new("a.md").unwrap(),
            kind: ChangeKind::Changed,
        }])));
        assert!(w.poll(30).any);
        assert_eq!(w.last_delivery_ms(), 30);
        assert!(!w.poll(40).any);
        assert_eq!(w.last_delivery_ms(), 30, "a calm poll keeps the stamp");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The injected source reports a StreamLost, which must bypass the five-minute focus window
    /// with a full read; a delivered batch does not. No OS watcher is started (the unarmed
    /// recovery never replaces the scripted stream).
    #[test]
    fn a_lost_stream_forces_the_focus_pass_past_the_rate_limit() {
        use super::super::focus::{CatchUp, EVERY_MS, FocusStamps};
        use delu_native::WatchEventSource;

        let dir = temp();
        let (source, events) = WatchEventSource::scripted();
        let mut w = LibraryWatch {
            root: dir.clone(),
            watcher: VaultWatcher::from_source(source),
            wake: Arc::new(|| {}),
            recovery: Recovery::default(),
            last_delivery_ms: 0,
        };
        let t = 1_000_000;
        let mut focus = FocusStamps::default();
        focus.begin(t);
        assert_eq!(focus.plan(t + EVERY_MS - 1), CatchUp::Nothing);

        // A change proves the stream works; it is not a loss and does not move the window.
        events.send(Ok(WatchBatch::Changes(vec![Change {
            path: delu_core::VaultPath::new("a.md").unwrap(),
            kind: ChangeKind::Changed,
        }])));
        assert!(!w.poll(t + 1).lost);
        assert_eq!(focus.plan(t + 1), CatchUp::Nothing);

        // The OS drops events: the injected source says so, and the plan reads everything.
        events.send(Ok(WatchBatch::StreamLost));
        let lost = w.poll(t + 2);
        assert!(lost.lost && lost.rescan, "{lost:?}");
        if lost.lost {
            focus.lost();
        }
        assert_eq!(focus.plan(t + 3), CatchUp::Full);

        // The full read takes the window again.
        focus.begin(t + 4);
        assert_eq!(focus.plan(t + 5), CatchUp::Nothing);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_apps_own_hidden_folders_are_not_notes() {
        let mut d = Digest::default();
        d.merge(&WatchBatch::Changes(vec![
            Change {
                path: delu_core::VaultPath::new(".delu/library/history/ab/0001-x.md").unwrap(),
                kind: ChangeKind::Changed,
            },
            Change {
                path: delu_core::VaultPath::new("notes/.hidden/b.md").unwrap(),
                kind: ChangeKind::Removed,
            },
            Change {
                path: delu_core::VaultPath::new("notes/c.md").unwrap(),
                kind: ChangeKind::Changed,
            },
        ]));
        assert_eq!(d.notes, ["notes/c.md"]);
        assert!(d.removed.is_empty());
        assert!(d.any, "sync's debounce still counts the batch");
    }

    #[test]
    fn removed_notes_and_conflict_copies_are_told_apart() {
        let mut d = Digest::default();
        d.merge(&WatchBatch::Changes(vec![
            Change {
                path: delu_core::VaultPath::new("a.md").unwrap(),
                kind: ChangeKind::Removed,
            },
            Change {
                path: delu_core::VaultPath::new("b (conflict 2026-12-04 laptop).md").unwrap(),
                kind: ChangeKind::Changed,
            },
            Change {
                path: delu_core::VaultPath::new("pic.png").unwrap(),
                kind: ChangeKind::Changed,
            },
        ]));
        assert_eq!(d.removed, ["a.md"]);
        assert_eq!(d.notes.len(), 1);
        assert!(d.conflict_copy && d.any && !d.rescan);
    }
}
