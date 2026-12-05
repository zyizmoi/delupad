//! YAML frontmatter: locate it and edit single keys by string splice.

use crate::links::Tag;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::ops::Range;

mod list;
mod relations;

pub use list::frontmatter_get_list;
pub use relations::{
    FrontmatterEdit, RelationKey, Splice, add_relation, frontmatter_link_add,
    frontmatter_link_remove, frontmatter_links, remove_relation,
};

/// The leading `---` block of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frontmatter {
    /// Byte range from the opening `---` to the end of the closing fence (line ending excluded).
    pub range: Range<usize>,
    /// The text between the fences, including its line endings.
    pub raw: String,
}

/// Byte layout of the frontmatter block. Every offset is into the original `src`, BOM included.
pub(crate) struct Layout {
    /// Start of the opening fence (after a BOM, when there is one).
    pub start: usize,
    /// Start of the first line after the opening fence.
    pub open_end: usize,
    /// Start of the closing fence line.
    pub close_start: usize,
    /// End of the closing fence line, line ending excluded.
    pub close_end: usize,
    pub eol: &'static str,
}

impl Layout {
    pub(crate) fn to_frontmatter(&self, src: &str) -> Frontmatter {
        Frontmatter {
            range: self.start..self.close_end,
            raw: src[self.open_end..self.close_start].to_string(),
        }
    }
}

/// The dominant line ending of `src`, judged by its first line break.
pub(crate) fn detect_eol(src: &str) -> &'static str {
    match src.find('\n') {
        Some(i) if i > 0 && src.as_bytes()[i - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

fn trim_eol(s: &str) -> &str {
    s.trim_end_matches(['\n', '\r'])
}

/// Finds a leading frontmatter block (`---` ... `---` or `...`), if the note has one. A UTF-8 BOM
/// before the opening fence is not part of the block, but must not hide it from the body scan.
pub(crate) fn locate(src: &str) -> Option<Layout> {
    let start = usize::from(src.starts_with('\u{feff}')) * 3;
    let src = src.get(start..)?;
    let first_end = src.find('\n')?;
    if src[..first_end].trim_end_matches([' ', '\t', '\r']) != "---" {
        return None;
    }
    let eol = if src[..first_end].ends_with('\r') {
        "\r\n"
    } else {
        "\n"
    };
    let open_end = start + first_end + 1;
    let mut pos = open_end;
    for line in src[first_end + 1..].split_inclusive('\n') {
        let content = trim_eol(line);
        let t = content.trim_end_matches([' ', '\t']);
        if t == "---" || t == "..." {
            return Some(Layout {
                start,
                open_end,
                close_start: pos,
                close_end: pos + content.len(),
                eol,
            });
        }
        pos += line.len();
    }
    None
}

/// Byte offset where the Markdown body begins (after the frontmatter, or 0).
pub(crate) fn body_start(src: &str) -> usize {
    locate(src).map_or(0, |l| l.close_end)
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

fn find_key(src: &str, layout: &Layout, key: &str) -> Option<KeyLine> {
    let mut pos = layout.open_end;
    let mut lines = src[layout.open_end..layout.close_start]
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
    let layout = locate(src)?;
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
    let Some(layout) = locate(src) else {
        let eol = detect_eol(src);
        let bom = if src.starts_with('\u{feff}') {
            &src[..3]
        } else {
            ""
        };
        let body = &src[bom.len()..];
        return format!("{bom}---{eol}{key}: {v}{eol}---{eol}{body}");
    };
    let Some(k) = find_key(src, &layout, key) else {
        let mut out = String::with_capacity(src.len() + key.len() + v.len() + 4);
        out.push_str(&src[..layout.close_start]);
        let _ = write!(out, "{key}: {v}{}", layout.eol);
        out.push_str(&src[layout.close_start..]);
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
    let Some(layout) = locate(src) else {
        return KeyValue::Absent;
    };
    let Some(k) = find_key(src, &layout, key) else {
        return KeyValue::Absent;
    };
    let raw = &src[k.value.clone()];
    if raw.is_empty() || raw.starts_with(['|', '>']) || k.cont_end > k.next_line {
        return KeyValue::Other;
    }
    KeyValue::Scalar(unquote(raw))
}

/// The byte offset just after the closing fence line of a leading frontmatter block, its line
/// ending included (`None` without a block). The one place the app finds where a block ends.
///
/// ```
/// assert_eq!(delu_md::frontmatter_end("---\na: 1\n...\nbody"), Some(13));
/// assert_eq!(delu_md::frontmatter_end("body"), None);
/// ```
#[must_use]
pub fn frontmatter_end(src: &str) -> Option<usize> {
    let l = locate(src)?;
    let rest = &src[l.close_end..];
    Some(
        l.close_end
            + if rest.starts_with("\r\n") {
                2
            } else {
                usize::from(rest.starts_with('\n'))
            },
    )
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
    let Some(layout) = locate(src) else {
        return src.to_string();
    };
    let Some(k) = find_key(src, &layout, key) else {
        return src.to_string();
    };
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..k.line_start]);
    out.push_str(&src[k.cont_end..]);
    out
}

/// Tags declared in the frontmatter `tags:` (or `tag:`) key: flow list, block list or scalar.
pub(crate) fn tags(src: &str) -> Vec<Tag> {
    let Some(layout) = locate(src) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for key in ["tags", "tag"] {
        let Some(k) = find_key(src, &layout, key) else {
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
        let l = locate("---\r\na: 1\r\n...\r\nx").unwrap();
        assert_eq!(l.eol, "\r\n");
        assert_eq!(l.close_end, 14);
        assert!(locate("---").is_none());
        assert!(locate("--\n---\n").is_none());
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

    #[test]
    fn unquote_escapes() {
        assert_eq!(unquote("\"a\\u0001b\\x41\\u{\""), "a\u{1}bAu{");
        assert_eq!(unquote("\"a\\nb\""), "a\nb");
        assert_eq!(unquote("'it''s'"), "it's");
    }
}
