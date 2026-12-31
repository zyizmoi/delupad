//! What the macOS App Sandbox changes about where folders are (docs/architecture/SANDBOX.md):
//! `$HOME` is the app's container, so `Documents` under it is not the person's Documents, and a
//! folder outside it is written only where the person picked one in the system's panel. Other
//! builds and systems have no sandbox here.

use std::path::{Path, PathBuf};

use crate::settings::tr;
use crate::store::{DEFAULT_NAME, DEFAULT_PARENT_NAME, Store};

/// The two homes of a sandboxed run.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(any(test, target_os = "macos")),
    allow(dead_code, reason = "only a Mac build is ever sandboxed")
)]
pub(crate) struct Sandbox {
    /// The app's own home: what `$HOME` says.
    pub container: PathBuf,
    /// The person's home, from the system's user record.
    pub home: PathBuf,
}

impl Sandbox {
    /// The person's real Documents.
    pub(crate) fn documents(&self) -> PathBuf {
        self.home.join("Documents")
    }
}

#[cfg(test)]
thread_local! {
    static TEST: std::cell::RefCell<Option<Sandbox>> = const { std::cell::RefCell::new(None) };
}

/// Stands in for the sandbox in this test's thread.
#[cfg(test)]
pub(crate) fn set_for_test(sandbox: Option<Sandbox>) {
    TEST.with(|t| *t.borrow_mut() = sandbox);
}

/// The sandbox this run is in, if any.
pub(crate) fn current() -> Option<Sandbox> {
    #[cfg(test)]
    return TEST.with(|t| t.borrow().clone());
    #[cfg(all(not(test), target_os = "macos"))]
    {
        delu_doc::folder_access::installed().filter(|a| a.sandboxed())?;
        Some(Sandbox {
            container: dirs::home_dir()?,
            home: crate::macos_access::real_home()?,
        })
    }
    #[cfg(all(not(test), not(target_os = "macos")))]
    None
}

/// The home a path is shortened against: the person's own, sandboxed or not.
pub(crate) fn user_home() -> Option<PathBuf> {
    current().map(|s| s.home).or_else(dirs::home_dir)
}

/// What a folder in the app's own storage is called: no path there means anything to a person.
pub(crate) fn inside_words(path: &Path) -> Option<&'static str> {
    path.starts_with(current()?.container)
        .then(|| tr("Delupad 内", "Inside Delupad"))
}

/// Where the notes go for the folder picked in the panel that stood in `documents`: Documents
/// itself gets the default library; a notes folder is used as it is and a `Delupad` folder is
/// not nested in another; any other folder holds a new notes folder, as "Choose another
/// place…" makes one. A stranger's folder is never adopted (`Store::notes_in`).
pub(crate) fn notes_root(picked: &Path, documents: &Path) -> PathBuf {
    if crate::phone_notes::real(picked) == crate::phone_notes::real(documents) {
        return Store::default_in(picked);
    }
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|n| n == name);
    let notes_of_ours = named(picked, DEFAULT_NAME)
        && picked
            .parent()
            .is_some_and(|p| named(p, DEFAULT_PARENT_NAME));
    if notes_of_ours || Store::is_library(picked) {
        picked.to_path_buf()
    } else {
        Store::notes_in(picked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_folder_is_never_nested() {
        let docs = delu_doc::test_dir::test_dir("delu-sandbox-docs");
        let notes = docs.join("Delupad").join("notes");
        assert_eq!(notes_root(&docs, &docs), notes, "Documents");
        std::fs::create_dir_all(&notes).unwrap();
        assert_eq!(
            notes_root(&docs.join("Delupad"), &docs),
            docs.join("Delupad/notes 2")
        );
        assert_eq!(notes_root(&notes, &docs), notes, "the notes folder");
        let ours = notes.join(crate::store::INTERNAL);
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::write(ours.join("format.json"), "{}").unwrap();
        assert_eq!(notes_root(&docs.join("Delupad"), &docs), notes, "ours");
        assert_eq!(notes_root(&docs, &docs), notes);
        let other = docs.join("Writing");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(notes_root(&other, &docs), other.join("notes"));
        let _ = std::fs::remove_dir_all(docs);
    }
}
