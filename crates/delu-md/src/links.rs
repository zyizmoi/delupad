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

/// How an address is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddressForm {
    /// `(to.md)`, or after `[r]:`.
    Bare,
    /// `(<to.md>)`.
    Angle,
    /// `<img src="to.png">`.
    Attribute,
}

/// Where a note names another file: the address of a link or a picture, in `[a](…)`, in a
/// reference definition or in an `<img>` tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// The address's bytes in the source, without its `<…>` or quotes.
    pub range: Range<usize>,
    /// The address as a reader takes it: escapes and entities resolved.
    pub url: String,
    /// Shown as a picture.
    pub picture: bool,
    /// How it is written.
    pub form: AddressForm,
}

impl Address {
    /// `url` written as this address was, to put at [`range`](Self::range).
    ///
    /// ```
    /// let src = "[a](<to.md> \"title\")";
    /// let found = delu_md::addresses(src);
    /// assert_eq!(found[0].written("my page.md"), "my page.md");
    /// ```
    #[must_use]
    pub fn written(&self, url: &str) -> String {
        match self.form {
            AddressForm::Bare => url
                .replace(' ', "%20")
                .replace('(', "%28")
                .replace(')', "%29")
                .replace('<', "%3C"),
            AddressForm::Angle => url.replace('<', "\\<").replace('>', "\\>"),
            AddressForm::Attribute => url
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;")
                .replace('<', "&lt;"),
        }
    }
}

/// Every address of a link or picture, in source order: what has to change when a file it leads to
/// moves, and nothing else. `[[…]]` links name their target and are not among them, nor is
/// anything inside code.
///
/// ```
/// let src = "![cat](pics/cat.png) and [the plan][p].\n\n[p]: plan.md \"Plan\"\n";
/// let found: Vec<_> = delu_md::addresses(src).into_iter().map(|a| a.url).collect();
/// assert_eq!(found, ["pics/cat.png", "plan.md"]);
/// ```
#[must_use]
pub fn addresses(src: &str) -> Vec<Address> {
    let start = frontmatter::locate(src).body_start.0.0;
    let body = src.get(start..).unwrap_or("");
    let parser = Parser::new_ext(body, options());
    let defined: Vec<(Range<usize>, String)> = parser
        .reference_definitions()
        .iter()
        .map(|(_, d)| (d.span.clone(), d.dest.to_string()))
        .collect();
    let mut out = Vec::new();
    // The links and pictures being read, each with where the words inside it end.
    let mut open: Vec<(usize, LinkType, String, bool)> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for (ev, r) in parser.into_offset_iter() {
        match ev {
            Event::Start(MdTag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                open.push((r.start + 1, link_type, dest_url.to_string(), false));
                continue;
            }
            Event::Start(MdTag::Image {
                link_type,
                dest_url,
                ..
            }) => {
                open.push((r.start + 2, link_type, dest_url.to_string(), true));
                continue;
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((inner, link_type, url, picture)) = open.pop() {
                    match link_type {
                        LinkType::Inline => {
                            let found = body
                                .get(inner..r.end)
                                .and_then(|rest| rest.find("]("))
                                .and_then(|i| address_at(body, inner + i + 2, url, picture));
                            out.extend(found);
                        }
                        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
                            if picture =>
                        {
                            shown.push(url);
                        }
                        _ => {}
                    }
                }
            }
            Event::Start(MdTag::HtmlBlock) => {
                img_addresses(body, r.clone(), &mut out);
                after_comment(body, r.clone(), &mut out);
            }
            Event::InlineHtml(_) => img_addresses(body, r.clone(), &mut out),
            _ => {}
        }
        if let Some(last) = open.last_mut() {
            last.0 = last.0.max(r.end);
        }
    }
    for (span, url) in defined {
        // The label ends at the first `]:` no backslash escapes.
        let colon = body.get(span.clone()).and_then(|def| {
            def.match_indices("]:")
                .map(|(i, _)| i)
                .find(|i| !def.get(..*i).is_some_and(|label| label.ends_with('\\')))
        });
        let picture = shown.contains(&url);
        out.extend(colon.and_then(|i| address_at(body, span.start + i + 2, url, picture)));
    }
    for a in &mut out {
        a.range = a.range.start + start..a.range.end + start;
    }
    out.sort_by_key(|a| a.range.start);
    out
}

/// The address written at `at` (white space, and a quote's markers on a new line, before it),
/// when it reads as `url`.
fn address_at(body: &str, at: usize, url: String, picture: bool) -> Option<Address> {
    let b = body.as_bytes();
    let mut i = at;
    let mut new_line = false;
    while let Some(&c) = b.get(i) {
        match c {
            b' ' | b'\t' | b'\r' => {}
            b'\n' => new_line = true,
            b'>' if new_line => {}
            _ => break,
        }
        i += 1;
    }
    let (range, form) = if b.get(i) == Some(&b'<') {
        let mut j = i + 1;
        loop {
            match b.get(j)? {
                b'\\' => j += 2,
                b'>' => break,
                b'\n' => return None,
                _ => j += 1,
            }
        }
        (i + 1..j, AddressForm::Angle)
    } else {
        let (mut j, mut depth) = (i, 0usize);
        while let Some(&c) = b.get(j) {
            match c {
                b'\\' if b.get(j + 1).is_some_and(u8::is_ascii_punctuation) => j += 1,
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                c if c <= b' ' => break,
                _ => {}
            }
            j += 1;
        }
        (i..j, AddressForm::Bare)
    };
    (!url.is_empty() && unescaped(body.get(range.clone())?, true) == url).then_some(Address {
        range,
        url,
        picture,
        form,
    })
}

/// The words after a comment on its line (`<!-- note --> [a](to.md)`): `CommonMark` takes the whole
/// line as HTML, and Delupad, as Obsidian does, reads the link in it.
fn after_comment(body: &str, block: Range<usize>, out: &mut Vec<Address>) {
    let Some(html) = body.get(block.clone()) else {
        return;
    };
    if !html.trim_start().starts_with("<!--") {
        return;
    }
    // All the comments the line opens with: what is read below must not start with one.
    let mut at = 0;
    loop {
        let rest = html.get(at..).unwrap_or("").trim_start();
        if !rest.starts_with("<!--") {
            at = html.len() - rest.len();
            break;
        }
        let Some(end) = rest.find("-->") else {
            return;
        };
        at = html.len() - rest.len() + end + 3;
    }
    let from = block.start + at;
    let Some(rest) = body.get(from..block.end) else {
        return;
    };
    for mut a in addresses(rest) {
        // (a tag there has been read with the block)
        if a.form != AddressForm::Attribute {
            a.range = a.range.start + from..a.range.end + from;
            out.push(a);
        }
    }
}

/// The `src` of each `<img>` tag in `body[within]`, comments aside.
fn img_addresses(body: &str, within: Range<usize>, out: &mut Vec<Address>) {
    let Some(html) = body.get(within.clone()) else {
        return;
    };
    let lower = html.to_ascii_lowercase();
    let b = lower.as_bytes();
    let mut i = 0;
    while let Some(next) = lower.get(i..).and_then(|rest| rest.find('<')) {
        i += next;
        let rest = lower.get(i..).unwrap_or("");
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return;
            };
            i += end + 3;
            continue;
        }
        let img = rest.starts_with("<img")
            && b.get(i + 4)
                .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'/' | b'>'));
        i += 1;
        if !img {
            continue;
        }
        i += 3;
        let space = |c: &u8| c.is_ascii_whitespace();
        loop {
            while b.get(i).is_some_and(|c| space(c) || *c == b'/') {
                i += 1;
            }
            let name = i;
            while b
                .get(i)
                .is_some_and(|c| !space(c) && !matches!(c, b'=' | b'>' | b'/'))
            {
                i += 1;
            }
            if i == name {
                break;
            }
            let src = b.get(name..i) == Some(b"src".as_slice());
            while b.get(i).is_some_and(space) {
                i += 1;
            }
            if b.get(i) != Some(&b'=') {
                continue;
            }
            i += 1;
            while b.get(i).is_some_and(space) {
                i += 1;
            }
            let value = if let Some(&q @ (b'"' | b'\'')) = b.get(i) {
                let from = i + 1;
                let Some(len) = b.get(from..).and_then(|v| v.iter().position(|c| *c == q)) else {
                    return;
                };
                i = from + len + 1;
                from..from + len
            } else {
                let from = i;
                while b.get(i).is_some_and(|c| !space(c) && *c != b'>') {
                    i += 1;
                }
                from..i
            };
            if src && let Some(raw) = html.get(value.clone()) {
                out.push(Address {
                    range: within.start + value.start..within.start + value.end,
                    url: unescaped(raw, false),
                    picture: true,
                    form: AddressForm::Attribute,
                });
            }
        }
    }
}

/// `raw` with its entities, and in Markdown its backslash escapes, resolved.
fn unescaped(raw: &str, markdown: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let after = rest.get(c.len_utf8()..).unwrap_or("");
        if markdown
            && c == '\\'
            && let Some(p) = after.chars().next().filter(char::is_ascii_punctuation)
        {
            out.push(p);
            rest = after.get(1..).unwrap_or("");
            continue;
        }
        if c == '&'
            && let Some((name, tail)) = after.split_once(';')
            && let Some(e) = entity(name)
        {
            out.push(e);
            rest = tail;
            continue;
        }
        out.push(c);
        rest = after;
    }
    out
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    })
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

#[cfg(test)]
mod address_tests {
    use proptest::prelude::*;

    use super::{AddressForm, addresses};

    fn urls(src: &str) -> Vec<(String, bool)> {
        addresses(src)
            .into_iter()
            .map(|a| (a.url, a.picture))
            .collect()
    }

    /// `src` with every address replaced by `to`, and how each then reads.
    fn replaced(src: &str, to: &str) -> (String, Vec<String>) {
        let mut out = src.to_owned();
        let mut read = vec![];
        for a in addresses(src).into_iter().rev() {
            let written = a.written(to);
            out.replace_range(a.range.clone(), &written);
            read.insert(
                0,
                if a.form == AddressForm::Bare {
                    written
                } else {
                    to.to_owned()
                },
            );
        }
        (out, read)
    }

    #[test]
    fn every_way_of_naming_a_file_is_found_and_nothing_else() {
        let one = |url: &str| vec![(url.to_owned(), false)];
        for src in [
            "[a](to.md)",
            "[a](to.md \"a ) title\")",
            "[a](<to.md> 'title')",
            "[a](\n  to.md\n)",
            "> [a](\n> to.md)",
            "[**a** `](x)`](to.md)",
            "[a][r]\n\n[r]: to.md \"title\"",
            "[r]: <to.md>",
            "> [a][r]\n>\n> [r]:\n> to.md",
            "| [a](to.md) |\n|---|\n| b |",
            "text[^1]\n\n[^1]: [a](to.md)",
            "<!-- one --><!-- two --> [a](to.md)",
            "---\nk: [a](front.md)\n---\n[a](to.md)",
            "\u{feff}[a](to.md)\r\n",
        ] {
            assert_eq!(urls(src), one("to.md"), "{src:?}");
        }
        for src in [
            "`[a](to.md)`",
            "```\n[a](to.md)\n```",
            "    [a](to.md)",
            "\\[a](to.md)",
            "[[to]] ![[to.png]] <https://e.x> $[a](to.md)$",
            "<!-- [a](to.md) <img src=to.png> -->",
            "[a]()",
        ] {
            assert_eq!(urls(src), [], "{src:?}");
        }
        assert_eq!(
            urls(
                "[![p](in.png)](out.md) <img alt=\"src=no\" src='a&amp;b.png'>\n\n<img\nsrc=c.png>"
            ),
            [
                ("in.png".into(), true),
                ("out.md".into(), false),
                ("a&b.png".into(), true),
                ("c.png".into(), true),
            ]
        );
        assert_eq!(urls("![p][r]\n\n[r]: a.png"), [("a.png".into(), true)]);
        assert_eq!(urls("[a](b\\(1\\).md)"), one("b(1).md"));
    }

    #[test]
    fn a_line_of_comments_is_read_without_one_call_each() {
        let src = format!("{} [a](to.md)", "<!---->".repeat(20_000));
        assert_eq!(urls(&src), [("to.md".into(), false)]);
    }

    proptest! {
        #[test]
        fn any_text_is_read_and_each_range_is_in_it(src in "(\\PC|\n|[\\[\\]()<>!`\\\\\"': #-]){0,80}") {
            for a in addresses(&src) {
                prop_assert!(src.get(a.range).is_some(), "{src:?}");
            }
        }

        #[test]
        fn writing_an_address_changes_it_and_no_other_byte(
            pieces in prop::collection::vec(
                prop::sample::select(vec![
                    "[a](x.md)", "![b](<y z.png> \"t\")", "`[c](c.md)`", "> [d](d.md)", "[e][r]",
                    "[r]: r.md 'T'", "<img src=\"p.png\">", "<!-- [f](f.md) -->", "\n\n", "\n", "- ",
                    "| g | [g](g.md) |", "words é 中", " ", "**", "# ",
                ]),
                0..12,
            ),
            to in prop::sample::select(vec!["n.md", "new name (1).md", "a&b <c>.md", "中/é.md"]),
        ) {
            let src = pieces.concat();
            let found = addresses(&src);
            let (out, read) = replaced(&src, to);
            let now = addresses(&out);
            prop_assert_eq!(
                now.iter().map(|a| a.url.clone()).collect::<Vec<_>>(),
                read,
                "{:?} became {:?}", src, out
            );
            let outside = |text: &str, ranges: Vec<std::ops::Range<usize>>| {
                let mut kept = text.to_owned();
                for r in ranges.into_iter().rev() {
                    kept.replace_range(r, "\u{0}");
                }
                kept
            };
            prop_assert_eq!(
                outside(&src, found.into_iter().map(|a| a.range).collect()),
                outside(&out, now.into_iter().map(|a| a.range).collect())
            );
        }
    }
}
