//! YAML frontmatter: locate it and edit single keys by string splice.

use crate::links::Tag;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::ops::Range;

mod list;
mod relations;

pub use list::{frontmatter_get_list, frontmatter_properties};
pub use relations::{
    FrontmatterEdit, RelationKey, Splice, add_relation, frontmatter_link_add,
    frontmatter_link_remove, frontmatter_link_spans, frontmatter_links, remove_relation,
};

/// The leading `---` block of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frontmatter {
    /// Byte range from the opening `---` to the end of the closing fence (line ending excluded).
    pub range: Range<usize>,
    /// The text between the fences, including its line endings.
    pub raw: String,
}

/// Absolute byte offset into the full note string (BOM included).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteOffset(pub usize);

/// Absolute half-open byte range into the full note string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSpan {
    /// First byte of the span.
    pub start: ByteOffset,
    /// One past the last byte of the span.
    pub end: ByteOffset,
}

/// The front-matter fence markers only (see [`FrontMatter::range`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatterRange(pub NoteSpan);

/// Absolute offset of the first body byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyStart(pub ByteOffset);

/// Absolute offset just after the closing fence's line ending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontMatterEnd(pub ByteOffset);

/// One line ending. Exactly these two are modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Eol {
    /// `\n`.
    Lf,
    /// `\r\n`.
    Crlf,
}

impl Eol {
    /// The bytes of this line ending.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
        }
    }

    /// Length in bytes: 1 or 2.
    #[must_use]
    #[allow(
        clippy::len_without_is_empty,
        reason = "a line ending is never empty; its length is 1 or 2 bytes"
    )]
    pub fn len(self) -> usize {
        if matches!(self, Self::Lf) { 1 } else { 2 }
    }

    /// The EOL of the line ending at byte `at` (the bytes just before `at`).
    ///
    /// ```
    /// use delu_md::Eol;
    /// assert_eq!(Eol::before("a\r\n", 3), Some(Eol::Crlf));
    /// assert_eq!(Eol::before("a\n", 2), Some(Eol::Lf));
    /// assert_eq!(Eol::before("ab", 2), None);
    /// ```
    #[must_use]
    pub fn before(bytes: &str, at: usize) -> Option<Self> {
        let b = bytes.as_bytes();
        if at == 0 || b.get(at - 1) != Some(&b'\n') {
            return None;
        }
        if at >= 2 && b.get(at - 2) == Some(&b'\r') {
            Some(Self::Crlf)
        } else {
            Some(Self::Lf)
        }
    }
}

/// The front-matter block of a note, as offsets into the whole note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatter {
    /// Absolute range of the fence markers: first byte of the opening `---` through the
    /// last byte of the closing `---`/`...` marker, with that closing line's own EOL
    /// **excluded**.
    pub range: FrontMatterRange,
    /// EOL after the opening `---`.
    pub open_eol: Eol,
    /// EOL that ends the closing-fence line and starts the body. `None` when the closing
    /// fence is the last line of the file.
    pub close_eol: Option<Eol>,
    // Deliberately NOT stored: each key line's own EOL. It is read from `bytes[range]`
    // on demand and never normalised.
}

/// The one layout of a note: `[BOM?][front matter block?][body]`.
///
/// Every offset is an absolute UTF-8 byte offset into the full note, BOM included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLayout<'a> {
    /// The full note bytes.
    pub bytes: &'a str,
    /// 3 iff `bytes` starts with EF BB BF, else 0.
    pub bom_len: usize,
    /// The leading front-matter block, if the note has one.
    pub front_matter: Option<FrontMatter>,
    /// Absolute offset of the first body byte.
    pub body_start: BodyStart,
}

impl<'a> NoteLayout<'a> {
    /// The UTF-8 BOM bytes, or `""`.
    #[must_use]
    pub fn bom(&self) -> &'a str {
        self.bytes.get(..self.bom_len).unwrap_or("")
    }

    /// Everything after the front matter (the closing fence's EOL first, when there is one).
    #[must_use]
    pub fn body(&self) -> &'a str {
        self.bytes.get(self.body_start.0.0..).unwrap_or("")
    }

    /// The front-matter bytes from the opening to the closing fence (closing EOL excluded).
    #[must_use]
    pub fn front_matter_text(&self) -> Option<&'a str> {
        let f = self.front_matter.as_ref()?;
        self.bytes.get(f.range.0.start.0..f.range.0.end.0)
    }

    /// Absolute offset just after the closing fence's line ending (see [`FrontMatterEnd`]).
    #[must_use]
    pub fn front_matter_end(&self) -> FrontMatterEnd {
        match &self.front_matter {
            Some(f) => FrontMatterEnd(ByteOffset(
                f.range.0.end.0 + f.close_eol.map_or(0, Eol::len),
            )),
            None => FrontMatterEnd(ByteOffset(self.bom_len)),
        }
    }

    /// The EOL a new line at `at` should use: the EOL of the line ending at `at`, else the
    /// EOL of the line starting at `at`, else the front matter's `open_eol`, else `Lf`.
    #[must_use]
    pub fn neighbour_eol(&self, at: ByteOffset) -> Eol {
        if let Some(eol) = Eol::before(self.bytes, at.0) {
            return eol;
        }
        let line = self.bytes.get(at.0..).unwrap_or("");
        if let Some(i) = line.find('\n') {
            return if i > 0 && line.as_bytes().get(i - 1) == Some(&b'\r') {
                Eol::Crlf
            } else {
                Eol::Lf
            };
        }
        match &self.front_matter {
            Some(f) if at.0 <= self.body_start.0.0 => f.open_eol,
            _ => Eol::Lf,
        }
    }

    /// Absolute offset just after the opening fence line.
    pub(crate) fn open_end(&self) -> usize {
        let Some(f) = &self.front_matter else {
            return self.bom_len;
        };
        self.bytes
            .get(f.range.0.start.0..)
            .and_then(|rest| rest.find('\n'))
            .map_or(f.range.0.start.0, |i| f.range.0.start.0 + i + 1)
    }

    /// Absolute offset of the closing fence line's first byte.
    pub(crate) fn close_start(&self) -> usize {
        let Some(f) = &self.front_matter else {
            return self.bom_len;
        };
        self.bytes
            .get(..f.range.0.end.0)
            .and_then(|head| head.rfind('\n'))
            .map_or(f.range.0.start.0, |i| i + 1)
    }

    pub(crate) fn to_frontmatter(&self) -> Option<Frontmatter> {
        let f = self.front_matter.as_ref()?;
        Some(Frontmatter {
            range: f.range.0.start.0..f.range.0.end.0,
            raw: self
                .bytes
                .get(self.open_end()..self.close_start())
                .unwrap_or("")
                .to_string(),
        })
    }
}

fn trim_eol(s: &str) -> &str {
    s.trim_end_matches(['\n', '\r'])
}

/// The single parser. Total: a note always has a BOM decision and a body.
///
/// ```
/// use delu_md::locate;
///
/// let l = locate("\u{feff}---\ntitle: T\n---\nBody");
/// assert_eq!(l.bom_len, 3);
/// assert_eq!(l.body_start.0.0, 19);
/// assert_eq!(l.body(), "\nBody");
/// assert_eq!(l.front_matter_text(), Some("---\ntitle: T\n---"));
/// ```
#[must_use]
pub fn locate(bytes: &str) -> NoteLayout<'_> {
    let bom_len = usize::from(bytes.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF])) * 3;
    let front_matter = parse_front_matter(bytes, bom_len);
    let body_start = front_matter.as_ref().map_or(bom_len, |f| f.range.0.end.0);
    NoteLayout {
        bytes,
        bom_len,
        front_matter,
        body_start: BodyStart(ByteOffset(body_start)),
    }
}

fn parse_front_matter(bytes: &str, start: usize) -> Option<FrontMatter> {
    let src = bytes.get(start..)?;
    let first_end = src.find('\n')?;
    let first = src.get(..first_end)?;
    if first.trim_end_matches([' ', '\t', '\r']) != "---" {
        return None;
    }
    let open_eol = if first.ends_with('\r') {
        Eol::Crlf
    } else {
        Eol::Lf
    };
    let mut pos = start + first_end + 1;
    for line in src.get(first_end + 1..)?.split_inclusive('\n') {
        let content = trim_eol(line);
        let t = content.trim_end_matches([' ', '\t']);
        if t == "---" || t == "..." {
            let close_end = pos + content.len();
            let rest = bytes.get(close_end..).unwrap_or("");
            let close_eol = if rest.starts_with("\r\n") {
                Some(Eol::Crlf)
            } else if rest.starts_with('\n') {
                Some(Eol::Lf)
            } else {
                None
            };
            return Some(FrontMatter {
                range: FrontMatterRange(NoteSpan {
                    start: ByteOffset(start),
                    end: ByteOffset(close_end),
                }),
                open_eol,
                close_eol,
            });
        }
        pos += line.len();
    }
    None
}

/// A top-level `key: value` line inside the frontmatter.
struct KeyLine {
    /// Start of the line.
    line_start: usize,
    /// Start of the line after this one.
    next_line: usize,
    /// Absolute range of the value text (comment and trailing blanks excluded).
    value: Range<usize>,
    /// True when no space or text follows the colon yet.
    tight: bool,
    /// Absolute end of this key's continuation lines (block list or block scalar).
    cont_end: usize,
}

fn is_continuation(line: &str) -> bool {
    let c = trim_eol(line);
    c.starts_with([' ', '\t']) && !c.trim().is_empty() || c == "-" || c.starts_with("- ")
}

/// Splits the key from a line, returning the key and the offset just after the colon.
fn split_key(content: &str) -> Option<(&str, usize)> {
    if content.starts_with([' ', '\t', '#', '-']) {
        return None;
    }
    let bytes = content.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b':' && (i + 1 == bytes.len() || matches!(bytes[i + 1], b' ' | b'\t')) {
            let key = content[..i].trim_end();
            let key = key
                .strip_prefix('"')
                .and_then(|k| k.strip_suffix('"'))
                .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
                .unwrap_or(key);
            return Some((key, i + 1));
        }
    }
    None
}

/// Finds where a scalar value ends: closing quote, or the first ` #` comment, or end of line.
fn scan_value(rest: &str) -> usize {
    let b = rest.as_bytes();
    match b.first() {
        Some(b'"') => {
            let mut i = 1;
            while i < b.len() {
                match b[i] {
                    b'\\' => i += 2,
                    b'"' => return i + 1,
                    _ => i += 1,
                }
            }
            rest.len()
        }
        Some(b'\'') => {
            let mut i = 1;
            while i < b.len() {
                if b[i] == b'\'' {
                    if b.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    return i + 1;
                }
                i += 1;
            }
            rest.len()
        }
        _ => {
            let mut end = rest.len();
            for (i, c) in rest.char_indices() {
                if c == '#' && (i == 0 || rest[..i].ends_with([' ', '\t'])) {
                    end = i;
                    break;
                }
            }
            i_trim_end(rest, end)
        }
    }
}

fn i_trim_end(s: &str, end: usize) -> usize {
    s[..end].trim_end_matches([' ', '\t', '\r']).len()
}

fn find_key(src: &str, layout: &NoteLayout<'_>, key: &str) -> Option<KeyLine> {
    let mut pos = layout.open_end();
    let mut lines = src
        .get(layout.open_end()..layout.close_start())?
        .split_inclusive('\n')
        .peekable();
    while let Some(line) = lines.next() {
        let line_start = pos;
        pos += line.len();
        let content = trim_eol(line);
        let Some((k, colon_end)) = split_key(content) else {
            continue;
        };
        if k != key {
            continue;
        }
        let after = &content[colon_end..];
        let skipped = after.len() - after.trim_start_matches([' ', '\t']).len();
        let vs = colon_end + skipped;
        let ve = vs + scan_value(&content[vs..]);
        let mut cont_end = pos;
        while let Some(next) = lines.peek() {
            if !is_continuation(next) {
                break;
            }
            cont_end += next.len();
            lines.next();
        }
        return Some(KeyLine {
            line_start,
            next_line: pos,
            value: line_start + vs..line_start + ve,
            tight: skipped == 0 && after.is_empty(),
            cont_end,
        });
    }
    None
}

fn unquote(raw: &str) -> String {
    if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                // what `format_scalar` writes for a control character, and YAML's own forms
                Some(k @ ('x' | 'u' | 'U')) => {
                    let n = match k {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let hex: String = chars.clone().take(n).collect();
                    match u32::from_str_radix(&hex, 16)
                        .ok()
                        .filter(|_| hex.len() == n)
                        .and_then(char::from_u32)
                    {
                        Some(c) => {
                            out.push(c);
                            chars.nth(n - 1);
                        }
                        None => out.push(k),
                    }
                }
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        }
        out
    } else if let Some(inner) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        raw.to_string()
    }
}

/// Reads a simple scalar key from the frontmatter.
///
/// Quotes are removed and trailing comments ignored. Returns `None` when there is no
/// frontmatter, the key is missing, or its value is empty, a block scalar or a block list.
#[must_use]
pub fn frontmatter_get(src: &str, key: &str) -> Option<String> {
    let layout = locate(src);
    let k = find_key(src, &layout, key)?;
    let raw = &src[k.value];
    if raw.is_empty() || raw.starts_with(['|', '>']) {
        return None;
    }
    Some(unquote(raw))
}

fn format_scalar(v: &str) -> String {
    let first = v.chars().next();
    let special_start = first.is_some_and(|c| "[]{}#&*!|>'\"%@`,?".contains(c))
        || (first == Some('-') || first == Some(':'))
            && v.chars().nth(1).is_none_or(char::is_whitespace);
    let lower = v.to_ascii_lowercase();
    let needs = v.is_empty()
        || special_start
        || v.starts_with(char::is_whitespace)
        || v.ends_with(char::is_whitespace)
        || v.contains(": ")
        || v.contains(" #")
        || v.ends_with(':')
        || v.chars().any(char::is_control)
        || lower == "null"
        || lower == "~";
    if !needs {
        return v.to_string();
    }
    let mut out = String::from('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Sets a scalar key, touching only that key's line.
///
/// The value is written plain when YAML allows it, double-quoted otherwise. An existing
/// trailing comment, the key order and every other byte are kept. A missing key is appended
/// before the closing fence; a missing frontmatter block is created at the top of the note.
/// If the old value was a block list or block scalar, its continuation lines are replaced too.
#[must_use]
pub fn frontmatter_set(src: &str, key: &str, value: &str) -> String {
    let v = format_scalar(value);
    let layout = locate(src);
    let Some(_fm) = layout.front_matter.as_ref() else {
        let eol = layout.neighbour_eol(ByteOffset(layout.bom_len));
        let bom = layout.bom();
        let body = layout.body();
        return format!(
            "{bom}---{eol}{key}: {v}{eol}---{eol}{body}",
            eol = eol.as_str()
        );
    };
    let Some(k) = find_key(src, &layout, key) else {
        let eol = layout.neighbour_eol(ByteOffset(layout.close_start()));
        let mut out = String::with_capacity(src.len() + key.len() + v.len() + 4);
        out.push_str(&src[..layout.close_start()]);
        let _ = write!(out, "{key}: {v}{}", eol.as_str());
        out.push_str(&src[layout.close_start()..]);
        return out;
    };
    let old = &src[k.value.clone()];
    let drop_cont = old.is_empty() || old.starts_with(['|', '>']);
    let line_end = src[k.line_start..k.next_line]
        .trim_end_matches(['\n', '\r'])
        .len()
        + k.line_start;
    let comment_follows = src[k.value.end..line_end].trim_start().starts_with('#');
    let mut new_value = String::new();
    if k.tight {
        new_value.push(' ');
    }
    new_value.push_str(&v);
    if old.is_empty() && comment_follows {
        new_value.push(' ');
    }
    let mut out = String::with_capacity(src.len() + new_value.len());
    out.push_str(&src[..k.value.start]);
    out.push_str(&new_value);
    if drop_cont {
        out.push_str(&src[k.value.end..k.next_line]);
        out.push_str(&src[k.cont_end..]);
    } else {
        out.push_str(&src[k.value.end..]);
    }
    out
}

/// What a frontmatter key holds, for a caller that must not touch what is not its own.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyValue {
    /// No such key (or no frontmatter).
    Absent,
    /// A scalar on one line (quotes removed): nothing follows it but a comment.
    Scalar(String),
    /// The key is there but is not a one-line scalar: empty, a block scalar (`>`, `|`), a block
    /// list, or a value continued on indented lines.
    Other,
}

/// Looks at one key of the frontmatter: absent, a one-line scalar, or something else.
///
/// ```
/// use delu_md::{frontmatter_key, KeyValue};
/// assert_eq!(frontmatter_key("---\na: b\n---\n", "a"), KeyValue::Scalar("b".into()));
/// assert_eq!(frontmatter_key("---\na: >\n  b\n---\n", "a"), KeyValue::Other);
/// assert_eq!(frontmatter_key("---\na: b\n---\n", "c"), KeyValue::Absent);
/// ```
#[must_use]
pub fn frontmatter_key(src: &str, key: &str) -> KeyValue {
    let layout = locate(src);
    if layout.front_matter.is_none() {
        return KeyValue::Absent;
    }
    let Some(k) = find_key(src, &layout, key) else {
        return KeyValue::Absent;
    };
    let raw = &src[k.value.clone()];
    if raw.is_empty() || raw.starts_with(['|', '>']) || k.cont_end > k.next_line {
        return KeyValue::Other;
    }
    KeyValue::Scalar(unquote(raw))
}

/// True when `v` is safe to carry as a note id (a sidecar file name):
/// non-empty, at most 64 chars, alphanumerics, `-` and `_`.
#[must_use]
pub fn is_safe_note_id(v: &str) -> bool {
    let v = v.trim();
    !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// True when `v` names an annotation log Delupad provably wrote: a
/// timestamp-0 ULID (the pre-fix path hashes — `UlidIds` never mints
/// those) or a deterministic `mv-<16 lowercase hex>` repair mint. A
/// person's own `id:` value is never read, adopted, or removed, whatever
/// its shape; only `delu-id:` is ours (see `own_line_id`).
#[must_use]
pub fn is_our_log_id(v: &str) -> bool {
    let v = v.trim();
    if v.len() == 26
        && v.starts_with("0000000000")
        && v.bytes().all(|b| {
            b.is_ascii_digit()
                || matches!(b, b'A'..=b'H' | b'J' | b'K' | b'M' | b'N' | b'P'..=b'T' | b'V'..=b'Z')
        })
    {
        return true;
    }
    v.strip_prefix("mv-").is_some_and(|h| {
        h.len() == 16
            && h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The id on the app's own `delu-id:` line, when it is a safe note id.
///
/// This is only for code about that line itself (writing it, tracking it
/// through a splice): it deliberately does not look at the legacy beta.2
/// `id:`. To ask whose log a note is, use [`identity_note_id`], which
/// reads both. Delupad has never written `id:` into a file, so an `id:`
/// is the author's own key unless it has the ULID shape beta.2 minted.
#[must_use]
pub fn own_line_id(text: &str) -> Option<String> {
    frontmatter_get(text, "delu-id").filter(|v| is_safe_note_id(v))
}

/// The legacy identity key beta.2 wrote: an `id:` value in the ULID
/// shape beta.2 minted (26 Crockford-base32 characters). Beta.2
/// libraries carry these lines in their files with logs named by
/// them, so reading falls back to them; writing never does (the
/// modern line is `delu-id:`, and the author's own `id:` — any other
/// shape — is theirs alone and never read as identity).
#[must_use]
pub fn legacy_note_id(text: &str) -> Option<String> {
    frontmatter_get(text, "id").filter(|v| is_ulid_shape(v))
}

/// Whether `v` has the ULID shape the app mints: 26 Crockford-base32
/// characters, the first at most `7` (timestamp overflow bound).
#[must_use]
pub fn is_ulid_shape(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 26
        && (b'0'..=b'7').contains(&b[0])
        && b.iter().all(|&c| {
            matches!(c, b'0'..=b'9' | b'A'..=b'H' | b'J' | b'K' | b'M' | b'N' | b'P'..=b'T' | b'V'..=b'Z')
        })
}

/// The note identity a text carries: the modern `delu-id:` when
/// present, else the legacy beta.2 `id:`.
#[must_use]
pub fn identity_note_id(text: &str) -> Option<String> {
    own_line_id(text).or_else(|| legacy_note_id(text))
}

/// True when the note opens with a `---` fence that never closes: its front
/// matter does not parse, and a splice must leave the file alone rather
/// than prepend a second block above the broken one.
#[must_use]
pub fn frontmatter_broken(src: &str) -> bool {
    let layout = locate(src);
    layout.front_matter.is_none()
        && layout
            .body()
            .lines()
            .next()
            .is_some_and(|l| l.trim_end_matches([' ', '\t', '\r']) == "---")
}

/// How many times `key` appears as a top-level key in the frontmatter
/// (0 when there is no frontmatter). Splices that touch only the first
/// occurrence refuse to act when this is above 1 for their key.
#[must_use]
pub fn frontmatter_key_count(src: &str, key: &str) -> usize {
    let layout = locate(src);
    let Some(fm) = &layout.front_matter else {
        return 0;
    };
    let _ = fm;
    let Some(inner) = src.get(layout.open_end()..layout.close_start()) else {
        return 0;
    };
    inner
        .lines()
        .filter(|line| split_key(trim_eol(line)).is_some_and(|(k, _)| k == key))
        .count()
}

/// Removes a key and its continuation lines, touching nothing else; `src` as it was when the
/// key is missing or there is no frontmatter.
///
/// ```
/// let s = delu_md::frontmatter_set("---\na: 1\n---\nx\n", "b", "2");
/// assert_eq!(delu_md::frontmatter_remove(&s, "b"), "---\na: 1\n---\nx\n");
/// ```
#[must_use]
pub fn frontmatter_remove(src: &str, key: &str) -> String {
    let layout = locate(src);
    if layout.front_matter.is_none() {
        return src.to_string();
    }
    let Some(k) = find_key(src, &layout, key) else {
        return src.to_string();
    };
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..k.line_start]);
    out.push_str(&src[k.cont_end..]);
    // Removing the last property must not leave a bare `---`/`---` block: with nothing but
    // blank lines between the fences, the whole block goes and the body starts at byte 0
    // (after a BOM). A block that still holds anything (a key, a comment) stays verbatim.
    let after = locate(&out);
    let (Some(f), true) = (after.front_matter.as_ref(), true) else {
        return out;
    };
    let raw = out.get(after.open_end()..after.close_start()).unwrap_or("");
    if !raw.trim().is_empty() {
        return out;
    }
    let mut trimmed = String::with_capacity(out.len());
    trimmed.push_str(after.bom());
    trimmed.push_str(
        out.get(f.range.0.end.0 + f.close_eol.map_or(0, Eol::len)..)
            .unwrap_or(""),
    );
    trimmed
}

/// Tags declared in the frontmatter `tags:` (or `tag:`) key: flow list, block list or scalar.
/// Tags from the front matter of `layout`.
pub(crate) fn tags_in(src: &str, layout: &NoteLayout<'_>) -> Vec<Tag> {
    let mut out = Vec::new();
    if layout.front_matter.is_none() {
        return out;
    }
    for key in ["tags", "tag"] {
        let Some(k) = find_key(src, layout, key) else {
            continue;
        };
        let raw = &src[k.value.clone()];
        if raw.is_empty() {
            let mut pos = k.next_line;
            for line in src[k.next_line..k.cont_end].split_inclusive('\n') {
                let content = trim_eol(line);
                let ws = content.len() - content.trim_start().len();
                let item = &content[ws..];
                if let Some(rest) = item.strip_prefix('-') {
                    let off = pos + ws + 1;
                    let val = rest.trim_start();
                    let hash = usize::from(val.starts_with('#'));
                    let end = hash + scan_value(val.get(hash..).unwrap_or(""));
                    let lead = rest.len() - rest.trim_start().len();
                    push_token(src, off + lead..off + lead + end, &mut out);
                }
                pos += line.len();
            }
        } else if let Some(inner) = raw.strip_prefix('[') {
            let base = k.value.start + 1;
            let inner_end = inner.find(']').unwrap_or(inner.len());
            split_tokens(src, base, &inner[..inner_end], &[','], &mut out);
        } else {
            split_tokens(src, k.value.start, raw, &[',', ' ', '\t'], &mut out);
        }
    }
    out
}

fn split_tokens(src: &str, base: usize, s: &str, seps: &[char], out: &mut Vec<Tag>) {
    let mut start = 0;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ','))) {
        if i == s.len() || seps.contains(&c) {
            push_token(src, base + start..base + i, out);
            start = i + c.len_utf8();
        }
    }
}

/// Adds one tag from a raw byte range: trims blanks, quotes and a leading `#`.
fn push_token(src: &str, range: Range<usize>, out: &mut Vec<Tag>) {
    if range.start > range.end || range.end > src.len() {
        return;
    }
    let mut s = range.start;
    let mut e = range.end;
    let trim = |s: &mut usize, e: &mut usize, chars: &[char]| {
        while *s < *e && chars.contains(&(src.as_bytes()[*s] as char)) {
            *s += 1;
        }
        while *e > *s && chars.contains(&(src.as_bytes()[*e - 1] as char)) {
            *e -= 1;
        }
    };
    trim(&mut s, &mut e, &[' ', '\t', '\r']);
    trim(&mut s, &mut e, &['"', '\'']);
    if src.as_bytes().get(s) == Some(&b'#') && s < e {
        s += 1;
    }
    if s < e {
        out.push(Tag {
            name: src[s..e].to_string(),
            range: s..e,
            in_frontmatter: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_handles_crlf_and_dots() {
        let l = locate("---\r\na: 1\r\n...\r\nx");
        let f = l.front_matter.clone().unwrap();
        assert_eq!(f.open_eol, Eol::Crlf);
        assert_eq!(f.range.0.end.0, 14);
        assert!(locate("---").front_matter.is_none());
        assert!(locate("--\n---\n").front_matter.is_none());
    }

    #[test]
    fn scalar_formatting() {
        assert_eq!(format_scalar("ok"), "ok");
        assert_eq!(format_scalar("a: b"), "\"a: b\"");
        assert_eq!(format_scalar(""), "\"\"");
        assert_eq!(format_scalar("-x"), "-x");
        assert_eq!(format_scalar("- x"), "\"- x\"");
    }

    /// Any one-line-or-not string a title can be (CJK, emoji, combining marks, controls, quotes,
    /// colons, hashes) comes back from `frontmatter_set` / `frontmatter_get` unchanged.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "an index into a short list"
    )]
    fn a_scalar_of_any_text_round_trips() {
        let alphabet: Vec<char> = "ab Z09:#-'\"\\\t\n\r\u{1}\u{7f}\u{85}[]{}&*!|>%@`,?~ 你好世界🙂👩‍👩‍👧é\u{301}\u{200d}\u{2028}"
            .chars()
            .collect();
        let mut s = 0x9E37_79B9_7F4A_7C15_u64;
        for round in 0..2000 {
            let mut v = String::new();
            for _ in 0..(round % 40) {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                v.push(alphabet[(s % alphabet.len() as u64) as usize]);
            }
            for src in [
                "",
                "---\na: 1\n---\nbody\n",
                "---\r\ntitle: old # c\r\nz: 2\r\n---\r\n",
            ] {
                let out = frontmatter_set(src, "title", &v);
                assert_eq!(
                    frontmatter_get(&out, "title").as_deref().unwrap_or(""),
                    v,
                    "{v:?} in {src:?} became {out:?}"
                );
            }
        }
    }

    // ---- the envelope model (§1.4) ----

    fn check_partition(src: &str) {
        let l = locate(src);
        let rebuilt = format!(
            "{}{}{}",
            l.bom(),
            l.front_matter_text().unwrap_or(""),
            l.body()
        );
        assert_eq!(rebuilt, src, "partition of {src:?}");
        assert!(l.bom_len == 0 || l.bom_len == 3);
        assert_eq!(
            l.bom_len == 3,
            src.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]),
            "bom_len of {src:?}"
        );
        if let Some(f) = &l.front_matter {
            assert_eq!(
                f.range.0.start.0, l.bom_len,
                "front matter starts at bom_len"
            );
            assert_eq!(l.body_start.0.0, f.range.0.end.0, "body_start");
            assert!(f.range.0.end.0 <= src.len());
            assert!(l.open_end() >= f.range.0.start.0 + 4);
            assert!(l.close_start() >= f.range.0.start.0);
        } else {
            assert_eq!(l.body_start.0.0, l.bom_len);
        }
        let _ = l.front_matter_end();
        let _ = l.neighbour_eol(ByteOffset(l.body_start.0.0));
    }

    #[test]
    fn locate_partitions_every_note_shape() {
        for src in [
            "",
            "\u{feff}",
            "body",
            "body\n",
            "---\na: 1\n---",
            "---\na: 1\n---\n",
            "---\na: 1\n---\n\nbody",
            "\u{feff}---\na: 1\n---\nbody",
            "---\r\na: 1\r\n...\r\n\r\nbody\r\n",
            "---\ntitle: T\n---\n\r\nOne.\r\nTwo.\nThree.\r\n",
            "---",
            "---\nnot closed\n",
            "a\u{feff}b\u{feff}",
            "\u{feff}\u{feff}",
        ] {
            check_partition(src);
        }
    }

    #[test]
    fn empty_and_bom_only_notes_are_valid() {
        let l = locate("");
        assert_eq!(l.bom_len, 0);
        assert!(l.front_matter.is_none());
        assert_eq!(l.body_start, BodyStart(ByteOffset(0)));
        assert_eq!(l.body(), "");
        assert_eq!(l.front_matter_end(), FrontMatterEnd(ByteOffset(0)));
        let l = locate("\u{feff}");
        assert_eq!(l.bom_len, 3);
        assert!(l.front_matter.is_none());
        assert_eq!(l.body_start, BodyStart(ByteOffset(3)));
        assert_eq!(l.body(), "");
        assert_eq!(l.bom(), "\u{feff}");
    }

    #[test]
    fn only_front_matter_ends_the_file() {
        let src = "---\na: 1\n---";
        let l = locate(src);
        let f = l.front_matter.clone().expect("front matter");
        assert_eq!(l.body_start.0.0, src.len());
        assert_eq!(f.close_eol, None);
        assert_eq!(l.body(), "");
        assert_eq!(l.front_matter_end(), FrontMatterEnd(ByteOffset(src.len())));
        assert_eq!(l.front_matter_text(), Some(src));
        // A closing EOL is body data, so a note with one starts the body there.
        let src = "---\na: 1\n---\n";
        let l = locate(src);
        assert_eq!(l.front_matter_end(), FrontMatterEnd(ByteOffset(src.len())));
        assert_eq!(l.body(), "\n");
    }

    #[test]
    fn the_three_regions_are_exact_in_a_bom_note() {
        let src = "\u{feff}---\r\ntitle: T\r\n---\r\n\r\nBody\r\n";
        let l = locate(src);
        assert_eq!(l.bom_len, 3);
        let f = l.front_matter.clone().expect("front matter");
        assert_eq!(f.range.0.start, ByteOffset(3));
        assert_eq!(f.open_eol, Eol::Crlf);
        assert_eq!(f.close_eol, Some(Eol::Crlf));
        assert_eq!(l.front_matter_text(), Some("---\r\ntitle: T\r\n---"));
        assert_eq!(l.body(), "\r\n\r\nBody\r\n");
        assert_eq!(l.front_matter_end(), FrontMatterEnd(ByteOffset(23)));
    }

    #[test]
    fn mixed_eols_are_per_line() {
        let src = "---\ntitle: T\n---\n\r\nOne. Two.\r\n";
        let l = locate(src);
        let f = l.front_matter.clone().expect("front matter");
        assert_eq!(f.open_eol, Eol::Lf);
        assert_eq!(f.close_eol, Some(Eol::Lf));
        assert!(l.body().starts_with("\n\r\nOne. Two.\r\n"));
    }

    #[test]
    fn a_mid_file_fe_ff_is_ordinary_text() {
        let src = "One. \u{feff}Two.\n";
        let l = locate(src);
        assert_eq!(l.bom_len, 0);
        assert!(l.front_matter.is_none());
        assert_eq!(l.body(), src);
        let src = "---\ntitle: \u{feff}X\n---\nBody \u{feff}\n";
        let l = locate(src);
        assert_eq!(l.bom_len, 0);
        assert!(l.front_matter.is_some());
        assert_eq!(l.body(), "\nBody \u{feff}\n");
    }

    #[test]
    fn neighbour_eol_reads_the_line_before_then_after() {
        let crlf = locate("a\r\nb\r\n");
        assert_eq!(neighbour_of(&crlf, 3), Eol::Crlf);
        let lf = locate("a\nb\n");
        assert_eq!(neighbour_of(&lf, 2), Eol::Lf);
        let mixed = locate("---\nt: 1\n---\n\r\nb\r\n");
        // At the body start the closing fence's LF is the neighbour.
        assert_eq!(neighbour_of(&mixed, mixed.body_start.0.0), Eol::Lf);
        let mixed = locate("---\r\nt: 1\r\n---\r\n\nb\n");
        assert_eq!(neighbour_of(&mixed, mixed.body_start.0.0), Eol::Crlf);
        // Nothing before or after: the front matter's opening EOL.
        let only = locate("---\r\n---");
        assert_eq!(neighbour_of(&only, only.body_start.0.0), Eol::Crlf);
        let empty = locate("");
        assert_eq!(neighbour_of(&empty, 0), Eol::Lf);
    }

    fn neighbour_of(l: &NoteLayout<'_>, at: usize) -> Eol {
        l.neighbour_eol(ByteOffset(at))
    }

    #[test]
    fn a_utf16_bom_cannot_reach_the_core() {
        for bytes in [
            vec![0xFF, 0xFE, b'h', 0x00, b'i', 0x00],
            vec![0xFE, 0xFF, 0x00, b'h', 0x00, b'i'],
        ] {
            assert!(
                std::str::from_utf8(&bytes).is_err(),
                "a UTF-16 file must not decode as UTF-8"
            );
        }
    }

    #[test]
    fn unquote_escapes() {
        assert_eq!(unquote("\"a\\u0001b\\x41\\u{\""), "a\u{1}bAu{");
        assert_eq!(unquote("\"a\\nb\""), "a\nb");
        assert_eq!(unquote("'it''s'"), "it's");
    }
}
