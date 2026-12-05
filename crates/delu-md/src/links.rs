//! Wikilinks, markdown links to notes, and tags.

use crate::blocks::options;
use crate::frontmatter::{self, NoteLayout};
use pulldown_cmark::{Event, LinkType, Parser, Tag as MdTag, TagEnd};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Which syntax a link was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum LinkKind {
    /// `[[...]]` or `![[...]]`.
    Wiki,
    /// `[text](note.md)` or `![alt](note.md)`.
    Markdown,
}

/// A link to another note (or to a heading or block in it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiLink {
    /// Note name or path; empty for same-note links like `[[#Heading]]`. Markdown links have
    /// `.md` removed and `%20`-style escapes decoded.
    pub target: String,
    /// The part after `#`, for heading links.
    pub heading: Option<String>,
    /// The id after `#^`, for block links.
    pub block: Option<String>,
    /// Display text after `|` (wikilinks only).
    pub alias: Option<String>,
    /// True for embeds (`![[...]]`, `![](...)`).
    pub embed: bool,
    /// Which syntax was used.
    pub kind: LinkKind,
    /// Byte range of the whole link in the source.
    pub range: Range<usize>,
}

/// A `#tag` or frontmatter tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tag {
    /// Tag name without `#`, such as `project/alpha`.
    pub name: String,
    /// Byte range (inline tags include the `#`).
    pub range: Range<usize>,
    /// True if it came from the frontmatter `tags:` key.
    pub in_frontmatter: bool,
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |x: u8| {
            char::from(x)
                .to_digit(16)
                .and_then(|d| u8::try_from(d).ok())
        };
        if c == b'%'
            && let (Some(h), Some(l)) = (
                b.get(i + 1).copied().and_then(hex),
                b.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(c);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn split_fragment(target: &str) -> (String, Option<String>, Option<String>) {
    match target.split_once('#') {
        None => (target.trim().to_string(), None, None),
        Some((t, frag)) => match frag.strip_prefix('^') {
            Some(id) => (t.trim().to_string(), None, Some(id.to_string())),
            None => (t.trim().to_string(), Some(frag.to_string()), None),
        },
    }
}

fn wiki_link(raw: &str, embed: bool, range: Range<usize>) -> Option<WikiLink> {
    let inner = raw
        .strip_prefix('!')
        .unwrap_or(raw)
        .strip_prefix("[[")?
        .strip_suffix("]]")?;
    let (target, alias) = match inner.split_once('|') {
        Some((t, a)) => (t, Some(a.to_string())),
        None => (inner, None),
    };
    let (target, heading, block) = split_fragment(target);
    Some(WikiLink {
        target,
        heading,
        block,
        alias,
        embed,
        kind: LinkKind::Wiki,
        range,
    })
}

fn markdown_link(dest: &str, embed: bool, range: Range<usize>) -> Option<WikiLink> {
    if dest.contains("://") || dest.starts_with("mailto:") {
        return None;
    }
    let decoded = percent_decode(dest);
    let (path, heading, block) = split_fragment(&decoded);
    let stem = path
        .strip_suffix(".md")
        .or_else(|| path.strip_suffix(".MD"))?;
    Some(WikiLink {
        target: stem.to_string(),
        heading,
        block,
        alias: None,
        embed,
        kind: LinkKind::Markdown,
        range,
    })
}

/// All links to notes: wikilinks, embeds and standard links to `.md` files, in source order.
///
/// Links inside code are ignored.
///
/// ```
/// let src = "See [[Plan#Goals|the goals]] and ![[img#^abc]].";
/// let found = delu_md::links(src);
/// assert_eq!(found[0].target, "Plan");
/// assert_eq!(found[0].heading.as_deref(), Some("Goals"));
/// assert_eq!(found[0].alias.as_deref(), Some("the goals"));
/// assert!(found[1].embed && found[1].block.as_deref() == Some("abc"));
/// ```
#[must_use]
pub fn links(src: &str) -> Vec<WikiLink> {
    links_in(src, &frontmatter::locate(src))
}

fn links_in(src: &str, layout: &NoteLayout<'_>) -> Vec<WikiLink> {
    let start = layout.body_start.0.0;
    let body = src.get(start..).unwrap_or("");
    let mut out = Vec::new();
    for (ev, r) in Parser::new_ext(body, options()).into_offset_iter() {
        let range = r.start + start..r.end + start;
        let (link_type, dest, embed) = match &ev {
            Event::Start(MdTag::Link {
                link_type,
                dest_url,
                ..
            }) => (*link_type, dest_url, false),
            Event::Start(MdTag::Image {
                link_type,
                dest_url,
                ..
            }) => (*link_type, dest_url, true),
            _ => continue,
        };
        let link = match link_type {
            LinkType::WikiLink { .. } => src
                .get(range.clone())
                .and_then(|raw| wiki_link(raw, embed, range)),
            LinkType::Autolink | LinkType::Email => None,
            _ => markdown_link(dest, embed, range),
        };
        out.extend(link);
    }
    out
}

fn tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

/// Scans plain text for `#tag` starting at `#`; `prev` is the char before the text.
fn scan_text(s: &str, base: usize, mut prev: Option<char>, out: &mut Vec<Tag>) {
    let mut skip_to = 0;
    for (i, c) in s.char_indices() {
        if i >= skip_to
            && c == '#'
            && prev.is_none_or(|p| p.is_whitespace() || matches!(p, '(' | '*' | '~'))
        {
            let rest = s.get(i + 1..).unwrap_or("");
            let len = rest.find(|ch: char| !tag_char(ch)).unwrap_or(rest.len());
            let name = rest.get(..len).unwrap_or("").trim_end_matches('/');
            if !name.is_empty() && name.chars().any(|ch| !ch.is_ascii_digit()) {
                let end = i + 1 + name.len();
                out.push(Tag {
                    name: name.to_string(),
                    range: base + i..base + end,
                    in_frontmatter: false,
                });
                skip_to = end;
            }
        }
        prev = Some(c);
    }
}

/// All tags: frontmatter `tags:` first, then inline `#tag` / `#nested/tag` in source order.
///
/// Tags inside code, headings, HTML, wikilinks, URLs and anchors are ignored; a tag needs a
/// non-digit character (`#2024` is not a tag).
///
/// ```
/// let src = "---\ntags: [a, b]\n---\nText #idea/new and https://x.io/#frag\n";
/// let names: Vec<_> = delu_md::tags(src).into_iter().map(|t| t.name).collect();
/// assert_eq!(names, ["a", "b", "idea/new"]);
/// ```
#[must_use]
pub fn tags(src: &str) -> Vec<Tag> {
    tags_in(src, &frontmatter::locate(src))
}

fn tags_in(src: &str, layout: &NoteLayout<'_>) -> Vec<Tag> {
    let mut out = frontmatter::tags_in(src, layout);
    let start = layout.body_start.0.0;
    let body = src.get(start..).unwrap_or("");
    let mut skip = 0usize;
    for (ev, r) in Parser::new_ext(body, options()).into_offset_iter() {
        match &ev {
            Event::Start(MdTag::CodeBlock(_) | MdTag::Heading { .. } | MdTag::HtmlBlock) => {
                skip += 1;
            }
            Event::Start(MdTag::Link {
                link_type: LinkType::WikiLink { .. },
                ..
            }) => skip += 1,
            Event::End(TagEnd::CodeBlock | TagEnd::Heading(_) | TagEnd::HtmlBlock) => {
                skip = skip.saturating_sub(1);
            }
            Event::End(TagEnd::Link) => skip = skip.saturating_sub(usize::from(skip > 0)),
            Event::Text(_) if skip == 0 => {
                let abs = r.start + start;
                if let Some(s) = src.get(abs..r.end + start) {
                    let prev = src.get(..abs).and_then(|h| h.chars().next_back());
                    scan_text(s, abs, prev, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}
