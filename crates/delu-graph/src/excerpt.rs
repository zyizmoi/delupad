//! The first lines of a note's body as plain text, for the Graph's close-zoom excerpt
//! (`docs/plans/graph-zoom-into-note.md` slice 1). Pure and wasm-safe: the caller reads the
//! note's head and this walks it with the Markdown parser the editor uses, so frontmatter,
//! headings and block kinds are told apart the way the editor tells them. One string is
//! allocated; nothing is written anywhere.

use delu_md::{Block, BlockKind};

/// How many characters an excerpt holds at most.
pub const EXCERPT_CHARS: usize = 160;

/// The first text of a note's body as plain text: frontmatter skipped, Markdown marks
/// removed, whitespace runs collapsed to one space, cut at `max_chars` on a character
/// boundary. `None` when the note has no body text (empty, or only images, tables, code
/// or math).
///
/// A first block whose text repeats `title` (the heading many notes open with) is skipped,
/// so the excerpt starts at what follows it.
///
/// ```
/// use delu_graph::excerpt;
/// assert_eq!(
///     excerpt("# Parking\n\nCars are **parked** everywhere [[here]].\n", "Parking", 160).as_deref(),
///     Some("Cars are parked everywhere here.")
/// );
/// assert_eq!(excerpt("![alt](pic.png)\n", "Pic", 160), None);
/// ```
#[must_use]
pub fn excerpt(markdown: &str, title: &str, max_chars: usize) -> Option<String> {
    if max_chars == 0 {
        return None;
    }
    let src = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let doc = delu_md::parse(src);
    let want = normalize(title);
    let mut out = String::new();
    let mut count = 0usize;
    let mut first = true;
    for block in doc.blocks() {
        if count >= max_chars {
            break;
        }
        let Some(text) = block_text(src, block) else {
            continue;
        };
        let flat = normalize(&text);
        if flat.is_empty() {
            continue;
        }
        if first {
            first = false;
            if !want.is_empty() && flat.to_lowercase() == want.to_lowercase() {
                // The note opens by repeating its title: the excerpt starts after it.
                continue;
            }
        }
        for ch in flat.chars() {
            if count >= max_chars {
                break;
            }
            out.push(ch);
            count += 1;
        }
        if count < max_chars && !out.ends_with(' ') {
            out.push(' ');
            count += 1;
        }
    }
    let out = out.trim_end().to_owned();
    (!out.is_empty()).then_some(out)
}

/// Whitespace runs become one space; the ends are trimmed.
fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true; // trims the start as a side effect
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(ch);
            space = false;
        }
    }
    out.trim_end().to_owned()
}

/// The plain text a block contributes, or `None` when the block is skipped: code, tables,
/// math, HTML, breaks, footnotes, id lines and image-only paragraphs.
fn block_text(src: &str, block: &Block) -> Option<String> {
    if block.is_id_line {
        return None;
    }
    match &block.kind {
        BlockKind::CodeBlock { .. }
        | BlockKind::Table
        | BlockKind::Math
        | BlockKind::Html
        | BlockKind::ThematicBreak
        | BlockKind::Footnote { .. } => None,
        BlockKind::Paragraph if image_only(block.slice(src).unwrap_or("")) => None,
        _ => Some(block.text.clone()),
    }
}

/// True when a paragraph is nothing but an image (Markdown, wikilink embed or `<img>`),
/// so its alt text never becomes an excerpt.
fn image_only(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.is_empty() {
        return true;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("<img") {
        return true;
    }
    if let Some(rest) = raw.strip_prefix("![") {
        // `![alt](target)` or `![[target]]`, with nothing after it.
        if let Some((_, after)) = rest.split_once("](") {
            let after = after.trim();
            return after
                .strip_suffix(')')
                .is_some_and(|t| !t.trim().is_empty() && !t.contains(')'));
        }
        if raw.starts_with("![[") {
            return raw.trim_end().strip_suffix("]]").is_some();
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_is_skipped() {
        let md = "---\ntitle: Parking\ntags: [city]\n---\n\nCars everywhere.\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere.")
        );
    }

    #[test]
    fn a_first_heading_equal_to_the_title_is_skipped() {
        let md = "# Parking\n\nCars everywhere.\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere.")
        );
        // Case and surrounding space do not matter.
        let md = "##  parking \n\nCars everywhere.\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere.")
        );
    }

    #[test]
    fn a_different_first_heading_is_kept_as_text() {
        let md = "# Morning\n\nCars everywhere.\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Morning Cars everywhere.")
        );
    }

    #[test]
    fn a_first_line_repeating_the_title_is_skipped() {
        let md = "Parking\n\nCars everywhere.\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere.")
        );
    }

    #[test]
    fn marks_are_removed_and_a_link_keeps_its_text() {
        let md = "# T\n\nSome *emph* and **bold** and `code` and [a link](https://example.test/x) \
                  and [[Elsewhere|see there]] and ~~gone~~.\n";
        assert_eq!(
            excerpt(md, "T", EXCERPT_CHARS).as_deref(),
            Some("Some emph and bold and code and a link and see there and gone.")
        );
    }

    #[test]
    fn list_and_quote_markers_are_dropped() {
        let md = "- first item\n- second item\n\n> quoted words\n\n1. numbered\n";
        assert_eq!(
            excerpt(md, "T", EXCERPT_CHARS).as_deref(),
            Some("first item second item quoted words numbered")
        );
    }

    #[test]
    fn an_image_only_or_table_only_note_gives_none() {
        assert_eq!(excerpt("![alt text](pic.png)\n", "T", EXCERPT_CHARS), None);
        assert_eq!(excerpt("![[pic.png]]\n", "T", EXCERPT_CHARS), None);
        assert_eq!(
            excerpt("| a | b |\n|---|---|\n| 1 | 2 |\n", "T", EXCERPT_CHARS),
            None
        );
        assert_eq!(
            excerpt("```rust\nlet x = 1;\n```\n", "T", EXCERPT_CHARS),
            None
        );
        assert_eq!(excerpt("$$\nx^2\n$$\n", "T", EXCERPT_CHARS), None);
        assert_eq!(excerpt("", "T", EXCERPT_CHARS), None);
        assert_eq!(excerpt("   \n\n", "T", EXCERPT_CHARS), None);
    }

    #[test]
    fn skipped_blocks_do_not_end_the_search() {
        let md = "![alt](pic.png)\n\n```\ncode\n```\n\nReal words.\n";
        assert_eq!(
            excerpt(md, "T", EXCERPT_CHARS).as_deref(),
            Some("Real words.")
        );
    }

    #[test]
    fn cut_at_160_characters_on_a_char_boundary() {
        let md = "word ".repeat(60);
        let got = excerpt(&md, "T", EXCERPT_CHARS).expect("text");
        assert_eq!(
            got.chars().count(),
            159,
            "160 cut, trailing space trimmed: {got:?}"
        );
        assert!(!got.ends_with(' '), "{got:?}");
        assert_eq!(excerpt("hello world", "T", 5).as_deref(), Some("hello"));
        assert_eq!(excerpt("hello", "T", 0), None);
    }

    #[test]
    fn cjk_emoji_and_rtl_cut_on_a_char_boundary() {
        let cjk = "\u{4e2d}\u{6587}".repeat(120); // 240 chars, no spaces
        let got = excerpt(&cjk, "T", EXCERPT_CHARS).expect("text");
        assert_eq!(got.chars().count(), 160);

        let emoji = "\u{1f600}".repeat(200);
        let got = excerpt(&emoji, "T", EXCERPT_CHARS).expect("text");
        assert_eq!(got.chars().count(), 160);

        let rtl = "\u{0633}\u{0644}\u{0627}\u{0645} ".repeat(60);
        let got = excerpt(&rtl, "T", EXCERPT_CHARS).expect("text");
        assert_eq!(got.chars().count(), 159, "160 cut, trailing space trimmed");
        assert!(got.starts_with('\u{0633}'));
    }

    #[test]
    fn crlf_and_a_bom_are_handled() {
        let md = "\u{feff}# Parking\r\n\r\nCars\r\neverywhere.\r\n";
        assert_eq!(
            excerpt(md, "Parking", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere.")
        );
    }

    #[test]
    fn whitespace_runs_become_one_space() {
        let md = "Cars\n\n   everywhere\t now.\n";
        assert_eq!(
            excerpt(md, "T", EXCERPT_CHARS).as_deref(),
            Some("Cars everywhere now.")
        );
    }
}
