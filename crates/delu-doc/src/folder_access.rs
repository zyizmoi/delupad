//! Keeping a top-level folder reachable under the macOS App Sandbox: a sandboxed app may
//! read a folder the user picked only for as long as the process lives, unless it keeps an
//! app-scoped security bookmark for it and resolves that at the next launch.
//!
//! This module is the logic, with no OS call in it: `FolderAccess` is what the platform
//! provides (`apps/delu-pad/src/macos_access.rs` on macOS), and the tests use a mock. Nothing is
//! installed on other platforms or in tools beside the app, so every function here is then a
//! no-op and `folders.json` is read and written as before.

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::top_folders::TopFolderEntry;
use base64::Engine as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What a resolved bookmark names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Where the folder is now (it may have been moved or renamed since the bookmark was made).
    pub path: PathBuf,
    /// The system says the bookmark should be made again; it still resolved.
    pub stale: bool,
}

/// Why a bookmark could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AccessError {
    /// The data is not a bookmark, or the folder it names is gone.
    Invalid,
    /// It resolved, but the system refused the folder (access could not be started).
    Denied,
}

/// The platform's security-scoped bookmarks. `resolve` also starts the access the sandbox
/// needs (`startAccessingSecurityScopedResource`), held until the process ends: a few
/// folders at most, so nothing is balanced with a stop.
pub trait FolderAccess: Send + Sync {
    /// A bookmark for a folder the app can reach now (just picked, or already resolved).
    fn create(&self, dir: &Path) -> Option<Vec<u8>>;
    /// The folder a bookmark names, with access started.
    fn resolve(&self, bookmark: &[u8]) -> Result<Resolved, AccessError>;
    /// True when the process runs inside the App Sandbox: a folder outside its own container
    /// cannot be read until the user picks it, bookmark or not. False by default (other
    /// platforms, unsandboxed builds, tests).
    fn sandboxed(&self) -> bool {
        false
    }
    /// The app's own home folder, where a folder needs no grant: the container when sandboxed. The
    /// user's home folder by default. A test of the sandbox names its own, so where the test's
    /// temporary folders sit (a TMPDIR under the real home, as in a repository checkout) does not
    /// decide whether a folder is "outside".
    fn home(&self) -> Option<PathBuf> {
        dirs::home_dir()
    }
}

static ACCESS: OnceLock<Box<dyn FolderAccess>> = OnceLock::new();

/// Installs the platform's bookmarks, once, before the folders are opened.
pub fn install(access: Box<dyn FolderAccess>) {
    let _ = ACCESS.set(access);
}

/// The installed bookmarks, if the platform has any.
pub fn installed() -> Option<&'static dyn FolderAccess> {
    ACCESS.get().map(|a| a.as_ref())
}

/// What `folders.json` stores for a folder: the bookmark as base64, None when the platform
/// cannot make one.
pub fn remember(access: &dyn FolderAccess, dir: &Path) -> Option<String> {
    access
        .create(dir)
        .filter(|b| !b.is_empty())
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
}

/// How an entry came out of `restore`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Restored {
    /// Nothing to do: no bookmark, or the same folder at the same place.
    Same,
    /// The folder moved, or its bookmark was made again; the entry says so now.
    Updated,
    /// The bookmark does not give the folder back: the user is asked to choose it again.
    NeedsAsk,
    /// A folder the sandboxed app has never been given (`folders.json` came across from the
    /// unsandboxed app with paths and no bookmarks): the user chooses it once.
    FirstGrant,
}

/// Resolves `entry`'s bookmark and starts access to the folder. A moved folder takes its new
/// path, a stale bookmark is replaced by a new one, one that cannot be used leaves the entry
/// as it was and says `NeedsAsk`. An entry without a bookmark (the folder is the app's own, or
/// the sandbox is off) is left alone, except in the sandbox, where a folder outside the app's
/// own home was never granted: `FirstGrant` (the list a migrated `folders.json` brings).
pub fn restore(access: &dyn FolderAccess, entry: &mut TopFolderEntry) -> Restored {
    restore_in(access, entry, access.home().as_deref())
}

/// `restore` with the app's home folder given (the container, when sandboxed).
fn restore_in(
    access: &dyn FolderAccess,
    entry: &mut TopFolderEntry,
    home: Option<&Path>,
) -> Restored {
    let Some(text) = entry.bookmark.as_deref() else {
        let own = home.is_some_and(|h| entry.path.starts_with(h));
        return if access.sandboxed() && !own {
            Restored::FirstGrant
        } else {
            Restored::Same
        };
    };
    let Ok(data) = base64::engine::general_purpose::STANDARD.decode(text) else {
        return Restored::NeedsAsk;
    };
    let Ok(found) = access.resolve(&data) else {
        return Restored::NeedsAsk;
    };
    let mut changed = false;
    if found.path != entry.path {
        entry.path = found.path.clone();
        changed = true;
    }
    if found.stale
        && let Some(fresh) = remember(access, &found.path)
    {
        entry.bookmark = Some(fresh);
        changed = true;
    }
    if changed {
        Restored::Updated
    } else {
        Restored::Same
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Bookmarks are the folder's path in bytes; `gone` and `denied` stand for the system's refusals.
    #[derive(Default)]
    struct Mock {
        moved_to: Option<PathBuf>,
        stale: bool,
        gone: bool,
        denied: bool,
        made: Mutex<Vec<PathBuf>>,
    }

    impl FolderAccess for Mock {
        fn create(&self, dir: &Path) -> Option<Vec<u8>> {
            self.made.lock().unwrap().push(dir.to_path_buf());
            Some(format!("fresh:{}", dir.display()).into_bytes())
        }
        fn resolve(&self, bookmark: &[u8]) -> Result<Resolved, AccessError> {
            if self.gone {
                return Err(AccessError::Invalid);
            }
            if self.denied {
                return Err(AccessError::Denied);
            }
            let text = String::from_utf8_lossy(bookmark);
            let path = self
                .moved_to
                .clone()
                .unwrap_or_else(|| PathBuf::from(text.trim_start_matches("fresh:").to_string()));
            Ok(Resolved {
                path,
                stale: self.stale,
            })
        }
    }

    fn entry(path: &str, bookmark: Option<&[u8]>) -> TopFolderEntry {
        TopFolderEntry {
            key: "k".into(),
            path: PathBuf::from(path),
            bookmark: bookmark.map(|b| base64::engine::general_purpose::STANDARD.encode(b)),
            added: 0,
        }
    }

    #[test]
    fn a_picked_folder_is_stored_as_base64() {
        let m = Mock::default();
        let s = remember(&m, Path::new("/a/notes")).unwrap();
        let back = base64::engine::general_purpose::STANDARD.decode(s).unwrap();
        assert_eq!(back, b"fresh:/a/notes");
    }

    #[test]
    fn no_bookmark_data_stores_nothing() {
        struct Empty;
        impl FolderAccess for Empty {
            fn create(&self, _: &Path) -> Option<Vec<u8>> {
                Some(Vec::new())
            }
            fn resolve(&self, _: &[u8]) -> Result<Resolved, AccessError> {
                Err(AccessError::Invalid)
            }
        }
        assert_eq!(remember(&Empty, Path::new("/a")), None);
    }

    #[test]
    fn an_entry_without_a_bookmark_is_left_alone() {
        let mut e = entry("/a/notes", None);
        assert_eq!(restore(&Mock::default(), &mut e), Restored::Same);
        assert_eq!(e.path, PathBuf::from("/a/notes"));
        assert_eq!(e.bookmark, None);
    }

    /// A sandboxed app that finds a path with no bookmark, outside its container, asks once; its
    /// own container's folders (the default library) and an unsandboxed run are left alone.
    #[test]
    fn migrated_entries_without_bookmarks_ask_once_in_the_sandbox() {
        struct Boxed;
        impl FolderAccess for Boxed {
            fn create(&self, _: &Path) -> Option<Vec<u8>> {
                None
            }
            fn resolve(&self, _: &[u8]) -> Result<Resolved, AccessError> {
                Err(AccessError::Invalid)
            }
            fn sandboxed(&self) -> bool {
                true
            }
        }
        let home = Path::new("/c/Data");
        let mut old = entry("/Users/me/Documents/Delu Notes", None);
        assert_eq!(
            restore_in(&Boxed, &mut old, Some(home)),
            Restored::FirstGrant
        );
        assert_eq!(old.path, PathBuf::from("/Users/me/Documents/Delu Notes"));
        let mut own = entry("/c/Data/Documents/Delu Notes", None);
        assert_eq!(restore_in(&Boxed, &mut own, Some(home)), Restored::Same);
        let mut plain = entry("/Users/me/Documents/Delu Notes", None);
        assert_eq!(
            restore_in(&Mock::default(), &mut plain, Some(home)),
            Restored::Same,
            "not sandboxed"
        );
    }

    #[test]
    fn a_good_bookmark_changes_nothing() {
        let mut e = entry("/a/notes", Some(b"/a/notes"));
        let before = e.bookmark.clone();
        let m = Mock::default();
        assert_eq!(restore(&m, &mut e), Restored::Same);
        assert_eq!(e.bookmark, before);
        assert!(m.made.lock().unwrap().is_empty());
    }

    #[test]
    fn a_moved_folder_takes_its_new_path() {
        let mut e = entry("/a/notes", Some(b"/a/notes"));
        let m = Mock {
            moved_to: Some(PathBuf::from("/b/notes")),
            ..Default::default()
        };
        assert_eq!(restore(&m, &mut e), Restored::Updated);
        assert_eq!(e.path, PathBuf::from("/b/notes"));
    }

    #[test]
    fn a_stale_bookmark_is_made_again_from_the_resolved_folder() {
        let mut e = entry("/a/notes", Some(b"/a/notes"));
        let m = Mock {
            stale: true,
            ..Default::default()
        };
        assert_eq!(restore(&m, &mut e), Restored::Updated);
        assert_eq!(*m.made.lock().unwrap(), vec![PathBuf::from("/a/notes")]);
        let new = base64::engine::general_purpose::STANDARD
            .decode(e.bookmark.unwrap())
            .unwrap();
        assert_eq!(new, b"fresh:/a/notes");
    }

    #[test]
    fn a_bookmark_the_system_refuses_asks_again_and_keeps_the_entry() {
        for m in [
            Mock {
                gone: true,
                ..Default::default()
            },
            Mock {
                denied: true,
                ..Default::default()
            },
        ] {
            let mut e = entry("/a/notes", Some(b"/a/notes"));
            let before = (e.path.clone(), e.bookmark.clone());
            assert_eq!(restore(&m, &mut e), Restored::NeedsAsk);
            assert_eq!((e.path.clone(), e.bookmark.clone()), before);
        }
    }

    #[test]
    fn damaged_stored_text_asks_again() {
        let mut e = entry("/a/notes", None);
        e.bookmark = Some("not base64 !!".into());
        assert_eq!(restore(&Mock::default(), &mut e), Restored::NeedsAsk);
    }
}
