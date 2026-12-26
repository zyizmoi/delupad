//! Which rule applies to a file, and the names and settings that go with the rules.

/// How two diverged copies of a file are reconciled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MergeStrategy {
    /// A note: block-aware three-way merge ([`merge_markdown`](crate::merge_markdown)).
    Markdown3Way,
    /// An annotation log: union of lines by event id
    /// ([`merge_annotation_logs`](crate::merge_annotation_logs)).
    JsonlUnion,
    /// `.delu/format.json`: keep the larger epoch ([`merge_format_files`](crate::merge_format_files)).
    EpochMax,
    /// `.delu/library/format.json`: one whole copy wins, the newer layout, else the synced one.
    LibraryMarker,
    /// One device's library metadata under `.delu/library/meta/`: for each item and field the
    /// later stamp.
    StampedUnion,
    /// `.delu/graph/places.json` and `.delu/folder-order`: the entries of both.
    EntryUnion,
    /// A file that is derived, or that its own device writes again: the synced one.
    TakeTheirs,
    /// Anything else: both sides are kept, as a clash pair in a text file and as a second
    /// file for the rest, and for Delupad's own files under `.delu/`.
    ConflictCopy,
}

const LIBRARY_MARKER: &str = ".delu/library/format.json";

/// Whether `path` is one of Delupad's own files, under a `.delu/` folder: a program reads
/// them, so clash markers inside one would break it.
pub(crate) fn is_own_file(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| part == ".delu")
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Picks the merge strategy for a vault-relative path.
///
/// `.md` files merge three-way, `.jsonl` files under `.delu/annotations/` are unioned,
/// `.delu/format.json` keeps the larger epoch, `.delu/library/format.json` is taken whole,
/// the app's metadata files have rules of their own (section 4 of the sync protocol), and
/// everything else keeps both copies.
///
/// ```
/// use delu_sync::{MergeStrategy, classify};
/// assert_eq!(classify("Ideas/Plan.md"), MergeStrategy::Markdown3Way);
/// assert_eq!(classify(".delu/annotations/n1.jsonl"), MergeStrategy::JsonlUnion);
/// assert_eq!(classify(".delu/format.json"), MergeStrategy::EpochMax);
/// assert_eq!(classify("img/cat.png"), MergeStrategy::ConflictCopy);
/// ```
pub fn classify(path: &str) -> MergeStrategy {
    let lower = path.replace('\\', "/").to_ascii_lowercase();
    let name = file_name(&lower);
    if lower == delu_annot::FORMAT_PATH || lower.ends_with("/.delu/format.json") {
        return MergeStrategy::EpochMax;
    }
    if lower == LIBRARY_MARKER || lower.ends_with("/.delu/library/format.json") {
        return MergeStrategy::LibraryMarker;
    }
    let own = lower
        .strip_prefix(".delu/")
        .or_else(|| lower.split_once("/.delu/").map(|(_, rest)| rest));
    if let Some(rule) = own.and_then(own_file_rule) {
        return rule;
    }
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str());
    match ext {
        Some("md") if !name.starts_with('.') => MergeStrategy::Markdown3Way,
        Some("jsonl") if lower.contains(".delu/annotations/") || lower.contains(".delu/graph/") => {
            MergeStrategy::JsonlUnion
        }
        _ => MergeStrategy::ConflictCopy,
    }
}

/// The rule for the file at `rest` (lower case) under a `.delu/` folder, where it has one of
/// its own.
fn own_file_rule(rest: &str) -> Option<MergeStrategy> {
    match rest {
        "folder-order" | "graph/places.json" => return Some(MergeStrategy::EntryUnion),
        "library/.gitignore" => return Some(MergeStrategy::TakeTheirs),
        _ => {}
    }
    let meta = rest.strip_prefix("library/meta/")?;
    let Some((_, name)) = meta.split_once('/') else {
        // The one file a device had before shards.
        return std::path::Path::new(meta)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            .then_some(MergeStrategy::StampedUnion);
    };
    if name == "device.json" {
        return Some(MergeStrategy::TakeTheirs);
    }
    let shard = name.strip_suffix(".json")?;
    let number = u8::from_str_radix(shard, 16).ok()?;
    (shard.len() == 2 && shard.bytes().all(|b| b.is_ascii_hexdigit()) && number < 64)
        .then_some(MergeStrategy::StampedUnion)
}

fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    cleaned.trim().to_string()
}

/// Names the copy kept beside an original that conflicted, keeping its directory and extension.
///
/// `date` and `device` are used as given (characters not allowed in file names become `-`; an
/// empty device becomes `device`).
///
/// ```
/// use delu_sync::conflict_copy_name;
/// assert_eq!(
///     conflict_copy_name("Note.md", "laptop", "2026-12-04"),
///     "Note (conflict 2026-12-04 laptop).md"
/// );
/// assert_eq!(
///     conflict_copy_name("a/b/Note.md", "laptop", "2026-12-04"),
///     "a/b/Note (conflict 2026-12-04 laptop).md"
/// );
/// ```
pub fn conflict_copy_name(path: &str, device: &str, date: &str) -> String {
    let (dir, name) = match path.rfind(['/', '\\']) {
        Some(i) => path.split_at(i + 1),
        None => ("", path),
    };
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    let device = match sanitize(device) {
        d if d.is_empty() => "device".to_string(),
        d => d,
    };
    let date = sanitize(date);
    let tag = if date.is_empty() {
        device
    } else {
        format!("{date} {device}")
    };
    format!("{dir}{stem} (conflict {tag}){ext}")
}

/// [`conflict_copy_name`] for a copy that must replace nothing: the device is numbered from 2
/// until `taken` lets the name go.
pub(crate) fn free_copy_name(
    path: &str,
    device: &str,
    date: &str,
    mut taken: impl FnMut(&str) -> bool,
) -> String {
    let mut name = conflict_copy_name(path, device, date);
    let mut n = 2;
    while taken(&name) {
        name = conflict_copy_name(path, &format!("{device} {n}"), date);
        n += 1;
    }
    name
}

/// The `.gitattributes` text the app writes into a git vault.
///
/// It makes git union annotation logs instead of reporting a conflict.
///
/// ```
/// assert!(delu_sync::gitattributes().contains(".delu/annotations/*.jsonl merge=union"));
/// ```
pub fn gitattributes() -> &'static str {
    "# Written by Delupad. Annotation and relation logs are append-only: keep every line from both sides.\n\
     .delu/annotations/*.jsonl merge=union\n\
     .delu/graph/*.jsonl merge=union\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_cases() {
        assert_eq!(classify("a.MD"), MergeStrategy::Markdown3Way);
        assert_eq!(classify("dir\\a.md"), MergeStrategy::Markdown3Way);
        assert_eq!(classify(".md"), MergeStrategy::ConflictCopy);
        assert_eq!(
            classify(".delu\\annotations\\x.jsonl"),
            MergeStrategy::JsonlUnion
        );
        assert_eq!(
            classify(".delu/graph/relations.jsonl"),
            MergeStrategy::JsonlUnion
        );
        assert_eq!(classify("other/x.jsonl"), MergeStrategy::ConflictCopy);
        assert_eq!(classify("a.markdown"), MergeStrategy::ConflictCopy);
        assert_eq!(classify(""), MergeStrategy::ConflictCopy);
        assert_eq!(classify(".delu/format.json"), MergeStrategy::EpochMax);
        assert_eq!(classify("v/.delu\\format.json"), MergeStrategy::EpochMax);
        assert_eq!(classify("format.json"), MergeStrategy::ConflictCopy);
        assert_eq!(
            classify(".delu/library/format.json"),
            MergeStrategy::LibraryMarker
        );
    }

    #[test]
    fn the_apps_own_files_have_rules() {
        use MergeStrategy::{ConflictCopy, EntryUnion, StampedUnion, TakeTheirs};
        for (path, rule) in [
            (".delu/library/meta/ab12/00.json", StampedUnion),
            (".delu/library/meta/ab12/3F.json", StampedUnion),
            ("v/.delu/library/meta/ab12.json", StampedUnion),
            (".delu/library/meta/ab12/device.json", TakeTheirs),
            (".delu/library/.gitignore", TakeTheirs),
            (".delu/graph/places.json", EntryUnion),
            (".delu/folder-order", EntryUnion),
            (".delu/library/meta/ab12/40.json", ConflictCopy),
            (".delu/library/meta/ab12/00 2.json", ConflictCopy),
            (".delu/library/meta/ab12/+1.json", ConflictCopy),
            (".delu/library/themes/a.json", ConflictCopy),
            ("library/meta/ab12/00.json", ConflictCopy),
            ("folder-order", ConflictCopy),
        ] {
            assert_eq!(classify(path), rule, "{path}");
        }
    }

    #[test]
    fn copy_names() {
        assert_eq!(
            conflict_copy_name("x/y.tar.gz", "pc", "2026-01-01"),
            "x/y.tar (conflict 2026-01-01 pc).gz"
        );
        assert_eq!(
            conflict_copy_name("README", "pc", "d"),
            "README (conflict d pc)"
        );
        assert_eq!(
            conflict_copy_name(".env", "pc", "d"),
            ".env (conflict d pc)"
        );
        assert_eq!(
            conflict_copy_name("a.md", "my/pc:1", ""),
            "a (conflict my-pc-1).md"
        );
        assert_eq!(
            conflict_copy_name("a.md", "  ", "d"),
            "a (conflict d device).md"
        );
    }

    #[test]
    fn gitattributes_ends_with_newline() {
        assert!(gitattributes().ends_with('\n'));
    }
}
