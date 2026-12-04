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
            if root.join(&c.original).exists() {
                out.push(Item {
                    path: c.original,
                    kind: ItemKind::Copy { copy: rel },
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
        let _ = std::fs::remove_dir_all(d);
    }
}
