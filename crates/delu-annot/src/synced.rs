//! Which files of a library are shared: the one list of what never leaves a device, kept by Delu
//! Sync, built-in git sync and the `.gitignore` written for git run by hand
//! (sync-protocol section 1).
//!
//! The person's own files all travel. Under a `.delu/` folder, where Delupad keeps its own, it is
//! an allow list: only what is named here travels. Where the app's settings folder lies inside the
//! library (Android, `DELU_HOME`), `.delu/library/` also holds the preferences and the sync state
//! itself, so a state file added later stays on its device until someone names it here.

use std::fmt::Write as _;

/// Names never shared, wherever they are: a half-written file of ours.
const HALF_WRITTEN: [&str; 2] = [".delu-tmp-*", "*.delu-part"];

/// Names never shared under `.delu/`, at any depth, whatever folder they are in: a damaged file
/// set aside, a half-written one, an old form of a device's metadata, the version before that is kept
/// beside a metadata file, and the system's litter.
const LITTER: [&str; 6] = [
    "*.corrupt-*",
    "*.tmp",
    "*.json.single",
    "*.json.bak",
    ".DS_Store",
    "Thumbs.db",
];

/// What travels at the top of a `.delu/` folder: the format epoch, and the person's folder order
/// with any copy a clash left of it.
const TOP_FILES: [&str; 2] = ["format.json", "folder-order*"];

/// The folders of `.delu/` that travel whole: comment logs, what was decided in Graph, half-typed
/// replies, voice transcripts, logs set aside, and the marks of repairs made to a log.
const FOLDERS: [&str; 6] = [
    "annotations",
    "graph",
    "drafts",
    "voice",
    "orphaned",
    "repairs",
];

// The two lists below are also the `.gitignore` of a new library, which is written once and never
// rewritten: a name added here stays ignored by git in the libraries made before it.

/// The files of `.delu/library/` that travel.
const LIBRARY_FILES: [&str; 2] = ["format.json", ".gitignore"];

/// The folders of `.delu/library/` that travel: each device's metadata, the trashed notes and the
/// themes.
const LIBRARY_FOLDERS: [&str; 3] = ["meta", "trash", "themes"];

/// The index of the trashed notes, in `trash/`, is each device's own.
const TRASH_INDEX: &str = "index.json*";

/// Whether `name` is what `pattern` says: a name, or one with a `*` at its start, its end or both.
fn named(pattern: &str, name: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(rest), Some(_)) => name.contains(rest.trim_end_matches('*')),
        (Some(end), None) => name.ends_with(end),
        (None, Some(start)) => name.starts_with(start),
        (None, None) => name == pattern,
    }
}

fn any_named(patterns: &[&str], name: &str) -> bool {
    patterns.iter().any(|p| named(p, name))
}

/// Whether `path` (relative to the library, `/` separators) is shared with the person's other
/// devices.
///
/// ```
/// use delu_annot::is_synced;
/// assert!(is_synced("Essays/Plan.md") && is_synced(".delu/annotations/01ABC.jsonl"));
/// assert!(!is_synced(".delu/library/delu-sync.json"));
/// assert!(!is_synced(".delu/library/a-state-file-added-next-year"));
/// ```
#[must_use]
pub fn is_synced(path: &str) -> bool {
    // A repository and a thumbnail belong to the device they are on, like a half-written file.
    let local = |s: &str| s == ".git" || any_named(&HALF_WRITTEN, s);
    if path.split('/').any(local) || path.starts_with(".assets/thumbs/") {
        return false;
    }
    path.strip_prefix(".delu/")
        .or_else(|| path.split_once("/.delu/").map(|(_, rest)| rest))
        .is_none_or(travels_from_delu)
}

/// Whether the file at `rest` under a `.delu/` folder travels.
fn travels_from_delu(rest: &str) -> bool {
    if rest.split('/').any(|s| any_named(&LITTER, s)) {
        return false;
    }
    match rest.split_once('/') {
        None => any_named(&TOP_FILES, rest),
        Some(("library", rest)) => travels_from_library(rest),
        Some((folder, _)) => FOLDERS.contains(&folder),
    }
}

/// The same for `.delu/library/`.
fn travels_from_library(rest: &str) -> bool {
    match rest.split_once('/') {
        None => LIBRARY_FILES.contains(&rest),
        Some(("trash", file)) => !named(TRASH_INDEX, file),
        Some((folder, _)) => LIBRARY_FOLDERS.contains(&folder),
    }
}

/// The text of `.delu/library/.gitignore`, written once when a library is made: the same rule in
/// git's words, so a library that is already in git (an Obsidian one) keeps this computer's files
/// out of it without a rule of its own.
///
/// ```
/// let text = delu_annot::library_gitignore();
/// assert!(text.lines().any(|line| line == "/*"));
/// assert!(text.lines().any(|line| line == "!/meta/"));
/// ```
#[must_use]
pub fn library_gitignore() -> String {
    let mut text = String::from(
        "# Delupad: only what your devices share goes into git; the rest here is this computer's\n/*\n",
    );
    // Writing to a string cannot fail.
    for file in LIBRARY_FILES {
        let _ = writeln!(text, "!/{file}");
    }
    for folder in LIBRARY_FOLDERS {
        let _ = writeln!(text, "!/{folder}/");
    }
    let _ = writeln!(text, "/trash/{TRASH_INDEX}");
    for name in HALF_WRITTEN.iter().chain(&LITTER) {
        let _ = writeln!(text, "{name}");
    }
    text
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::is_synced;

    #[test]
    fn what_travels() {
        for path in [
            "a.md",
            "Essays/pic.png",
            ".assets/pic.png",
            ".gitattributes",
            ".delu/format.json",
            ".delu/folder-order",
            ".delu/annotations/01ABC.jsonl",
            ".delu/graph/relations.jsonl",
            ".delu/graph/places.json",
            ".delu/drafts/01ABC.json",
            ".delu/voice/log.jsonl",
            ".delu/library/format.json",
            ".delu/library/meta/dev1/07.json",
            ".delu/library/trash/9f2.md",
            ".delu/library/themes/mine.json",
            "nested/.delu/annotations/01ABC.jsonl",
        ] {
            assert!(is_synced(path), "{path} should travel");
        }
    }

    #[test]
    fn what_never_travels() {
        for path in [
            // The settings folder where it lies inside the library (Android, DELU_HOME).
            ".delu/library/delu-sync.json",
            ".delu/library/delu-sync.json.bad",
            ".delu/library/delu-sync-state/state/01VAULT",
            ".delu/library/delu-sync-state/journal/01VAULT/seq",
            ".delu/library/preferences.json",
            ".delu/library/shortcuts.json",
            ".delu/library/emoji.json",
            ".delu/library/settings.json",
            ".delu/library/delu-ai-offs.json",
            ".delu/library/graph/abc/vectors.bin",
            // What a device works out for itself.
            ".delu/library/index.json",
            ".delu/library/.lock",
            ".delu/library/history/9f2/1.xml",
            ".delu/library/local/dev1/files.json",
            ".delu/library/trash/index.json.v5",
            ".delu/library/meta/dev1.tmp/07.json",
            ".delu/library/meta/dev1.json.single",
            ".delu/library/meta/dev1/07.json.bak",
            ".delu/identity.jsonl",
            ".delu/move-records.jsonl",
            ".delu/move-journal.json",
            ".delu/pending/01ABC.txt",
            ".delu/library/themes/.DS_Store",
            ".delu/library/meta/dev1/07.json.tmp",
            ".delu/annotations/01ABC.jsonl.corrupt-1",
            "nested/.delu/library/delu-sync.json",
            // Elsewhere.
            ".git/config",
            "a/.delu-tmp-12-0",
            "a/b.md.delu-part",
            ".assets/thumbs/x.png",
        ] {
            assert!(!is_synced(path), "{path} should stay");
        }
    }

    proptest! {
        /// A file the app starts keeping tomorrow stays on its device without anyone
        /// remembering to add it to a list.
        #[test]
        fn a_new_state_file_stays(name in "[a-z][a-z0-9._-]{0,24}", folder in "[a-z][a-z-]{0,12}") {
            prop_assume!(!matches!(name.as_str(), "format.json"));
            prop_assume!(!matches!(folder.as_str(), "meta" | "trash" | "themes"));
            let top = format!(".delu/library/{name}");
            let deeper = format!(".delu/library/{folder}/{name}");
            prop_assert!(!is_synced(&top) && !is_synced(&deeper));
        }
    }
}
