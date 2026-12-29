//! The pure rules of the shared-folder mirror (src/android/saf.rs), kept apart from the JNI calls
//! so the host test run checks them (delu_sync/mod.rs includes this file under `cfg(test)`).
//!
//! * Each picked tree gets a mirror of its own, keyed by a hash of the tree URI, so two folders
//!   with the same display name never share a mirror. The record of the last sync is in the
//!   mirror itself (`record_path`).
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

use crate::phone_notes::real;

/// One remembered shared folder: its tree URI and its mirror folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub tree: String,
    pub mirror: PathBuf,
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

/// The mirror folder for a tree, under the app's files directory. The mirror sits in a folder
/// named after the tree's hash, so it keeps the display name the library shows.
pub(crate) fn mirror_path(files: &Path, tree: &str, name: &str) -> PathBuf {
    let tag = tree_tag(tree);
    files
        .join("shared")
        .join(format!("{tag:016x}"))
        .join(safe_name(name))
}

/// The mirror for a tree new to the list: [`mirror_path`], or one beside it while a listed
/// folder has that (the person chose another folder for it, and it kept its mirror).
pub(crate) fn new_mirror(entries: &[Entry], files: &Path, tree: &str, name: &str) -> PathBuf {
    let tag = tree_tag(tree);
    let mut path = mirror_path(files, tree, name);
    let mut n = 2;
    while entries.iter().any(|e| e.mirror == path) {
        path = files
            .join("shared")
            .join(format!("{tag:016x}-{n}"))
            .join(safe_name(name));
        n += 1;
    }
    path
}

/// The list with `mirror` going to the folder `tree` from now on: the mirror and what is in it
/// stay where they are. `None` while another mirror has that folder.
pub(crate) fn repoint(entries: &[Entry], mirror: &Path, tree: &str) -> Option<Vec<Entry>> {
    let at = entries.iter().position(|e| real(&e.mirror) == real(mirror));
    if entries
        .iter()
        .enumerate()
        .any(|(i, e)| e.tree == tree && Some(i) != at)
    {
        return None;
    }
    let mut out = entries.to_vec();
    match at.and_then(|i| out.get_mut(i)) {
        // The listed name of the mirror stays.
        Some(e) => tree.clone_into(&mut e.tree),
        None => out.push(Entry {
            tree: tree.to_owned(),
            mirror: mirror.to_path_buf(),
        }),
    }
    Some(out)
}

/// The record of the last sync, in the mirror's own app data: neither listed nor sent (`.delu/`
/// is left out of both), and gone with the folder, so a mirror made again is one never synced.
pub(crate) fn record_path(mirror: &Path) -> PathBuf {
    mirror.join(".delu").join("shared-record")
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

/// The tree list file: `tree<TAB>mirror` per line. A tree whose mirror an earlier one has (lists
/// from before mirrors were keyed per tree) moves to a mirror of its own; a third field, where an
/// older build kept its record, is not read. The bool says the list changed and should be saved
/// again.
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
        let mut mirror = PathBuf::from(mirror);
        if out.iter().any(|e| e.mirror == mirror) {
            let name = mirror
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            mirror = mirror_path(files, tree, &name);
            migrated = true;
        }
        migrated |= it.next().is_some();
        out.push(Entry {
            tree: tree.to_owned(),
            mirror,
        });
    }
    (out, migrated)
}

/// The tree list file's text.
pub(crate) fn format_trees(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|e| format!("{}\t{}\n", e.tree, e.mirror.display()))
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

/// Copies `from` to `to`, where there is no file, whole or not at all: the bytes go beside it
/// under a name the mirror scan skips, short whatever the note's is, and are renamed to it.
pub(crate) fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let tmp = to.with_file_name(".delu-tmp-copy");
    let copy = || -> std::io::Result<()> {
        std::fs::copy(from, &tmp)?;
        std::fs::File::open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, to)
    };
    copy().inspect_err(|_| {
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
    fn two_trees_with_one_name_get_their_own_mirror() {
        let files = Path::new("/data/files");
        let a = mirror_path(files, "content://drive/tree/A", "Notes");
        let b = mirror_path(files, "content://phone/tree/B", "Notes");
        assert_ne!(a, b);
        // The library still shows the folder's own name.
        assert_eq!(a.file_name().and_then(|n| n.to_str()), Some("Notes"));
        assert_eq!(
            mirror_path(files, "t", "")
                .file_name()
                .and_then(|n| n.to_str()),
            Some("Shared folder")
        );
    }

    #[test]
    fn the_record_is_in_the_mirror_and_is_never_sent() {
        let mirror = delu_doc::test_dir::test_dir("delu-mirror-record");
        let record = record_path(&mirror);
        write_atomic(&record, b"a record").unwrap();
        assert!(record.starts_with(&mirror));
        let listed = delu_doc::shared_mirror::files(&mirror, |_| false).unwrap();
        assert_eq!(listed, Some(BTreeMap::new()));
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
    fn old_tree_lists_move_a_shared_mirror_apart() {
        let files = Path::new("/f");
        let old = "content://A\t/f/shared/Notes\ncontent://B\t/f/shared/Notes\ncontent://C\t/f/shared/Other\t/f/shared/Other.manifest\n";
        let (e, migrated) = parse_trees(old, files);
        assert!(migrated);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].mirror, PathBuf::from("/f/shared/Notes"));
        // The second moves to a mirror of its own.
        assert_eq!(e[1].mirror, mirror_path(files, "content://B", "Notes"));
        assert_eq!(e[2].mirror, PathBuf::from("/f/shared/Other"));
        // The new format reads back as written.
        let (again, migrated) = parse_trees(&format_trees(&e), files);
        assert!(!migrated);
        assert_eq!(again, e);
    }

    #[test]
    fn a_folder_chosen_for_a_mirror_keeps_the_mirror_to_itself() {
        let files = Path::new("/f");
        let a = Entry {
            tree: "content://A".to_owned(),
            mirror: mirror_path(files, "content://A", "notes"),
        };
        let inside = files.join("shared/inside/Notes");
        let entries = repoint(std::slice::from_ref(&a), &a.mirror, "content://B").unwrap();
        assert_eq!(
            (entries.len(), entries[0].tree.as_str()),
            (1, "content://B")
        );
        assert_eq!(entries[0].mirror, a.mirror);
        // The first folder added again does not share the mirror that moved on.
        let again = new_mirror(&entries, files, "content://A", "notes");
        assert_ne!(again, a.mirror);
        assert_eq!(again.file_name(), a.mirror.file_name());
        // A library inside the app gets its first folder; a folder in use is not given twice.
        assert_eq!(repoint(&entries, &inside, "content://C").unwrap().len(), 2);
        assert_eq!(repoint(&entries, &inside, "content://B"), None);
    }

    /// A library's path is the real one, the list's may go through a link (Android's
    /// `/data/user/0`): they are one mirror.
    #[cfg(unix)]
    #[test]
    fn a_mirror_reached_through_a_link_is_the_same_mirror() {
        let dir = delu_doc::test_dir::test_dir("delu-mirror-link");
        std::fs::create_dir_all(dir.join("data/notes")).unwrap();
        std::os::unix::fs::symlink(dir.join("data"), dir.join("user")).unwrap();
        let listed = Entry {
            tree: "content://A".to_owned(),
            mirror: dir.join("user/notes"),
        };
        let entries = repoint(
            std::slice::from_ref(&listed),
            &dir.join("data/notes"),
            "content://B",
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].mirror, listed.mirror);
    }

    #[test]
    fn a_copy_takes_only_a_free_name() {
        let dir = delu_doc::test_dir::test_dir("delu-mirror-copy");
        let (from, to) = (dir.join("a.md"), dir.join("b.md"));
        std::fs::write(&from, "ours").unwrap();
        copy_new(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"ours");
        std::fs::write(&from, "newer").unwrap();
        assert!(copy_new(&from, &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"ours");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn atomic_write_replaces_whole() {
        let dir = delu_doc::test_dir::test_dir("delu-mirror-test");
        let f = dir.join("x.manifest");
        write_atomic(&f, b"one").unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
}
