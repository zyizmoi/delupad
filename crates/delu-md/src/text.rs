//! Titles and word counts.

use crate::blocks::{BlockKind, parse};
use crate::frontmatter::frontmatter_get;

/// Puts a backslash before a Markdown marker at the start of a line, so spoken text stays a
/// paragraph: `1. we need the data` becomes `1\. we need the data`. It changes how the line is
/// read, not what it says. Lines that start with an ordinary word are returned unchanged, and
/// each line of a multi-line paragraph is handled alone.
///
/// ```
/// assert_eq!(delu_md::escape_line_start("1. we need the data"), "1\\. we need the data");
/// assert_eq!(delu_md::escape_line_start("- maybe"), "\\- maybe");
/// assert_eq!(delu_md::escape_line_start("rent caps"), "rent caps");
/// ```
#[must_use]
pub fn escape_line_start(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match marker_at(line) {
            Some(pos) => {
                out.push_str(line.get(..pos).unwrap_or(""));
                out.push('\\');
                out.push_str(line.get(pos..).unwrap_or(""));
            }
            None => out.push_str(line),
        }
    }
    out
}

/// The byte offset where a backslash must go to defuse a line start, if any.
fn marker_at(line: &str) -> Option<usize> {
    let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = line.get(lead..)?;
    let first = rest.chars().next()?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let all_of = |c: char| rest.trim_end().chars().all(|x| x == c);
    let hit = match first {
        '#' | '-' | '*' | '+' | '>' | '|' | '<' => true,
        '`' | '~' => rest.starts_with("```") || rest.starts_with("~~~"),
        '_' | '=' => all_of(first),
        '$' => rest.starts_with("$$"),
        '[' => rest.starts_with("[^"),
        c if c.is_ascii_digit() => rest
            .get(digits..)
            .is_some_and(|r| r.starts_with('.') || r.starts_with(')')),
        _ => false,
    };
    if !hit {
        return None;
    }
    // A number: the backslash goes before the dot or bracket (`1\.`); anything else, before it.
    Some(lead + if first.is_ascii_digit() { digits } else { 0 })
}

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

#[cfg(test)]
mod tests {
    #[test]
    fn every_marker_line_stays_a_paragraph_when_escaped() {
        for line in [
            "# heading",
            "- item",
            "* item",
            "+ item",
            "> quote",
            "1. one",
            "12) twelve",
            "| a | b |",
            "<div>x</div>",
            "```code",
            "~~~",
            "___",
            "===",
            "$$ x",
            "[^1]: note",
            "plain words",
        ] {
            let esc = super::escape_line_start(line);
            let doc = crate::parse(&esc);
            assert_eq!(doc.blocks().len(), 1, "{line:?} -> {esc:?}");
            assert!(
                matches!(doc.blocks()[0].kind, crate::BlockKind::Paragraph),
                "{line:?} -> {esc:?}"
            );
        }
    }
}
