//! The pure rules of the shared-folder mirror (src/android/saf.rs), kept apart from the JNI calls
//! so the host test run checks them (delu_sync/mod.rs includes this file under `cfg(test)`).
//!
//! * Each picked tree gets a mirror of its own, keyed by a hash of the tree URI, so two folders
//!   with the same display name never share a mirror or a manifest.
//! * A relative path from the provider is used only when it is a [`VaultPath`]: no empty, `.`
//!   or `..` segment, no leading `/`, no backslash, so nothing lands outside the mirror.
//! * The manifest and the tree list are replaced whole (temp file, then rename).
#![cfg_attr(
    test,
    allow(
        dead_code,
        reason = "the host test build compiles this file without its Android caller"
    )
)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use delu_ports::VaultPath;
use delu_sync::shared::Stamp;

/// One remembered shared folder: its tree URI, its mirror folder and its manifest file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub tree: String,
    pub mirror: PathBuf,
    pub manifest: PathBuf,
}

/// One file the provider listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub doc_id: String,
    pub stamp: Stamp,
}

/// FNV-1a of the tree URI: the mirror's key. Changing it would orphan every mirror on a phone.
fn tree_tag(tree: &str) -> u64 {
    tree.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The folder name the library shows: the display name with anything unusual made `_`.
fn safe_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.trim().is_empty() {
        "Shared folder".to_owned()
    } else {
        safe
    }
}

/// The mirror folder and manifest for a tree, under the app's files directory. The mirror sits in
/// a folder named after the tree's hash, so it keeps the display name the library shows.
pub(crate) fn mirror_paths(files: &Path, tree: &str, name: &str) -> (PathBuf, PathBuf) {
    let tag = tree_tag(tree);
    let base = files.join("shared");
    (
        base.join(format!("{tag:016x}")).join(safe_name(name)),
        base.join(format!(".{tag:016x}.manifest")),
    )
}

/// True when a provider's relative path stays inside the mirror.
pub(crate) fn safe_rel(rel: &str) -> bool {
    VaultPath::new(rel).is_ok()
}

/// `rel` under `mirror`, or None when it would leave it.
pub(crate) fn confined(mirror: &Path, rel: &str) -> Option<PathBuf> {
    safe_rel(rel).then(|| mirror.join(rel))
}

/// Parses `Saf.list`: one `rel<TAB>doc id<TAB>modified ms<TAB>size` per line. Lines that do not
/// parse and paths that would leave the mirror are dropped; the count of dropped paths comes back.
pub(crate) fn parse_listing(text: &str) -> (BTreeMap<String, Listed>, usize) {
    let mut out = BTreeMap::new();
    let mut refused = 0;
    for l in text.lines() {
        let mut it = l.split('\t');
        let (Some(rel), Some(id), Some(m), Some(s)) = (it.next(), it.next(), it.next(), it.next())
        else {
            continue;
        };
        let (Ok(m), Ok(s)) = (m.parse(), s.parse()) else {
            continue;
        };
        if !safe_rel(rel) {
            refused += 1;
            continue;
        }
        out.insert(
            rel.to_owned(),
            Listed {
                doc_id: id.to_owned(),
                stamp: Stamp::new(m, s),
            },
        );
    }
    (out, refused)
}

/// A listing with no files at all while the manifest remembers some is a provider that is not
/// there (an unmounted card, a cloud folder offline), not a folder the user emptied: acting on it
/// would remove every synced note from the mirror.
pub(crate) fn listing_trusted(listed: usize, synced: usize) -> bool {
    listed > 0 || synced == 0
}

/// The tree list file: `tree<TAB>mirror<TAB>manifest` per line. A line from before manifests were
/// keyed per tree (`tree<TAB>mirror`) keeps its mirror and `mirror.manifest` when it is the only
/// tree on that mirror; every later tree that shared it moves to a mirror of its own. The bool
/// says the list changed and should be saved again.
pub(crate) fn parse_trees(text: &str, files: &Path) -> (Vec<Entry>, bool) {
    let mut out: Vec<Entry> = Vec::new();
    let mut migrated = false;
    for l in text.lines() {
        let mut it = l.split('\t');
        let (Some(tree), Some(mirror)) = (it.next(), it.next()) else {
            continue;
        };
        if tree.is_empty() || mirror.is_empty() || out.iter().any(|e| e.tree == tree) {
            migrated = true;
            continue;
        }
        let mirror = PathBuf::from(mirror);
        let entry = match it.next().filter(|m| !m.is_empty()) {
            Some(manifest) => Entry {
                tree: tree.to_owned(),
                mirror,
                manifest: PathBuf::from(manifest),
            },
            None => {
                migrated = true;
                if out.iter().any(|e| e.mirror == mirror) {
                    let name = mirror
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let (mirror, manifest) = mirror_paths(files, tree, &name);
                    Entry {
                        tree: tree.to_owned(),
                        mirror,
                        manifest,
                    }
                } else {
                    Entry {
                        tree: tree.to_owned(),
                        manifest: mirror.with_extension("manifest"),
                        mirror,
                    }
                }
            }
        };
        out.push(entry);
    }
    (out, migrated)
}

/// The tree list file's text.
pub(crate) fn format_trees(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|e| {
            format!(
                "{}\t{}\t{}\n",
                e.tree,
                e.mirror.display(),
                e.manifest.display()
            )
        })
        .collect()
}

/// Replaces `path` whole: the bytes go to a `.delu-part` file beside it (which the mirror scan
/// skips), reach the disk, and are renamed over it. A kill midway leaves the old file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".delu-part");
    let tmp = PathBuf::from(tmp);
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Today's date (UTC) as `YYYY-MM-DD`, for conflict copy names.
pub(crate) fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    crate::delu_sync::model::civil_date(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_trees_with_one_name_get_their_own_mirror_and_manifest() {
        let files = Path::new("/data/files");
        let a = mirror_paths(files, "content://drive/tree/A", "Notes");
        let b = mirror_paths(files, "content://phone/tree/B", "Notes");
        assert_ne!(a.0, b.0);
        assert_ne!(a.1, b.1);
        // The library still shows the folder's own name.
        assert_eq!(a.0.file_name().and_then(|n| n.to_str()), Some("Notes"));
        // The manifest never sits inside a mirror, where it would sync as a note.
        assert!(!a.1.starts_with(&a.0) && !a.1.starts_with(&b.0));
        assert_eq!(
            mirror_paths(files, "t", "")
                .0
                .file_name()
                .and_then(|n| n.to_str()),
            Some("Shared folder")
        );
    }

    #[test]
    fn hostile_provider_names_never_leave_the_mirror() {
        let text = "ok/a.md\t1\t5\t3\n\
            ../../../shared_prefs/x.xml\t2\t5\t3\n\
            /etc/x\t3\t5\t3\n\
            a//b.md\t4\t5\t3\n\
            a/./b.md\t5\t5\t3\n\
            ..\t6\t5\t3\n\
            a\\..\\b\t7\t5\t3\n\
            broken line\n";
        let (listed, refused) = parse_listing(text);
        assert_eq!(listed.keys().collect::<Vec<_>>(), ["ok/a.md"]);
        assert_eq!(refused, 6);
        assert_eq!(listed["ok/a.md"].stamp, Stamp::new(5, 3));
        let m = Path::new("/m");
        assert_eq!(confined(m, "a/b.md"), Some(PathBuf::from("/m/a/b.md")));
        for bad in ["../x", "/x", "a/../../x", "", "a/"] {
            assert_eq!(confined(m, bad), None, "{bad}");
        }
    }

    #[test]
    fn an_empty_listing_with_synced_notes_is_not_trusted() {
        assert!(!listing_trusted(0, 3));
        assert!(listing_trusted(0, 0));
        assert!(listing_trusted(2, 3));
    }

    #[test]
    fn old_tree_lists_move_a_shared_mirror_apart() {
        let files = Path::new("/f");
        let old = "content://A\t/f/shared/Notes\ncontent://B\t/f/shared/Notes\ncontent://C\t/f/shared/Other\n";
        let (e, migrated) = parse_trees(old, files);
        assert!(migrated);
        assert_eq!(e.len(), 3);
        // The first keeps its mirror and the name-keyed manifest it was using.
        assert_eq!(e[0].mirror, PathBuf::from("/f/shared/Notes"));
        assert_eq!(e[0].manifest, PathBuf::from("/f/shared/Notes.manifest"));
        // The second moves to a mirror of its own.
        assert_eq!(
            (e[1].mirror.clone(), e[1].manifest.clone()),
            mirror_paths(files, "content://B", "Notes")
        );
        assert_eq!(e[2].mirror, PathBuf::from("/f/shared/Other"));
        // The new format reads back as written.
        let (again, migrated) = parse_trees(&format_trees(&e), files);
        assert!(!migrated);
        assert_eq!(again, e);
    }

    #[test]
    fn atomic_write_replaces_whole() {
        let dir = std::env::temp_dir().join(format!("delu-mirror-test-{}", std::process::id()));
        let f = dir.join("x.manifest");
        write_atomic(&f, b"one").unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
