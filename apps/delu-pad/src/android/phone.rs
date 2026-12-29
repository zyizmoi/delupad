//! What a new person's folder needs of Android (`crate::phone_notes`): the folder made with no
//! permission, the picker's starting place, and a chosen folder taken into its mirror. Every
//! function that reads a folder blocks: call it off the UI thread.

use std::path::{Path, PathBuf};

use super::{mirror, saf, saved_trees};
use crate::phone_notes::{LinkError, Opened, inside_dir, real, start_folder, tree_words};

pub(crate) use super::rescan_shared as retry;

/// Makes `Documents/Delupad/notes`; false where the app may not.
pub(crate) fn make_notes_folder() -> bool {
    saf::make_notes_folder()
}

/// Android 8 to 10, where no folder can be made without a permission.
pub(crate) fn old_android() -> bool {
    saf::old_android()
}

/// Where the next folder picker opens.
pub(crate) fn start_picker_at(uri: &str) {
    saf::start_picker_at(uri);
}

pub(crate) fn inside_library() -> PathBuf {
    inside_dir(&super::files_dir())
}

/// What the first page calls the library at `dir`, if it is the app's own or a mirror.
pub(crate) fn folder_place(dir: &Path) -> Option<String> {
    if real(dir) == real(&inside_library()) {
        return Some("Delupad".to_owned());
    }
    let trees = saved_trees();
    let entry = trees.iter().find(|e| real(&e.mirror) == real(dir))?;
    tree_words(&entry.tree)
}

/// The first page's folder, taken. `listed` hears the number of notes before they are copied.
pub(crate) fn open(tree: &str, listed: impl FnOnce(usize)) -> Result<Opened, LinkError> {
    take(tree, true, listed)
}

fn is_note(rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// A picked folder into a mirror of its own, or into the one it has. Picked again, the record of
/// the last sync is dropped first, so the two sides are joined and nothing is removed. It is
/// remembered only once it has been read. Only the first page's folder is given the tutorial
/// note (`tutorial`): a folder added later is left as it is.
pub(super) fn take(
    tree: &str,
    tutorial: bool,
    listed: impl FnOnce(usize),
) -> Result<Opened, LinkError> {
    let _held = super::scan_lock();
    let unreadable = |e: anyhow::Error| {
        log::warn!("android: cannot read the picked folder: {e:#}");
        LinkError::Unreadable
    };
    let trees = saved_trees();
    let entry = match trees.iter().find(|e| e.tree == tree) {
        Some(e) => e.clone(),
        None => {
            let name = saf::name(tree).unwrap_or_else(|_| "Shared folder".to_owned());
            mirror::Entry {
                tree: tree.to_owned(),
                mirror: mirror::new_mirror(&trees, &super::files_dir(), tree, &name),
            }
        }
    };
    // A folder that cannot be listed is never read as empty: it is not taken.
    let listing = saf::list(tree).map_err(unreadable)?;
    let files = listing.len();
    listed(listing.keys().filter(|rel| is_note(rel)).count());
    saf::forget(&entry.mirror).map_err(unreadable)?;
    let tour = if tutorial {
        start_folder(&entry.mirror, files)
            .inspect_err(|e| log::warn!("android: could not add the tutorial note: {e:#}"))
            .unwrap_or_default()
    } else {
        None
    };
    super::rescan_one(&entry).map_err(unreadable)?;
    let mut trees = saved_trees();
    if !trees.iter().any(|e| e.tree == tree) {
        trees.push(entry.clone());
        if !super::save_trees(&trees) {
            return Err(LinkError::Unreadable);
        }
    }
    Ok(Opened {
        mirror: entry.mirror,
        tour,
    })
}

/// Gives the library whose mirror is `mirror` the folder `tree`: the folder chosen again, another
/// one, or the first for a library inside the app. The library stays where it is. The first sync
/// only adds, and one cut short goes on at the next open, so the list is saved before it.
pub(crate) fn link(mirror: &Path, tree: &str) -> Result<(), LinkError> {
    let _held = super::scan_lock();
    let entries = mirror::repoint(&saved_trees(), mirror, tree).ok_or(LinkError::Taken)?;
    let unreadable = |e: anyhow::Error| {
        log::warn!("android: cannot read the chosen folder: {e:#}");
        LinkError::Unreadable
    };
    saf::list(tree).map_err(unreadable)?;
    // The record goes before the tree does: a new tree read against the old record would take
    // what it lacks for deleted.
    saf::forget(mirror).map_err(unreadable)?;
    if !super::save_trees(&entries) {
        return Err(LinkError::Unreadable);
    }
    // What an earlier folder left to say no longer holds.
    crate::phone_notes::report(mirror, "", Some(true), 0, 0);
    let Some(entry) = entries.iter().find(|e| real(&e.mirror) == real(mirror)) else {
        return Ok(());
    };
    // Taken either way: what did not go is told by the line above the note.
    if let Err(e) = super::rescan_one(entry) {
        log::warn!("android: the first sync of the chosen folder: {e:#}");
    }
    Ok(())
}
