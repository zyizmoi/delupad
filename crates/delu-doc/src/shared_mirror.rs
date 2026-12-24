//! The mirror of a shared folder (Android keeps a copy of a picked folder in the app's own
//! storage and works on that): reading it for a sync. What is copied where is decided in
//! `delu_sync::shared`.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use web_time::UNIX_EPOCH;

/// The names the folder's listing leaves out (`Saf.SKIP`: the app's own data and other tools'
/// folders). The mirror leaves them out too, so one is never sent and then read as deleted.
const UNLISTED: [&str; 6] = [
    ".delu",
    ".git",
    ".stfolder",
    ".stversions",
    ".trash",
    ".thumbnails",
];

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
/// What the folder's listing leaves out stays out here: the app's own data (`.delu/`: index,
/// History, Trash), other tools' folders, a name with a tab, a line break or a backslash. So does
/// any name `skip` takes (a file still being written). `None`: there is no mirror there.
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
            if UNLISTED.contains(&name.as_str()) || name.contains(['\t', '\n', '\\']) || skip(&name)
            {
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
            ".trash/old.md",
            "sub/.thumbnails/pic.png",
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
}
