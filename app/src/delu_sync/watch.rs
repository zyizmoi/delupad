//! The library watcher: `delu_native::VaultWatcher` on the open library's folder, and what
//! the app does with a batch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use delu_native::{Change, ChangeKind, VaultWatcher, WatchBatch};

/// How long a file must be quiet before the watcher reports it.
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
    pub(crate) fn start(root: &Path) -> Result<Self, delu_native::Error> {
        Ok(Self { root: root.to_path_buf(), watcher: VaultWatcher::start(root, DEBOUNCE)? })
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
        if !p.ends_with(".md") {
            return;
        }
        match c.kind {
            ChangeKind::Removed => self.removed.push(p.to_owned()),
            _ => self.notes.push(p.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-watch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Polls until a note shows up (the sidecar writes arrive too), or about six seconds pass.
    fn wait(w: &LibraryWatch) -> Digest {
        let mut all = Digest::default();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(100));
            let d = w.poll();
            all.any |= d.any;
            all.notes.extend(d.notes);
            if !all.notes.is_empty() {
                break;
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
        let w = LibraryWatch::start(&dir).unwrap();
        let mut bridge = Bridge::open(&[("Cities.md".into(), note.into())], Some(dir.clone()), delu_ai::ReaderSettings::default()).unwrap();
        bridge.sync_note("Cities.md", note).unwrap();
        let id = bridge.annotate_user("Cities.md", Kind::Highlight, "raise the price", "Parking mandates ", " of housing a lot.", "").unwrap();
        assert_eq!(bridge.annotations("Cities.md").len(), 1);

        // Another program (Obsidian, say) puts a new paragraph above and edits the line.
        std::thread::sleep(Duration::from_millis(300));
        let edited = "# Cities\n\nA new first paragraph.\n\nParking mandates raise the price of housing a lot, by far.\n";
        std::fs::write(dir.join("Cities.md"), edited).unwrap();
        let digest = wait(&w);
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
    fn removed_notes_and_conflict_copies_are_told_apart() {
        let mut d = Digest::default();
        d.merge(&WatchBatch::Changes(vec![
            Change { path: delu_core::VaultPath::new("a.md").unwrap(), kind: ChangeKind::Removed },
            Change { path: delu_core::VaultPath::new("b (conflict 2026-12-04 laptop).md").unwrap(), kind: ChangeKind::Changed },
            Change { path: delu_core::VaultPath::new("pic.png").unwrap(), kind: ChangeKind::Changed },
        ]));
        assert_eq!(d.removed, ["a.md"]);
        assert_eq!(d.notes.len(), 1);
        assert!(d.conflict_copy && d.any && !d.rescan);
    }
}
