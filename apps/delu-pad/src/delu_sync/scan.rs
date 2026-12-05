//! Looking through a library for things that need a look: conflict callouts left by a merge
//! and conflict copies (Delu's own, Syncthing's, Dropbox's). Blocking; run it off the UI thread.

use std::path::Path;

use delu_sync::detect_conflict_copy;

use super::model::{Item, ItemKind};

/// Notes bigger than this are not read for callouts.
const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;

/// Every conflict callout and conflict copy under `root` (hidden folders skipped), by path.
pub(crate) fn scan(root: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    walk(root, root, &mut items);
    items.sort_by(|a, b| a.path.cmp(&b.path));
    items
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<Item>) {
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
            walk(root, &path, out);
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if let Some(c) = detect_conflict_copy(&rel) {
            // A copy whose original is gone is just a note now.
            let original = root.join(&c.original);
            if original.exists() {
                // A copy beside a file the library cannot read is explained, not chosen
                // between: every choice but "keep both" writes (§5).
                let len = std::fs::metadata(&original).map_or(0, |m| m.len());
                let kind = if is_text(&original, len) {
                    ItemKind::Copy { copy: rel }
                } else {
                    ItemKind::NotUtf8 { copy: rel }
                };
                out.push(Item {
                    path: c.original,
                    kind,
                });
            }
            continue;
        }
        if name.ends_with(".md")
            && meta.len() <= MAX_NOTE_BYTES
            && std::fs::read_to_string(&path)
                .is_ok_and(|t| !delu_sync::find_conflicts(&t).is_empty())
        {
            out.push(Item {
                path: rel,
                kind: ItemKind::Callouts,
            });
        }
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

    #[test]
    fn finds_callouts_and_copies_but_not_hidden_folders() {
        let d = std::env::temp_dir().join(format!("delu-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("Essays")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        let merged = delu_sync::merge_markdown("One.\n", "Ours.\n", "Theirs.\n").text;
        std::fs::write(d.join("Essays/Plan.md"), merged).unwrap();
        std::fs::write(
            d.join("Essays/Plan (conflict 2026-12-04 laptop).md"),
            "Theirs.\n",
        )
        .unwrap();
        std::fs::write(d.join("Essays/Fine.md"), "# Fine\n\n> quote\n").unwrap();
        std::fs::write(d.join("Essays/Orphan (conflict 2026-12-04 laptop).md"), "x").unwrap();
        std::fs::write(d.join(".git/x.md"), "> [!conflict] x\n").unwrap();
        let items = scan(&d);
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
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A copy beside a UTF-16 original is explained, not offered as a "keep this / keep the
    /// other" choice: both would write over the original.
    #[test]
    fn a_copy_beside_a_non_utf8_original_is_explained() {
        let d = std::env::temp_dir().join(format!("delu-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("Draft.md"), [0xff, 0xfe, b'H', 0, b'i', 0]).unwrap();
        std::fs::write(d.join("Draft (conflict 2026-12-04 laptop).md"), "Theirs.\n").unwrap();
        std::fs::write(d.join("Fine.md"), "# Fine\n").unwrap();
        std::fs::write(d.join("Fine (conflict 2026-12-04 laptop).md"), "Theirs.\n").unwrap();
        let items = scan(&d);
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
        let _ = std::fs::remove_dir_all(&d);
    }
}
