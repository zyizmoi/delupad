//! The focus fallback for a silent library stream: note stamps, never note text.
//!
//! A calm library and a dead OS event stream look the same when a window comes forward, so the
//! focus pass compares every note's stamp (modified time and length) with the stamps the last
//! scan held. Only notes whose stamp moved, or that were added or removed, are read again; every
//! other note costs one `stat`. At most one pass runs per five minutes, and a lost stream always
//! reads the whole library instead ([`CatchUp::Full`]; a `WatchBatch::StreamLost`).
//!
//! Nothing runs at rest: a pass happens only when a window comes forward and the library stream
//! has delivered nothing since the previous focus.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

/// A note's identity on disk: when it last changed and how long it is. Equality is the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoteStamp {
    /// The file's modification time.
    pub(crate) modified: SystemTime,
    /// The file's length in bytes.
    pub(crate) len: u64,
}

/// Note stamps by library-relative path, with `/` separators.
pub(crate) type Stamps = BTreeMap<String, NoteStamp>;

/// What a silent focus should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatchUp {
    /// No pass is due yet.
    Nothing,
    /// Stat the notes; read only those whose stamp moved or that appeared or went.
    Stamps,
    /// The stream lost events: read the whole library.
    Full,
}

/// One pass at most in this window; a lost stream bypasses it.
pub(crate) const EVERY_MS: u64 = 5 * 60 * 1_000;

/// The stamps the last pass held, and the focus clock. Owned by the native sync state.
#[derive(Debug, Default)]
pub(crate) struct FocusStamps {
    stamps: Stamps,
    /// The app clock at the last full scan or stamp pass.
    last_ms: u64,
    /// A lost stream since then: the next focus reads everything.
    lost: bool,
}

impl FocusStamps {
    /// What a silent focus at `now_ms` should do.
    pub(crate) fn plan(&self, now_ms: u64) -> CatchUp {
        if self.lost {
            CatchUp::Full
        } else if now_ms.saturating_sub(self.last_ms) >= EVERY_MS {
            CatchUp::Stamps
        } else {
            CatchUp::Nothing
        }
    }

    /// A lost stream: the next focus reads everything, even inside the window.
    pub(crate) fn lost(&mut self) {
        self.lost = true;
    }

    /// A pass took the window (the stamp walk, before the full scan's own `scanned`).
    pub(crate) fn begin(&mut self, now_ms: u64) {
        self.last_ms = now_ms;
        self.lost = false;
    }

    /// The stamps a full scan read; that scan was a pass too.
    pub(crate) fn scanned(&mut self, now_ms: u64, stamps: Stamps) {
        self.stamps = stamps;
        self.last_ms = now_ms;
        self.lost = false;
    }

    /// The old stamps for a stamp pass; empty until the first full scan.
    pub(crate) fn take(&mut self) -> Stamps {
        std::mem::take(&mut self.stamps)
    }

    /// The stamps the stamp pass found.
    pub(crate) fn stamped(&mut self, stamps: Stamps) {
        self.stamps = stamps;
    }

    /// A new library: its stamps are not ours.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Every note under `root` with its stamp, library-relative. Stats only: no file is read.
///
/// Notes are `.md` files; a conflict copy of any file is tracked too, since the scan reports it.
/// Hidden names are skipped, as the full scan does.
#[must_use]
pub(crate) fn notes(root: &Path) -> Stamps {
    let mut stamps = Stamps::new();
    walk_files(root, |rel, _, meta| {
        if tracked(rel)
            && let Some(stamp) = stamp(meta)
        {
            stamps.insert(rel.to_owned(), stamp);
        }
    });
    stamps
}

/// Whether a file is one the scan reports: a markdown note, or a conflict copy of any file.
pub(crate) fn tracked(rel: &str) -> bool {
    rel.ends_with(".md") || delu_sync::detect_conflict_copy(rel).is_some()
}

/// The stamp of one file, or `None` when its modification time cannot be read.
pub(crate) fn stamp(meta: &std::fs::Metadata) -> Option<NoteStamp> {
    Some(NoteStamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

/// Calls `on_file` for every non-hidden file under `root`, with its library-relative path.
/// The one traversal of a library the scan and the stamp pass share.
pub(crate) fn walk_files(root: &Path, mut on_file: impl FnMut(&str, &Path, &std::fs::Metadata)) {
    fn walk(root: &Path, dir: &Path, on_file: &mut impl FnMut(&str, &Path, &std::fs::Metadata)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                walk(root, &path, on_file);
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            on_file(&rel.to_string_lossy().replace('\\', "/"), &path, &meta);
        }
    }
    walk(root, root, &mut on_file);
}

/// Paths whose stamp moved, plus the notes that were added or removed. Sorted, each once.
#[must_use]
pub(crate) fn changed(old: &Stamps, new: &Stamps) -> Vec<String> {
    let mut out = Vec::new();
    for (path, stamp) in new {
        if old.get(path) != Some(stamp) {
            out.push(path.clone());
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            out.push(path.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("delu-focus-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_new_library_does_not_use_the_last_library_s_stamps() {
        let d = temp();
        std::fs::write(d.join("a.md"), "x").unwrap();
        let mut f = FocusStamps::default();
        f.scanned(1_000_000, notes(&d));
        f.lost();
        f.reset();
        assert!(
            f.take().is_empty(),
            "the old library's stamps are gone with it"
        );
        assert_eq!(
            f.plan(1_000_000 + 1),
            CatchUp::Stamps,
            "and its clock does not hide the new one"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_plan_is_one_pass_every_five_minutes() {
        let mut f = FocusStamps::default();
        let t = 1_000_000;
        assert_eq!(f.plan(t), CatchUp::Stamps, "the first pass is due");
        f.begin(t);
        assert_eq!(f.plan(t + EVERY_MS - 1), CatchUp::Nothing);
        assert_eq!(f.plan(t + EVERY_MS), CatchUp::Stamps);
        f.scanned(t + EVERY_MS, Stamps::new());
        assert_eq!(f.plan(t + EVERY_MS), CatchUp::Nothing);
        assert_eq!(f.plan(t + 2 * EVERY_MS), CatchUp::Stamps);
    }

    #[test]
    fn a_lost_stream_bypasses_the_window_until_it_is_read() {
        let mut f = FocusStamps::default();
        f.begin(1_000_000);
        assert_eq!(f.plan(1_000_001), CatchUp::Nothing);
        f.lost();
        assert_eq!(f.plan(1_000_001), CatchUp::Full);
        f.begin(1_000_002);
        assert_eq!(
            f.plan(1_000_003),
            CatchUp::Nothing,
            "the full read took the window"
        );
    }

    #[test]
    fn only_a_moved_or_missing_stamp_is_changed() {
        let d = temp();
        std::fs::create_dir_all(d.join("Essays")).unwrap();
        std::fs::write(d.join("Essays/a.md"), "one").unwrap();
        std::fs::write(d.join("Essays/b.md"), "two").unwrap();
        std::fs::write(d.join("Essays/pic.png"), "x").unwrap();
        let old = notes(&d);
        assert_eq!(old.len(), 2, "notes only: {old:?}");
        assert!(old.contains_key("Essays/a.md"));
        assert!(changed(&old, &notes(&d)).is_empty(), "nothing moved");

        // A different length is enough; no sleep on the clock.
        std::fs::write(d.join("Essays/a.md"), "one, longer").unwrap();
        let new = notes(&d);
        assert_eq!(changed(&old, &new), ["Essays/a.md"]);

        // An added note and a removed note are both changes.
        std::fs::write(d.join("Essays/c.md"), "three").unwrap();
        std::fs::remove_file(d.join("Essays/b.md")).unwrap();
        assert_eq!(
            changed(&new, &notes(&d)),
            ["Essays/b.md", "Essays/c.md"],
            "removed and added"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_conflict_copy_is_tracked_even_when_it_is_not_markdown() {
        let d = temp();
        std::fs::write(d.join("Plan (conflict 2026-12-04 laptop).png"), [0_u8, 159]).unwrap();
        let stamps = notes(&d);
        assert_eq!(stamps.len(), 1, "{stamps:?}");
        assert!(stamps.contains_key("Plan (conflict 2026-12-04 laptop).png"));
        let _ = std::fs::remove_dir_all(d);
    }
}
