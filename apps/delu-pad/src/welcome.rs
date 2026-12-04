//! Bundled first-launch library; existing libraries are never reseeded.
#[cfg(not(target_family = "wasm"))]
use delu_doc::vfs as fs;
#[cfg(not(target_family = "wasm"))]
use delu_doc::vfs::PathExt as _;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

// The notes are core's (`delu guide import` brings them too).
#[cfg(not(target_family = "wasm"))]
use delu_doc::welcome::FILES;

/// Any entry but the lock file means an existing library, even if all
/// documents were deleted (`.delu/library/` keeps its index); a pending directory is
/// a first launch to finish. Other hidden files (`.DS_Store`) are not a library.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn seeded(root: &Path) -> std::io::Result<bool> {
    if root.join(PENDING).fs_exists() {
        return Ok(false);
    }
    let calm = root.join(crate::store::INTERNAL);
    let internal = calm.fs_is_dir()
        && fs::read_dir(&calm)?.any(|e| e.map_or(true, |e| e.file_name() != ".lock"));
    Ok(internal
        || fs::read_dir(root)?.any(|e| {
            e.map_or(true, |e| {
                let n = e.file_name().to_string_lossy().into_owned();
                !n.starts_with('.') || n == crate::store::ASSETS
            })
        }))
}

/// Where a first launch stages the library before publishing it.
#[cfg(not(target_family = "wasm"))]
const PENDING: &str = ".welcome-pending";

/// The welcome notes into a new library at `root`; an existing library is left as it is.
#[cfg(not(target_family = "wasm"))]
pub fn initialize(root: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(root)?;
    if seeded(root)? {
        return Ok(());
    }
    // Copies of the app may share a library: two started together on a new
    // one seed it in turn. Released when `lock` drops.
    let calm = root.join(crate::store::INTERNAL);
    fs::create_dir_all(&calm)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(calm.join(".lock"))?;
    lock.lock()?;
    if seeded(root)? {
        return Ok(());
    }
    let pending = root.join(PENDING);
    // A first launch resumed starts the staging again.
    if pending.fs_exists() {
        fs::remove_dir_all(&pending)?;
    }
    fs::create_dir_all(&pending)?;
    // Stage the complete library (notes, order, metadata) before publishing. The
    // pending directory lets a failed first launch resume without mistaking it for
    // an existing library.
    {
        let mut store = crate::store::Store::open_at(pending.clone())?;
        store.seed_welcome(FILES)?;
    }
    // Published top level first, `.delu/library/` (the metadata, then the format)
    // last: an interrupted launch is still pending, never a library missing its notes.
    // INTERNAL is `.delu/library`: its first part is the one top-level name that is not published as a note.
    let hidden = crate::store::INTERNAL
        .split('/')
        .next()
        .unwrap_or(crate::store::INTERNAL);
    let mut names: Vec<_> = fs::read_dir(&pending)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|e| e.file_name())
        .collect();
    names.sort_by_key(|n| *n == *hidden);
    for name in names {
        if name == *hidden {
            let staged = pending.join(crate::store::INTERNAL);
            let mut inner: Vec<_> = fs::read_dir(&staged)?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .map(|e| e.file_name())
                .collect();
            inner.sort_by_key(|n| n == "format.json");
            for n in inner {
                let dest = calm.join(&n);
                if !dest.fs_exists() {
                    fs::rename(staged.join(&n), dest)?;
                }
            }
            continue;
        }
        let dest = root.join(&name);
        if !dest.fs_exists() {
            fs::rename(pending.join(&name), dest)?;
        }
    }
    fs::remove_dir_all(pending)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use delu_doc::vfs::PathExt as _;

    /// The note files under `root`, folders included.
    fn docs(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in delu_doc::vfs::read_dir(root).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if p.fs_is_dir() {
                out.extend(docs(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    /// Every note and file under `dir` with its contents.
    fn tree(dir: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        for e in delu_doc::vfs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.fs_is_dir() {
                out.extend(tree(&p));
            } else if p.file_name().unwrap() != ".lock" {
                out.insert(p.clone(), delu_doc::vfs::read(&p).unwrap());
            }
        }
        out
    }

    /// Welcome notes go only into an empty folder: an existing library, even one whose
    /// documents were all deleted, is never refilled or overwritten.
    #[test]
    fn existing_library_is_never_reseeded() {
        let root = delu_doc::vfs::temp_dir().join(format!("delu-welcome-{}", uuid::Uuid::new_v4()));
        super::initialize(&root).unwrap();
        let first = docs(&root)[0].clone();
        delu_doc::vfs::write(&first, "mine").unwrap();
        super::initialize(&root).unwrap();
        assert_eq!(delu_doc::vfs::read_to_string(&first).unwrap(), "mine");
        // Every note and folder deleted: `.delu/library/` still says it is a library.
        for e in delu_doc::vfs::read_dir(&root).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().unwrap().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.fs_is_dir() {
                delu_doc::vfs::remove_dir_all(p).unwrap();
            } else {
                delu_doc::vfs::remove_file(p).unwrap();
            }
        }
        super::initialize(&root).unwrap();
        assert_eq!(docs(&root).len(), 0);
        delu_doc::vfs::remove_dir_all(&root).unwrap();
    }

    /// The seeded library opens as it is, nothing upgraded or written again in its
    /// metadata: every note listed, Welcome first.
    #[test]
    fn seeded_library_opens_with_its_folders_and_links() {
        let root =
            delu_doc::vfs::temp_dir().join(format!("delu-welcome-open-{}", uuid::Uuid::new_v4()));
        super::initialize(&root).unwrap();
        let calm = root.join(crate::store::INTERNAL);
        let shared = || {
            (
                tree(&calm.join("meta")),
                delu_doc::vfs::read(calm.join("format.json")).unwrap(),
            )
        };
        let before = shared();
        let mut store = crate::store::Store::open_at(root.clone()).unwrap();
        let list = store.list();
        assert!(store.warnings.is_empty(), "{:?}", store.warnings);
        assert!(
            shared() == before,
            "opening the seeded library rewrote its metadata"
        );
        let mut top: Vec<_> = list.iter().filter(|e| e.meta.parent.is_none()).collect();
        top.sort_by_key(|e| e.meta.top_order);
        assert_eq!(top[0].title, "Welcome to Delu Pad");
        let notes: Vec<_> = list.iter().filter(|e| e.meta.folder.is_none()).collect();
        assert_eq!(notes.len(), delu_doc::welcome::FILES.len());
        assert!(!root.join(super::PENDING).fs_exists());
        delu_doc::vfs::remove_dir_all(&root).unwrap();
    }

    /// Copies launched together on a new library: one seeds it, none fails.
    #[test]
    fn simultaneous_first_launches() {
        let root = delu_doc::vfs::temp_dir().join(format!("delu-welcome-{}", uuid::Uuid::new_v4()));
        let runs: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || super::initialize(&root))
            })
            .collect();
        for r in runs {
            r.join().unwrap().unwrap();
        }
        let count = delu_doc::welcome::FILES.len();
        assert!(count > 0);
        assert_eq!(docs(&root).len(), count);
        assert!(!root.join(super::PENDING).fs_exists());
        // A library with content is never reseeded.
        for p in docs(&root) {
            delu_doc::vfs::remove_file(p).unwrap();
        }
        super::initialize(&root).unwrap();
        assert_eq!(docs(&root).len(), 0);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }
}
