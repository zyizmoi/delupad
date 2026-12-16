//! Evidence that a file at a path is still the note its log belongs to.
//!
//! A path alone never proves identity (a deleted note's path reused by a
//! new note must not inherit its log). Callers record, in `.delu` only:
//! the note's recorded home, its file identity (device + file number +
//! creation time, via the platform vfs), and a fingerprint of its text.
//! Adoption then needs any one of: the same file, the same text, or a
//! telling quote from the log still present in the text. Everything here
//! is pure data and string work — no clock, no files, no randomness.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// What `.delu` remembers about one note id's file: where it lived, which
/// file it was, and what its text looked like. `0` fields mean "unknown"
/// (a platform without file identity, or a record from before).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRecord {
    /// The note's path in its top folder at last sight.
    pub home: String,
    /// Device id of the file (`0` = unknown).
    pub dev: u64,
    /// File number (inode) of the file (`0` = unknown).
    pub ino: u64,
    /// Creation time of the file, nanoseconds since the Unix epoch
    /// (`0` = unknown). File numbers are reused by the system, so the
    /// creation time rides along.
    pub created_nanos: u64,
    /// Fingerprint of the normalized text (see [`text_fingerprint`]);
    /// empty when never recorded.
    pub fingerprint: String,
}

impl EvidenceRecord {
    /// The recorded file identity, when the platform gave one.
    #[must_use]
    pub fn file_identity(&self) -> Option<(u64, u64, u64)> {
        if self.dev != 0 && self.ino != 0 && self.created_nanos != 0 {
            Some((self.dev, self.ino, self.created_nanos))
        } else {
            None
        }
    }
}

/// Parses an evidence index: one JSON object per line,
/// `{"id": …, "home": …, "dev": …, "ino": …, "created_nanos": …, "fingerprint": …}`.
/// Unreadable lines are skipped; a later line for an id wins.
#[must_use]
pub fn parse_evidence_index(text: &str) -> HashMap<String, EvidenceRecord> {
    #[derive(Deserialize)]
    struct Line {
        id: String,
        #[serde(flatten)]
        record: EvidenceRecord,
    }
    let mut out: HashMap<String, EvidenceRecord> = HashMap::new();
    for line in text.lines() {
        if let Ok(line) = serde_json::from_str::<Line>(line) {
            out.insert(line.id, line.record);
        }
    }
    out
}

/// Renders an evidence index (ids sorted), one JSON object per line.
#[must_use]
pub fn render_evidence_index<S: std::hash::BuildHasher>(
    map: &HashMap<String, EvidenceRecord, S>,
) -> String {
    #[derive(Serialize)]
    struct Line<'a> {
        id: &'a str,
        #[serde(flatten)]
        record: &'a EvidenceRecord,
    }
    let mut ids: Vec<&String> = map.keys().collect();
    ids.sort();
    let mut out = String::new();
    for id in ids {
        if let Ok(line) = serde_json::to_string(&Line {
            id,
            record: &map[id],
        }) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Whether a quoted passage is telling enough to prove a note is the
/// same note: at least 12 characters and not only a common word (two or
/// more words, or one long varied word).
#[must_use]
pub fn telling_quote(exact: &str) -> bool {
    let text = exact.trim();
    if text.chars().count() < 12 || !text.chars().any(char::is_alphanumeric) {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() >= 2 {
        return true;
    }
    // One long word: varied enough that it is not a repeated pattern.
    let mut seen: Vec<char> = Vec::new();
    for c in text.chars() {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen.len() >= 4
}

/// A stable fingerprint of a note's text with any `delu-id:` lines
/// removed, so the line's presence never changes the result — and with
/// an empty frontmatter shell (`---`/`---`, what remains of a block
/// that held only the line) removed too: the mirror gains that shell
/// when it splices the id in, the file never has it. FNV-1a 64,
/// rendered as 16 hex digits.
#[must_use]
pub fn text_fingerprint(text: &str) -> String {
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("delu-id:"))
        .collect();
    if lines.len() >= 2 && lines[0] == "---" && lines[1] == "---" {
        lines.drain(0..2);
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for line in lines {
        for &b in line.as_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= u64::from(b'\n');
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
