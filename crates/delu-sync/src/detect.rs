//! Recognises conflict copies that other sync tools leave in the vault.

/// The tool that made a conflict copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConflictSource {
    /// Syncthing: `name.sync-conflict-20261204-101500-ABCDEFG.md`.
    Syncthing,
    /// Dropbox: `name (Ann's conflicted copy 2026-12-04).md`.
    Dropbox,
    /// Delu Pad itself: `name (conflict 2026-12-04 laptop).md` (see
    /// [`conflict_copy_name`](crate::conflict_copy_name)).
    Delu,
}

/// A file that another device or tool made because two edits collided.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConflictCopy {
    /// Vault path of the file the copy belongs to (it may no longer exist).
    pub original: String,
    /// Which tool made the copy.
    pub source: ConflictSource,
}

fn is_syncthing_tail(tail: &str) -> bool {
    // 8 digits (date), '-', 6 digits (time), '-', a device id of letters and digits.
    let mut parts = tail.splitn(3, '-');
    let (Some(date), Some(time), Some(device)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    date.len() == 8
        && date.bytes().all(|b| b.is_ascii_digit())
        && time.len() == 6
        && time.bytes().all(|b| b.is_ascii_digit())
        && !device.is_empty()
        && device.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn syncthing(dir: &str, name: &str) -> Option<ConflictCopy> {
    const MARK: &str = ".sync-conflict-";
    let at = name.rfind(MARK)?;
    let (stem, rest) = (&name[..at], &name[at + MARK.len()..]);
    // The tail ends at the extension's dot (device ids contain no dots).
    let (tail, ext) = match rest.find('.') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    if stem.is_empty() || !is_syncthing_tail(tail) {
        return None;
    }
    Some(ConflictCopy {
        original: format!("{dir}{stem}{ext}"),
        source: ConflictSource::Syncthing,
    })
}

fn parenthesised(dir: &str, name: &str) -> Option<ConflictCopy> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    let body = stem.strip_suffix(')')?;
    let open = body.rfind(" (")?;
    let (base, label) = (&body[..open], &body[open + 2..]);
    if base.is_empty() {
        return None;
    }
    let lower = label.to_lowercase();
    let source = if lower.starts_with("conflict ") || lower == "conflict" {
        ConflictSource::Delu
    } else if lower.contains("conflicted copy") {
        ConflictSource::Dropbox
    } else {
        return None;
    };
    Some(ConflictCopy {
        original: format!("{dir}{base}{ext}"),
        source,
    })
}

/// Recognises a conflict copy made by Syncthing, Dropbox or Delu Pad, and names the file it
/// belongs to. Returns `None` for ordinary files.
///
/// Both `/` and `\\` separate folders in the result, as in the input.
///
/// ```
/// use delu_sync::{ConflictSource, detect_conflict_copy};
///
/// let c = detect_conflict_copy("Essays/Plan.sync-conflict-20261204-101500-ABCDEFG.md").unwrap();
/// assert_eq!(c.original, "Essays/Plan.md");
/// assert_eq!(c.source, ConflictSource::Syncthing);
///
/// let c = detect_conflict_copy("Plan (Ann's conflicted copy 2026-12-04).md").unwrap();
/// assert_eq!(c.original, "Plan.md");
/// assert_eq!(c.source, ConflictSource::Dropbox);
///
/// assert!(detect_conflict_copy("Plan.md").is_none());
/// ```
pub fn detect_conflict_copy(path: &str) -> Option<ConflictCopy> {
    let (dir, name) = match path.rfind(['/', '\\']) {
        Some(i) => path.split_at(i + 1),
        None => ("", path),
    };
    syncthing(dir, name).or_else(|| parenthesised(dir, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orig(p: &str) -> Option<(String, ConflictSource)> {
        detect_conflict_copy(p).map(|c| (c.original, c.source))
    }

    #[test]
    fn syncthing_forms() {
        assert_eq!(
            orig("a/b/Note.sync-conflict-20261204-101500-ABCDEF7.md"),
            Some(("a/b/Note.md".into(), ConflictSource::Syncthing))
        );
        assert_eq!(
            orig("README.sync-conflict-20261204-101500-ABCDEF7"),
            Some(("README".into(), ConflictSource::Syncthing))
        );
        assert_eq!(orig("Note.sync-conflict-2026-101500-ABC.md"), None);
        assert_eq!(orig(".sync-conflict-20261204-101500-ABC.md"), None);
        assert_eq!(orig("Note.sync-conflict-20261204-101500-.md"), None);
    }

    #[test]
    fn dropbox_forms() {
        assert_eq!(
            orig("Note (conflicted copy).md"),
            Some(("Note.md".into(), ConflictSource::Dropbox))
        );
        assert_eq!(
            orig("x\\Note (Bob's Mac's conflicted copy 2026-12-04).md"),
            Some(("x\\Note.md".into(), ConflictSource::Dropbox))
        );
        assert_eq!(orig("Note (draft).md"), None);
        assert_eq!(orig("(conflicted copy).md"), None);
    }

    #[test]
    fn delu_copies_round_trip_through_conflict_copy_name() {
        let name = crate::conflict_copy_name("Essays/Plan.md", "laptop", "2026-12-04");
        assert_eq!(
            orig(&name),
            Some(("Essays/Plan.md".into(), ConflictSource::Delu))
        );
    }

    #[test]
    fn ordinary_files_are_not_conflicts() {
        for p in ["", "Plan.md", "a/(b).md", "Plan (2).md", "conflict.md"] {
            assert_eq!(orig(p), None, "{p}");
        }
    }
}
