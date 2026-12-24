//! The mirror of a shared folder (Android keeps a copy of a picked folder in the app's own
//! storage and works on that): reading it for a sync, and finding it again. What is copied
//! where is decided in `delu_sync::shared`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::store::INTERNAL;

/// A file as a sync compares it: modified time in milliseconds since 1970, and size in bytes.
pub type Stamp = (u64, u64);

/// The stamp of the file at `path`; `None` when there is no such file.
#[must_use]
pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = crate::vfs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(stamp_of(&meta))
}

fn stamp_of(meta: &crate::vfs::Metadata) -> Stamp {
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
    (ms, meta.len())
}

/// Every file of the mirror at `root` that belongs to the shared folder, by relative path.
/// The app's own data (`.delu/`: index, History, Trash), git's, and any name `skip` takes (a
/// file still being written) stay out. `None`: there is no mirror there.
///
/// # Errors
///
/// A directory that cannot be listed, or a file that cannot be looked at: what is missing from
/// a partial reading would be taken for deleted.
pub fn files(
    root: &Path,
    skip: impl Fn(&str) -> bool,
) -> io::Result<Option<BTreeMap<String, Stamp>>> {
    fn walk(
        dir: &Path,
        rel: &str,
        skip: &dyn Fn(&str) -> bool,
        out: &mut BTreeMap<String, Stamp>,
    ) -> io::Result<()> {
        for entry in crate::vfs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            // One path component, compared as such, never as a joined path.
            // All of `.delu/`, not only the library's part of it.
            if matches!(name.as_str(), ".delu" | ".git") || skip(&name) {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                // Gone since it was listed: a delete or a rename under way.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let path = format!("{rel}{name}");
            if meta.is_dir() {
                walk(&entry.path(), &format!("{path}/"), skip, out)?;
            } else if meta.is_file() {
                out.insert(path, stamp_of(&meta));
            }
        }
        Ok(())
    }
    match crate::vfs::metadata(root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(io::Error::from(io::ErrorKind::NotADirectory)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut out = BTreeMap::new();
    walk(root, "", &skip, &mut out)?;
    Ok(Some(out))
}

/// Where the mirror listed at `listed` went, when an older build let its folder be renamed:
/// a rename stays beside the old name. The mirror is the one folder the app has opened as a
/// library (it holds `.delu/`), so only when `listed` holds none and exactly one folder beside
/// it does. The caller makes sure the folders beside `listed` are this mirror's alone.
#[must_use]
pub fn moved_to(listed: &Path) -> Option<PathBuf> {
    let opened = |dir: &Path| crate::vfs::metadata(dir.join(INTERNAL)).is_ok_and(|m| m.is_dir());
    if opened(listed) {
        return None;
    }
    let mut beside = crate::vfs::read_dir(listed.parent()?)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| opened(p));
    let found = beside.next()?;
    beside.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
        std::fs::write(path, rel).expect("a file");
    }

    #[test]
    fn a_reading_leaves_out_the_apps_own_data() {
        let dir = crate::test_dir::test_dir("delu-mirror-files");
        for rel in [
            "Note.md",
            "sub/pic.png",
            ".delu/library/index.json",
            "sub/.delu/z.md",
            ".git/config",
            "draft.md.part",
        ] {
            put(&dir, rel);
        }
        let found = files(&dir, |n| n.ends_with(".part"))
            .expect("read")
            .expect("there");
        assert_eq!(found.keys().collect::<Vec<_>>(), ["Note.md", "sub/pic.png"]);
        assert_eq!(found.get("Note.md").copied(), stamp(&dir.join("Note.md")));
    }

    #[test]
    fn a_missing_mirror_is_not_an_empty_one() {
        let dir = crate::test_dir::test_dir("delu-mirror-missing");
        assert_eq!(files(&dir, |_| false).expect("read"), Some(BTreeMap::new()));
        assert_eq!(files(&dir.join("gone"), |_| false).expect("read"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_listed_is_an_error() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = crate::test_dir::test_dir("delu-mirror-unlisted");
        put(&dir, "sub/Note.md");
        let set = |mode| {
            std::fs::set_permissions(dir.join("sub"), std::fs::Permissions::from_mode(mode))
                .expect("mode");
        };
        set(0o000);
        let read = files(&dir, |_| false);
        set(0o755);
        assert!(read.is_err(), "{read:?}");
    }

    #[test]
    fn a_renamed_mirror_is_found_beside_the_old_name() {
        let tag = crate::test_dir::test_dir("delu-mirror-moved");
        let listed = tag.join("Notes");
        // Renamed: the listed path is gone, or was made again empty by an older build.
        put(&tag.join("Renamed"), ".delu/library/format.json");
        assert_eq!(moved_to(&listed), Some(tag.join("Renamed")));
        std::fs::create_dir(&listed).expect("the empty one");
        assert_eq!(moved_to(&listed), Some(tag.join("Renamed")));
        // The listed folder is the library, or there is no telling: nothing moves.
        put(&listed, ".delu/library/format.json");
        assert_eq!(moved_to(&listed), None);
        std::fs::remove_dir_all(&listed).expect("gone");
        put(&tag.join("Other"), ".delu/library/format.json");
        assert_eq!(moved_to(&listed), None);
    }
}
