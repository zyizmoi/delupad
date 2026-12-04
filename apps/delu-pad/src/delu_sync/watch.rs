//! The library watcher: `delu_native::VaultWatcher` on the open library's folder, and what
//! the app does with a batch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use delu_native::{Change, ChangeKind, VaultWatcher, WatchBatch};

/// How long a file must be calm before the watcher reports it.
const DEBOUNCE: Duration = Duration::from_millis(800);

/// A watcher and the folder it watches.
pub(crate) struct LibraryWatch {
    pub(crate) root: PathBuf,
    watcher: VaultWatcher,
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
    /// A file whose name says another tool left a conflict copy.
    pub(crate) conflict_copy: bool,
}

impl LibraryWatch {
    /// Starts watching `root`.
    /// `wake` runs on the watcher's thread when a batch is ready; it must only signal.
    pub(crate) fn start(
        root: &Path,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, delu_native::Error> {
        Ok(Self {
            root: root.to_path_buf(),
            watcher: VaultWatcher::start_notifying(root, DEBOUNCE, wake)?,
        })
    }

    /// Everything that arrived since the last call.
    pub(crate) fn poll(&self) -> Digest {
        let mut d = Digest::default();
        while let Some(batch) = self.watcher.try_next() {
            d.merge(&batch);
        }
        d
    }
}

impl Digest {
    fn merge(&mut self, batch: &WatchBatch) {
        self.any = true;
        match batch {
            WatchBatch::Rescan => self.rescan = true,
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

    /// Blocks on the watcher's wake-up (no sleeping and hoping) until a note shows up; the
    /// deadline only bounds a failure.
    fn wait(w: &LibraryWatch, woken: &std::sync::mpsc::Receiver<()>) -> Digest {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let mut all = Digest::default();
        while all.notes.is_empty() {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            woken
                .recv_timeout(left)
                .expect("the watcher woke us for the edit");
            let d = w.poll();
            all.any |= d.any;
            for n in d.notes {
                if !all.notes.contains(&n) {
                    all.notes.push(n);
                }
            }
        }
        all
    }

    #[test]
    fn an_outside_edit_is_seen_and_reaches_the_reader_with_annotations_re_anchored() {
        use crate::delu_reader::bridge::Bridge;
        use delu_annot::Kind;

        let dir = temp();
        let note = "# Cities\n\nParking mandates raise the price of housing a lot.\n";
        std::fs::write(dir.join("Cities.md"), note).unwrap();
        let (tx, woken) = std::sync::mpsc::channel();
        let w = LibraryWatch::start(&dir, move || {
            let _ = tx.send(());
        })
        .unwrap();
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

        // Another program (Obsidian, say) puts a new paragraph above and edits the line.
        let edited = "# Cities\n\nA new first paragraph.\n\nParking mandates raise the price of housing a lot, by far.\n";
        std::fs::write(dir.join("Cities.md"), edited).unwrap();
        let digest = wait(&w, &woken);
        assert!(digest.notes.contains(&"Cities.md".to_owned()), "{digest:?}");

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
