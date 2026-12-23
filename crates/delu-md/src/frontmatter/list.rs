//! List values in the frontmatter: flow sequences, block sequences and single scalars.
//!
//! Each list value is read with a small cursor over its own text, so a malformed value yields
//! `None` instead of a partial list.

use super::{KeyValue, find_key, frontmatter_key, locate, split_key, trim_eol, unquote};

/// Reads a list value from the frontmatter key `key`.
///
/// Three forms are read, and each item may be a quoted or a plain scalar:
///
/// - a flow sequence, `tags: [a, "b c", 'd']`, which may continue on indented lines;
/// - a block sequence, `- a` lines below the key, where blank and comment-only lines are
///   skipped and the first unindented line that is not an item ends the list;
/// - a single scalar, `aliases: Solo`, read as a one-item list.
///
/// Quotes are removed, double-quoted escapes are decoded as in `frontmatter_get`, and a
/// trailing comment (a `#` after a space or tab) is ignored, so `a#b` stays whole. The value
/// must start on the key's line, or be a block sequence on the lines below it.
///
/// Returns `None` when there is no frontmatter, the key is missing, the value is empty
/// (`key:` with no items) or a block scalar (`|` or `>`), or the value is not a well-formed
/// list. `[]` is an empty list.
///
/// ```
/// use delu_md::frontmatter_get_list;
///
/// let src = "---\naliases:\n  - Ideas\n  - \"Big: Plan\"  # old name\ntags: [a, b c]\n---\n";
/// assert_eq!(frontmatter_get_list(src, "aliases").unwrap_or_default(), ["Ideas", "Big: Plan"]);
/// assert_eq!(frontmatter_get_list(src, "tags").unwrap_or_default(), ["a", "b c"]);
/// assert_eq!(frontmatter_get_list(src, "missing"), None);
/// ```
#[must_use]
pub fn frontmatter_get_list(src: &str, key: &str) -> Option<Vec<String>> {
    let layout = locate(src);
    layout.front_matter.as_ref()?;
    let line = find_key(src, &layout, key)?;
    let raw = src.get(line.value.clone())?;
    if raw.is_empty() {
        block_items(src.get(line.next_line..layout.close_start())?)
    } else if raw.starts_with('[') {
        flow_items(src.get(line.value.start..line.cont_end)?)
    } else if raw.starts_with(['|', '>']) {
        None
    } else {
        match line_scalar(raw)? {
            Item::Value(value) => Some(vec![value]),
            Item::Empty => None,
        }
    }
}

/// Every top-level key of the frontmatter with what it holds, in the order written, for showing
/// them to someone. A repeated key is listed once, with its first value.
///
/// A scalar is one value and a list one per item. A block scalar (`|`, `>`) is one value of its
/// lines, and anything else, such as a nested map, one value per line as written. A key that holds
/// nothing has no values.
///
/// ```
/// use delu_md::frontmatter_properties;
///
/// let src = "---\nstatus: draft\ntags: [a, b]\nempty:\n---\nBody\n";
/// let found = frontmatter_properties(src);
/// assert_eq!(found[0], ("status".to_owned(), vec!["draft".to_owned()]));
/// assert_eq!(found[1].1, ["a", "b"]);
/// assert!(found[2].1.is_empty());
/// ```
#[must_use]
pub fn frontmatter_properties(src: &str) -> Vec<(String, Vec<String>)> {
    let layout = locate(src);
    let Some(inner) = src.get(layout.open_end()..layout.close_start()) else {
        return Vec::new();
    };
    if layout.front_matter.is_none() {
        return Vec::new();
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in inner.lines() {
        let Some((key, _)) = split_key(trim_eol(line)) else {
            continue;
        };
        if !out.iter().any(|(k, _)| k == key) {
            out.push((key.to_owned(), values(src, key)));
        }
    }
    out
}

/// The values of one key that is there, as [`frontmatter_properties`] lists them.
fn values(src: &str, key: &str) -> Vec<String> {
    let layout = locate(src);
    let Some(line) = find_key(src, &layout, key) else {
        return Vec::new();
    };
    let raw = src.get(line.value.clone()).unwrap_or_default();
    let below = src.get(line.next_line..line.cont_end).unwrap_or_default();
    let lines = || {
        below
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
    };
    // A bare link is not the list its brackets would make it.
    if raw.starts_with("[[") && !raw.starts_with("[[[") {
        return vec![raw.to_owned()];
    }
    if raw.starts_with(['|', '>']) {
        let text = lines().collect::<Vec<_>>().join(" ");
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![text]
        };
    }
    if let Some(items) = frontmatter_get_list(src, key) {
        // A scalar that runs on to further lines holds them all.
        let runs_on = !raw.is_empty()
            && !raw.starts_with('[')
            && matches!(frontmatter_key(src, key), KeyValue::Other);
        return if runs_on {
            vec![
                std::iter::once(raw)
                    .chain(lines())
                    .collect::<Vec<_>>()
                    .join(" "),
            ]
        } else {
            items
        };
    }
    std::iter::once(raw)
        .filter(|r| !r.is_empty() && *r != "[]")
        .chain(lines())
        .map(|l| unquote(l.strip_prefix("- ").unwrap_or(l)))
        .collect()
}

/// Items of a block sequence in `lines`: each `- item` line, up to the first unindented
/// line that is not an item. Indented lines that are not items are not a list.
fn block_items(lines: &str) -> Option<Vec<String>> {
    let mut items = Vec::new();
    for line in lines.split_inclusive('\n') {
        let content = trim_eol(line);
        let trimmed = content.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed
            .strip_prefix('-')
            .filter(|r| r.is_empty() || r.starts_with([' ', '\t']))
        else {
            if content.starts_with([' ', '\t']) {
                return None;
            }
            break;
        };
        if let Item::Value(value) = line_scalar(rest)? {
            items.push(value);
        }
    }
    (!items.is_empty()).then_some(items)
}

/// Items of a flow sequence whose text starts at its `[`. Only blanks or a comment may follow
/// the closing `]` on its line. A trailing comma is allowed.
fn flow_items(text: &str) -> Option<Vec<String>> {
    let mut cur = Cursor::new(text.strip_prefix('[')?);
    let mut items = Vec::new();
    loop {
        cur.skip_blank();
        if cur.eat(']') {
            break;
        }
        items.push(cur.flow_scalar()?);
        cur.skip_blank();
        if cur.eat(']') {
            break;
        }
        if !cur.eat(',') {
            return None;
        }
    }
    cur.at_line_end().then_some(items)
}

/// What one scalar line holds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// Nothing before the comment, such as `-` alone.
    Empty,
    /// A scalar.
    Value(String),
}

/// One scalar from `text`, a single line that may hold a trailing comment.
///
/// `None` is a syntax error, such as text after a closing quote.
fn line_scalar(text: &str) -> Option<Item> {
    let mut cur = Cursor::new(text);
    cur.skip_spaces();
    let item = match cur.peek() {
        None | Some('#') => Item::Empty,
        Some('"') => Item::Value(cur.double_quoted()?),
        Some('\'') => Item::Value(cur.single_quoted()?),
        Some(_) => Item::Value(cur.plain(false).to_owned()),
    };
    cur.at_line_end().then_some(item)
}

/// A read position in the text of one list value.
struct Cursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    /// Consumes `want` if it is next.
    fn eat(&mut self, want: char) -> bool {
        let next = self.peek() == Some(want);
        if next {
            self.bump();
        }
        next
    }

    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.bump();
        }
    }

    /// Skips whitespace, line breaks and comments, which may run across lines.
    fn skip_blank(&mut self) {
        loop {
            match self.peek() {
                Some('#') => {
                    while let Some(c) = self.bump() {
                        if c == '\n' {
                            break;
                        }
                    }
                }
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                _ => break,
            }
        }
    }

    /// True when only blanks, or a comment, remain on the current line.
    fn at_line_end(&self) -> bool {
        let line = self.rest().split('\n').next().unwrap_or_default().trim();
        line.is_empty() || line.starts_with('#')
    }

    /// A scalar inside a flow sequence. An empty plain scalar (as in `[a,,b]`) is an error.
    fn flow_scalar(&mut self) -> Option<String> {
        match self.peek() {
            Some('"') => self.double_quoted(),
            Some('\'') => self.single_quoted(),
            _ => {
                let text = self.plain(true);
                (!text.is_empty()).then(|| text.to_owned())
            }
        }
    }

    /// A plain scalar: it ends at a line break, at a ` #` comment and, in flow context, at
    /// `,` or `]`. Trailing blanks are not part of it.
    fn plain(&mut self, flow: bool) -> &'a str {
        let start = self.pos;
        let mut end = start;
        let mut after_blank = false;
        while let Some(c) = self.peek() {
            let stop = c == '\n' || (flow && matches!(c, ',' | ']')) || (after_blank && c == '#');
            if stop {
                break;
            }
            self.bump();
            if !c.is_whitespace() {
                end = self.pos;
            }
            after_blank = c.is_whitespace();
        }
        self.src.get(start..end).unwrap_or("")
    }

    /// A double-quoted scalar; `\"` does not close it. Errors when it is never closed.
    fn double_quoted(&mut self) -> Option<String> {
        let start = self.pos;
        self.bump();
        let mut escaped = false;
        while let Some(c) = self.bump() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                return self.src.get(start..self.pos).map(unquote);
            }
        }
        None
    }

    /// A single-quoted scalar; `''` stands for one quote. Errors when it is never closed.
    fn single_quoted(&mut self) -> Option<String> {
        let start = self.pos;
        self.bump();
        while let Some(c) = self.bump() {
            if c == '\'' && !self.eat('\'') {
                return self.src.get(start..self.pos).map(unquote);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn properties_read_every_form_in_order() {
        let src = "---\ntitle: \"A: b\" # c\ntags:\n  - x\n  - \"[[Other]]\"\nrelated: [[Plan]]\n\
                   note: >\n  one\n  two\nmeta:\n  who: me\nlong: one\n  two\nnone: []\ntags: y\n---\nk: v\n";
        let found = frontmatter_properties(src);
        let expected: [(&str, &[&str]); 7] = [
            ("title", &["A: b"]),
            ("tags", &["x", "[[Other]]"]),
            ("related", &["[[Plan]]"]),
            ("note", &["one two"]),
            ("meta", &["who: me"]),
            ("long", &["one two"]),
            ("none", &[]),
        ];
        let expected: Vec<(String, Vec<String>)> = expected
            .iter()
            .map(|(k, v)| ((*k).to_owned(), owned(v)))
            .collect();
        assert_eq!(found, expected);
        for none in ["no frontmatter\nk: v\n", "---\nopen: never closed\n"] {
            assert_eq!(frontmatter_properties(none).len(), 0);
        }
    }

    proptest::proptest! {
        #[test]
        fn properties_never_panic(src in "---\n(\\PC{0,12}(: |\n|  - |\\[|\\]|\"|>)){0,12}\n---\n") {
            let found = frontmatter_properties(&src);
            let mut keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
            keys.sort_unstable();
            keys.dedup();
            proptest::prop_assert_eq!(keys.len(), found.len(), "a key is listed once");
            proptest::prop_assert!(keys.iter().all(|key| src.contains(key)));
        }
    }

    #[test]
    fn flow_items_read_quotes_commas_and_comments() {
        assert_eq!(
            flow_items(r#"[a, "b c", 'd''e', f]"#),
            Some(owned(&["a", "b c", "d'e", "f"]))
        );
        assert_eq!(flow_items("[a, b,]"), Some(owned(&["a", "b"])));
        assert_eq!(flow_items("[]"), Some(Vec::new()));
        assert_eq!(flow_items("[ ]  # none"), Some(Vec::new()));
        assert_eq!(flow_items("[a#b, c #d\n]"), Some(owned(&["a#b", "c"])));
        assert_eq!(
            flow_items("[a, # first\n  \"b\",\n  c # last\n  ]"),
            Some(owned(&["a", "b", "c"]))
        );
    }

    #[test]
    fn flow_items_reject_malformed_lists() {
        for bad in [
            "[a",
            "[a b",
            "[,a]",
            "[a,,b]",
            "[a] x",
            "[\"open]",
            "[#a]",
            "[\"a\" b]",
        ] {
            assert_eq!(flow_items(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn block_items_stop_at_next_key_and_skip_noise() {
        let text = "  - a\n\n  # note\n- \"b\"  # c\n  -\ntags: [x]\n";
        assert_eq!(block_items(text), Some(owned(&["a", "b"])));
        assert_eq!(
            block_items("  x: 1\n"),
            None,
            "nested mapping is not a list"
        );
        assert_eq!(block_items("  - a \"x\"\n"), Some(owned(&["a \"x\""])));
        assert_eq!(block_items("  - \"a\" junk\n"), None);
        assert_eq!(block_items("tags: x\n"), None, "no items");
        assert_eq!(block_items(""), None);
    }

    #[test]
    fn line_scalar_reads_one_item() {
        assert_eq!(line_scalar(""), Some(Item::Empty));
        assert_eq!(line_scalar("   # only a comment"), Some(Item::Empty));
        assert_eq!(
            line_scalar(" \"a\"  # c"),
            Some(Item::Value("a".to_owned()))
        );
        assert_eq!(line_scalar("a#b"), Some(Item::Value("a#b".to_owned())));
        assert_eq!(line_scalar("a #b"), Some(Item::Value("a".to_owned())));
        assert_eq!(line_scalar("'it''s' x"), None);
        assert_eq!(line_scalar("\"open"), None);
        assert_eq!(line_scalar("\"a\" b"), None);
    }

    #[test]
    fn quoted_scalars_decode_escapes() {
        let mut c = Cursor::new(r#""a\"b\\c\td" rest"#);
        assert_eq!(c.double_quoted().as_deref(), Some("a\"b\\c\td"));
        assert_eq!(c.rest(), " rest");
        assert_eq!(Cursor::new("\"open\\\"").double_quoted(), None);
        assert_eq!(Cursor::new("'open").single_quoted(), None);
        assert_eq!(
            Cursor::new("'a''b'").single_quoted().as_deref(),
            Some("a'b")
        );
    }

    #[test]
    fn at_line_end_allows_only_blanks_or_comment() {
        assert!(Cursor::new("  ").at_line_end());
        assert!(Cursor::new(" # c\nnext").at_line_end());
        assert!(!Cursor::new(" x").at_line_end());
    }
}
