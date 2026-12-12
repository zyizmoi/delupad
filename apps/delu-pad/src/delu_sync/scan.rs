//! Looking through a library for things that need a look: conflict callouts left by a merge
//! and conflict copies (Delu's own, Syncthing's, Dropbox's). Blocking; run it off the UI thread.

use std::path::Path;

use delu_sync::detect_conflict_copy;

use super::focus::{Stamps, stamp, tracked, walk_files};
use super::model::{Item, ItemKind};

/// Notes bigger than this are not read for callouts.
const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;

/// Every conflict callout and conflict copy under `root` (hidden folders skipped), by path, and
/// the stamps of the files it saw: the full scan is also the focus pass's baseline.
pub(crate) fn scan(root: &Path) -> (Vec<Item>, Stamps) {
    let mut items = Vec::new();
    let mut stamps = Stamps::new();
    walk_files(root, |rel, path, meta| {
        if tracked(rel)
            && let Some(stamp) = stamp(meta)
        {
            stamps.insert(rel.to_owned(), stamp);
        }
        inspect(root, rel, path, meta, &mut items);
    });
    items.sort_by(|a, b| a.path.cmp(&b.path));
    (items, stamps)
}

/// Reads only `paths` (library-relative): the focus pass's full read, restricted to the notes
/// whose stamp moved or that appeared or went. Every other note is only stat-ed by the stamp
/// pass; a path that is gone reports nothing, and the caller drops its old items.
pub(crate) fn scan_paths(root: &Path, paths: &[String]) -> Vec<Item> {
    let mut items = Vec::new();
    for rel in paths {
        let path = root.join(rel);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            continue;
        }
        inspect(root, rel, &path, &meta, &mut items);
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    items.dedup();
    items
}

/// What one file says: a conflict copy beside its original, or callouts in a note. Reads the
/// file only when it is a markdown note under the cap (and, for a copy, the original to tell
/// UTF-8 from bytes).
fn inspect(root: &Path, rel: &str, path: &Path, meta: &std::fs::Metadata, out: &mut Vec<Item>) {
    if let Some(c) = detect_conflict_copy(rel) {
        // A copy whose original is gone is just a note now.
        let original = root.join(&c.original);
        if original.exists() {
            // A copy beside a file the library cannot read is explained, not chosen between:
            // every choice but "keep both" writes (§5).
            let len = std::fs::metadata(&original).map_or(0, |m| m.len());
            let kind = if is_text(&original, len) {
                ItemKind::Copy {
                    copy: rel.to_owned(),
                }
            } else {
                ItemKind::NotUtf8 {
                    copy: rel.to_owned(),
                }
            };
            out.push(Item {
                path: c.original,
                kind,
            });
        }
        return;
    }
    if rel.ends_with(".md")
        && meta.len() <= MAX_NOTE_BYTES
        && std::fs::read_to_string(path).is_ok_and(|t| !delu_sync::find_conflicts(&t).is_empty())
    {
        out.push(Item {
            path: rel.to_owned(),
            kind: ItemKind::Callouts,
        });
    }
}

/// Whether the file's bytes are UTF-8 text, from its first `MAX_NOTE_BYTES` (enough to tell
/// a non-UTF-8 file from a big one: a cut in the middle of a character is no invalid byte).
/// A file that cannot be read at all is left as text, as it was before this check.
fn is_text(path: &Path, len: u64) -> bool {
    use std::io::Read as _;
    let Ok(f) = std::fs::File::open(path) else {
        return true;
    };
    let mut buf = Vec::new();
    if f.take(MAX_NOTE_BYTES).read_to_end(&mut buf).is_err() {
        return true;
    }
    match std::str::from_utf8(&buf) {
        Ok(_) => true,
        // The whole file is here (under the cap): any invalid sequence makes it not text. In a
        // bigger file only an invalid sequence proves it; a cut final one may be a whole character
        // split by the cap.
        Err(e) => len > MAX_NOTE_BYTES && e.error_len().is_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("delu-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A legacy callout note as older builds left it (new merges write clash
    /// pairs; the scan still finds these, sync-no-conflicts §6).
    fn merged() -> String {
        "> [!conflict] Edited on two devices\n> Keep the version you want, then delete the other one and this callout.\n>\n> **This device**\n>\n> Ours.\n>\n> **Other device**\n>\n> Theirs.\n".to_string()
    }

    #[test]
    fn finds_callouts_and_copies_but_not_hidden_folders() {
        let d = temp();
        std::fs::create_dir_all(d.join("Essays")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join("Essays/Plan.md"), merged()).unwrap();
        std::fs::write(
            d.join("Essays/Plan (conflict 2026-12-04 laptop).md"),
            "Theirs.\n",
        )
        .unwrap();
        std::fs::write(d.join("Essays/Fine.md"), "# Fine\n\n> quote\n").unwrap();
        std::fs::write(d.join("Essays/Orphan (conflict 2026-12-04 laptop).md"), "x").unwrap();
        std::fs::write(d.join(".git/x.md"), "> [!conflict] x\n").unwrap();
        let (items, stamps) = scan(&d);
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(items.contains(&Item {
            path: "Essays/Plan.md".into(),
            kind: ItemKind::Callouts
        }));
        assert!(items.contains(&Item {
            path: "Essays/Plan.md".into(),
            kind: ItemKind::Copy {
                copy: "Essays/Plan (conflict 2026-12-04 laptop).md".into()
            }
        }));
        assert_eq!(stamps.len(), 4, "{stamps:?}");
        assert!(stamps.contains_key("Essays/Plan.md"));
        assert!(stamps.contains_key("Essays/Plan (conflict 2026-12-04 laptop).md"));
        assert!(
            !stamps.contains_key(".git/x.md"),
            "hidden files are not notes"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// A copy beside a UTF-16 original is explained, not offered as a "keep this / keep the
    /// other" choice: both would write over the original.
    #[test]
    fn a_copy_beside_a_non_utf8_original_is_explained() {
        let d = temp();
        std::fs::write(d.join("Draft.md"), [0xff, 0xfe, b'H', 0, b'i', 0]).unwrap();
        std::fs::write(d.join("Draft (conflict 2026-12-04 laptop).md"), "Theirs.\n").unwrap();
        std::fs::write(d.join("Fine.md"), "# Fine\n").unwrap();
        std::fs::write(d.join("Fine (conflict 2026-12-04 laptop).md"), "Theirs.\n").unwrap();
        let (items, _) = scan(&d);
        assert!(
            items.contains(&Item {
                path: "Draft.md".into(),
                kind: ItemKind::NotUtf8 {
                    copy: "Draft (conflict 2026-12-04 laptop).md".into()
                }
            }),
            "{items:?}"
        );
        assert!(
            items.contains(&Item {
                path: "Fine.md".into(),
                kind: ItemKind::Copy {
                    copy: "Fine (conflict 2026-12-04 laptop).md".into()
                }
            }),
            "{items:?}"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// The focus pass's read set: only the notes it names are opened. `b.md` holds the same
    /// conflict callout as `a.md`, and is not in the result because it was never read.
    #[test]
    fn only_the_named_notes_are_read() {
        let d = temp();
        std::fs::write(d.join("a.md"), merged()).unwrap();
        std::fs::write(d.join("b.md"), merged()).unwrap();
        let (all, _) = scan(&d);
        assert_eq!(
            all.iter().filter(|i| i.kind == ItemKind::Callouts).count(),
            2,
            "the full scan reads both"
        );
        let only = scan_paths(&d, &["a.md".to_owned()]);
        assert_eq!(
            only,
            vec![Item {
                path: "a.md".into(),
                kind: ItemKind::Callouts
            }]
        );
        let _ = std::fs::remove_dir_all(d);
    }

    /// A changed original re-forms both its callout and its copy's item when the pass reads it
    /// and the copies beside it. A copy that is gone reports nothing.
    #[test]
    fn a_changed_original_and_its_copies_are_re_read_together() {
        let d = temp();
        let copy = "Plan (conflict 2026-12-04 laptop).md";
        std::fs::write(d.join("Plan.md"), merged()).unwrap();
        std::fs::write(d.join(copy), "Theirs.\n").unwrap();
        let both = scan_paths(&d, &["Plan.md".to_owned(), copy.to_owned()]);
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both.contains(&Item {
            path: "Plan.md".into(),
            kind: ItemKind::Callouts
        }));
        assert!(both.contains(&Item {
            path: "Plan.md".into(),
            kind: ItemKind::Copy { copy: copy.into() }
        }));
        std::fs::remove_file(d.join(copy)).unwrap();
        assert!(
            scan_paths(&d, &[copy.to_owned()]).is_empty(),
            "a removed copy reports nothing"
        );
        let _ = std::fs::remove_dir_all(d);
    }
}
