//! Titles and word counts.

use crate::blocks::{BlockKind, parse};
use crate::frontmatter::frontmatter_get;

/// The note's title: its first H1, else the frontmatter `title`, else `file_stem`.
///
/// ```
/// assert_eq!(delu_md::title("# Hello\n", "x"), "Hello");
/// assert_eq!(delu_md::title("---\ntitle: T\n---\ntext", "x"), "T");
/// assert_eq!(delu_md::title("text", "my-note"), "my-note");
/// ```
#[must_use]
pub fn title(src: &str, file_stem: &str) -> String {
    let doc = parse(src);
    let h1 = doc
        .blocks()
        .iter()
        .find(|b| matches!(b.kind, BlockKind::Heading { level: 1 }) && !b.text.is_empty());
    if let Some(b) = h1 {
        return b.text.clone();
    }
    frontmatter_get(src, "title")
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| file_stem.to_string())
}

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c), 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x2_0000..=0x2_FFFF)
}

/// Counts words: runs of letters and digits (apostrophes and hyphens inside a word keep it
/// whole), plus one per CJK character. Punctuation and emoji do not count.
///
/// ```
/// assert_eq!(delu_md::word_count("It's a well-known fact."), 4);
/// assert_eq!(delu_md::word_count("你好 world"), 3);
/// ```
#[must_use]
pub fn word_count(text: &str) -> usize {
    let mut count = 0;
    let mut in_word = false;
    for c in text.chars() {
        if is_cjk(c) {
            count += 1;
            in_word = false;
        } else if c.is_alphanumeric() {
            if !in_word {
                count += 1;
                in_word = true;
            }
        } else if !matches!(c, '\'' | '\u{2019}' | '-') {
            in_word = false;
        }
    }
    count
}
