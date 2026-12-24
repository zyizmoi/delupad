//! Which files of a library travel: sync-protocol section 1, and the one list of what never does.

/// Whether `path` (relative to the library, `/` separators) is part of the synced set.
///
/// The person's own files all travel. Under a `.delu/` folder, where Delupad keeps its own, it is
/// an allow list: only what is named here travels. Where the app's settings folder lies inside the
/// library (Android, `DELU_HOME`), `.delu/library/` also holds the preferences and the sync state
/// itself, so a state file added later stays on its device until someone names it here.
///
/// ```
/// use delu_sync::is_synced;
/// assert!(is_synced("Essays/Plan.md") && is_synced(".delu/annotations/01ABC.jsonl"));
/// assert!(!is_synced(".delu/library/delu-sync.json"));
/// assert!(!is_synced(".delu/library/a-state-file-added-next-year"));
/// ```
#[must_use]
pub fn is_synced(path: &str) -> bool {
    // A repository, a half-written file of ours and a thumbnail belong to the device they are on.
    let local = |s: &str| s == ".git" || s.starts_with(".delu-tmp-") || s.ends_with(".delu-part");
    if path.split('/').any(local) || path.starts_with(".assets/thumbs/") {
        return false;
    }
    path.strip_prefix(".delu/")
        .or_else(|| path.split_once("/.delu/").map(|(_, rest)| rest))
        .is_none_or(travels_from_delu)
}

/// Whether the file at `rest` under a `.delu/` folder travels.
fn travels_from_delu(rest: &str) -> bool {
    if rest
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains(".corrupt-"))
    {
        return false;
    }
    match rest.split_once('/') {
        // The format epoch, and the person's folder order with any copy a clash left of it.
        None => rest == "format.json" || rest.starts_with("folder-order"),
        // Comment logs, what was decided in Graph, half-typed replies, voice transcripts, logs set
        // aside, and the marks of repairs made to a log.
        Some(("annotations" | "graph" | "drafts" | "voice" | "orphaned" | "repairs", _)) => true,
        Some(("library", rest)) => travels_from_library(rest),
        Some(_) => false,
    }
}

/// The same for `.delu/library/`.
fn travels_from_library(rest: &str) -> bool {
    match rest.split_once('/') {
        None => matches!(rest, "format.json" | ".gitignore"),
        // Each device's metadata, without its half-written forms.
        Some(("meta", file)) => !file.contains(".tmp/") && !file.ends_with(".json.single"),
        // The trashed notes; the index of them is each device's.
        Some(("trash", file)) => !file.starts_with("index.json"),
        Some(("themes", _)) => true,
        Some(_) => false,
    }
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
            ".delu/identity.jsonl",
            ".delu/move-records.jsonl",
            ".delu/move-journal.json",
            ".delu/pending/01ABC.txt",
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
