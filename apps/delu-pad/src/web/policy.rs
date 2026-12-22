//! The web storage's decisions, apart from the browser calls (src/web/storage.rs) so the host
//! test run checks them (delu_sync/mod.rs includes this file under `cfg(test)`).
#![cfg_attr(
    test,
    allow(
        dead_code,
        reason = "the host test build compiles this file without its web caller"
    )
)]

use std::path::Path;

/// How the library root is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// In the browser's private storage.
    Browser,
    /// In a real folder the tab may write now.
    Folder,
    /// In a real folder the browser wants a click to open again.
    FolderAwaitingPermission,
}

/// Where one change goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// The browser's private copy.
    Browser,
    /// The linked folder.
    Folder,
    /// Kept in the tab until the folder is allowed again: written to the browser copy it would
    /// be hidden behind the folder after a reconnect, and later overwritten.
    Hold,
}

/// Where a change to `path` is saved.
pub(crate) fn route(path: &Path, root: &Path, mode: Mode) -> Route {
    if !path.starts_with(root) {
        return Route::Browser;
    }
    match mode {
        Mode::Browser => Route::Browser,
        Mode::Folder => Route::Folder,
        Mode::FolderAwaitingPermission => Route::Hold,
    }
}

/// Whether the browser copy of the library root is left alone (not loaded, not overwritten by a
/// whole save): whenever a folder holds the root, even one waiting for permission. The browser
/// copy is older than the folder then, and showing it would let edits land where the folder
/// later hides them.
pub(crate) fn browser_copy_shadowed(mode: Mode) -> bool {
    mode != Mode::Browser
}

/// Whether the page may reload now without losing edits: nothing waits to be saved and nothing
/// is held for a folder.
pub(crate) fn may_reload(unsaved: bool, held: usize) -> bool {
    !unsaved && held == 0
}

/// Whether a changed path holds the person's own work: a note or folder of the library at
/// `root`, none of the app's own files in a dot folder or outside it. A tab that does not save
/// reloads to take over only while it holds none.
pub(crate) fn person_words(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| {
        !rel.as_os_str().is_empty()
            && !rel
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    })
}

/// A path read back from storage or a served bundle, used only when it stays inside the library:
/// no empty, `.` or `..` segment, not absolute, no backslash.
pub(crate) fn safe_rel(rel: &str) -> bool {
    delu_ports::VaultPath::new(rel).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_awaiting_permission_holds_root_edits_and_shadows_the_browser_copy() {
        let root = Path::new("/Lib");
        let note = Path::new("/Lib/Monday.md");
        let prefs = Path::new("/.config/prefs.json");
        assert_eq!(
            route(note, root, Mode::FolderAwaitingPermission),
            Route::Hold
        );
        assert_eq!(
            route(prefs, root, Mode::FolderAwaitingPermission),
            Route::Browser
        );
        assert_eq!(route(note, root, Mode::Folder), Route::Folder);
        assert_eq!(route(note, root, Mode::Browser), Route::Browser);
        assert!(browser_copy_shadowed(Mode::FolderAwaitingPermission));
        assert!(browser_copy_shadowed(Mode::Folder));
        assert!(!browser_copy_shadowed(Mode::Browser));
    }

    #[test]
    fn reload_waits_for_unsaved_and_held_edits() {
        assert!(may_reload(false, 0));
        assert!(!may_reload(true, 0));
        assert!(!may_reload(false, 2));
    }

    #[test]
    fn only_notes_and_folders_are_the_persons_words() {
        let root = Path::new("/Lib");
        for theirs in ["/Lib/Monday.md", "/Lib/Essays/Ferry.md", "/Lib/New folder"] {
            assert!(person_words(Path::new(theirs), root), "{theirs}");
        }
        for ours in [
            "/Lib",
            "/Lib/.delu/library/meta/a.json",
            "/Lib/Essays/.delu/x",
            "/Lib/.web/times",
            "/.config/prefs.json",
            "/Other/Monday.md",
        ] {
            assert!(!person_words(Path::new(ours), root), "{ours}");
        }
    }

    #[test]
    fn only_paths_inside_the_library_are_safe() {
        assert!(safe_rel("a/b.md"));
        assert!(safe_rel(".delu/x"));
        for bad in ["", "/x", "a//b", "a/../b", "..", "a\\b", "./a", "a/"] {
            assert!(!safe_rel(bad), "{bad}");
        }
    }
}
