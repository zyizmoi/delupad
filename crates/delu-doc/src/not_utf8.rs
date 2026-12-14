//! Files the library refused to read: their bytes are not UTF-8.
//!
//! A note is refused at the library's read boundary (`note-envelope` §2): it is never
//! decoded, lossy-decoded or written. [`Store::not_utf8`](crate::store::Store::not_utf8)
//! reports the files the last list (or an open) met, for the rows, the toast and the
//! explanation dialog (`docs/design/non-utf8-warning.md`).
//!
//! No timer, walker or thread lives here: the set is filled by the read attempt the list
//! already makes, and its records are bounded by the refused files in the library.

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::path::PathBuf;

/// A file the library refused to read because its bytes are not UTF-8.
/// It is never decoded and never written (`note-envelope` §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotUtf8File {
    /// The library id, when the index has one; the path id otherwise.
    pub id: String,
    /// The top-level folder key; the window fills it, empty from a lone `Store`.
    pub top: String,
    /// The path relative to the top-level folder, `/`-separated.
    pub rel: String,
    /// The file's name, for copy and the row.
    pub name: String,
    /// The file itself.
    pub path: PathBuf,
    /// Its size in bytes at the refused read.
    pub bytes: u64,
    /// Last modified, Unix seconds; 0 when unknown.
    pub modified: u64,
}

/// The one sentence every surface uses.
pub const NOT_UTF8_LABEL: &str = "Not UTF-8. Left untouched.";
/// The compact row badge.
pub const NOT_UTF8_BADGE: &str = "Not UTF-8";

/// The typed read error: the file's bytes are not UTF-8.
///
/// `delu-doc` has no error enum of its own (it uses `anyhow`); a caller tells this apart
/// with `e.downcast_ref::<NotUtf8>()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotUtf8;

impl std::fmt::Display for NotUtf8 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not valid UTF-8")
    }
}

impl std::error::Error for NotUtf8 {}

/// The record of a refused file at `path`, from the index's `rel` and the file's metadata
/// (`fallback_modified`: the index's time when the file system gives none). Its `name` is
/// the file's own (`Draft.md`), not the title a page goes by: the toast and the row name the
/// file another program left (§6).
pub(crate) fn record(
    id: &str,
    rel: &str,
    path: PathBuf,
    md: Option<&crate::vfs::Metadata>,
    fallback_modified: u64,
) -> NotUtf8File {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .or_else(|| rel.rsplit('/').next().map(str::to_string))
        .unwrap_or_default();
    NotUtf8File {
        id: id.to_string(),
        top: String::new(),
        rel: rel.to_string(),
        name,
        path,
        bytes: md.map_or(0, crate::vfs::Metadata::len),
        modified: modified(md).unwrap_or(fallback_modified),
    }
}

/// The file's last write, in Unix seconds.
fn modified(md: Option<&crate::vfs::Metadata>) -> Option<u64> {
    let t = md?.modified().ok()?;
    t.duration_since(web_time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_labels_are_the_ones_the_surfaces_show() {
        assert_eq!(NOT_UTF8_LABEL, "Not UTF-8. Left untouched.");
        assert_eq!(NOT_UTF8_BADGE, "Not UTF-8");
    }

    #[test]
    fn a_record_is_named_after_the_file_on_disk() {
        let f = record(
            "a",
            "Essays/Draft.md",
            PathBuf::from("/x/Draft.md"),
            None,
            7,
        );
        assert_eq!(
            (f.name.as_str(), f.rel.as_str()),
            ("Draft.md", "Essays/Draft.md")
        );
        assert_eq!((f.bytes, f.modified), (0, 7));
    }
}
