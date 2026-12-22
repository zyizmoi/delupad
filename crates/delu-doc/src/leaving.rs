//! Markdown leaving the library (Copy as Markdown, Download as): the one place that says what of
//! it does not go along. Only what has to change changes; every other byte is as given.
//!
//! - An empty paragraph (`&nbsp;`) is a plain blank line. Two lists it kept apart stay apart.
//! - A picture that is not carried leaves its caption as words, an attached file its name. Web
//!   addresses stay. No path of this device is ever named.

use crate::markdown::{BLANK, escape, heading_words, hold_start, percent_decode};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Markdown as it leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    /// The text.
    pub text: String,
    /// How many pictures it names no more.
    pub pictures: usize,
}

/// Whether a relative address still reaches its picture or file from where the text goes.
pub type Carried<'a> = &'a dyn Fn(&str) -> bool;

/// Text alone: no file goes with it.
pub fn alone(_: &str) -> bool {
    false
}

/// `md` (a whole file or a copy) as it leaves, `carried` the files that go with it.
///
/// ```
/// use delu_doc::leaving::{alone, leaving};
/// let left = leaving("a\n\n![My cat](.assets/cat.png)\n", &alone);
/// assert_eq!((left.text.as_str(), left.pictures), ("a\n\nMy cat\n", 1));
/// ```
pub fn leaving(md: &str, carried: Carried<'_>) -> Left {
    let start = md.len() - crate::markdown::front_matter(md).1.len();
    let (front, body) = md.split_at(start);
    let mut text = body.to_string();
    let mut pictures = 0;
    // A link that goes may hold a picture that goes too: once more takes the inner one.
    for _ in 0..3 {
        let Some((next, n)) = pass(&text, carried) else {
            break;
        };
        (text, pictures) = (next, pictures + n);
    }
    Left {
        text: format!("{front}{text}"),
        pictures,
    }
}

/// A whole note as Copy as Markdown gives it: `title` as `# Title`, then `md` (already through
/// [`leaving`]) without its front matter.
///
/// A note that already starts with that heading gets no second one, and an empty title none.
///
/// ```
/// use delu_doc::leaving::copied;
/// assert_eq!(copied("---\ntags: [a]\n---\n\nWords.\n", "Tea"), "# Tea\n\nWords.\n");
/// assert_eq!(copied("# Tea\n\nWords.\n", "Tea"), "# Tea\n\nWords.\n");
/// ```
pub fn copied(md: &str, title: &str) -> String {
    let body = crate::markdown::front_matter(md).1;
    let body = body
        .strip_prefix('\u{feff}')
        .unwrap_or(body)
        .trim_start_matches(['\r', '\n']);
    let title = title.trim();
    if title.is_empty() || first_heading(body).is_some_and(|h| h.trim() == title) {
        // Without the heading on top, a rule at the start would read as front matter.
        return crate::markdown::not_front_matter(body.to_string());
    }
    let eol = if md.contains("\r\n") { "\r\n" } else { "\n" };
    let heading = format!("# {}{eol}", heading_words(escape(title)));
    if body.is_empty() {
        heading
    } else {
        format!("{heading}{eol}{body}")
    }
}

/// The words of the level-1 heading `md` starts with.
fn first_heading(md: &str) -> Option<String> {
    let mut events = Parser::new(md);
    if !matches!(
        events.next(),
        Some(Event::Start(Tag::Heading {
            level: pulldown_cmark::HeadingLevel::H1,
            ..
        }))
    ) {
        return None;
    }
    let mut words = String::new();
    for event in events {
        match event {
            Event::Text(t) | Event::Code(t) => words.push_str(&t),
            Event::End(TagEnd::Heading(_)) => break,
            _ => {}
        }
    }
    Some(words)
}

/// An address something elsewhere can follow: a web or mail one, or a picture held in the text.
fn url(s: &str) -> bool {
    // (`//host/…`: the web, under the page's own scheme)
    s.starts_with("//")
        || s.split_once(':').is_some_and(|(scheme, _)| {
            // (one letter is a drive)
            scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                && !scheme.eq_ignore_ascii_case("file")
        })
}

/// A path that starts at this device's top: `/…`, `~/…`, `C:…`, `file://…`, a network share.
fn device_path(s: &str) -> bool {
    s.starts_with(['/', '\\', '~'])
        || s.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("file:"))
        || s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && s[1..].starts_with(':')
}

/// Whether the path `s` is relative and goes along.
fn carried_along(s: &str, carried: Carried<'_>) -> bool {
    !device_path(s) && (carried(s) || carried(&percent_decode(s)))
}

const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "heic", "avif", "tif", "tiff",
];

/// Files a note attaches. A name with another ending may as well be a note's (`Meeting 3.5`) or a
/// site's (`www.example.com`).
const FILES: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pages", "numbers", "key", "rtf", "txt",
    "csv", "json", "zip", "7z", "rar", "gz", "tar", "mp3", "m4a", "wav", "flac", "ogg", "mp4",
    "mov", "webm", "mkv", "epub", "html", "htm",
];

/// Whether `s` names a file of a kind in `kinds`.
fn ends_as(s: &str, kinds: &[&str]) -> bool {
    let path = percent_decode(s.split(['#', '?']).next().unwrap_or(s));
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    name.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && kinds.contains(&&*ext.to_ascii_lowercase()))
}

fn lost_picture(src: &str, carried: Carried<'_>) -> bool {
    !url(src) && !src.starts_with('#') && !carried_along(src, carried)
}

/// A link to a note goes on meaning what it says; one to a file that stays behind does not.
fn lost_link(to: &str, carried: Carried<'_>) -> bool {
    !url(to)
        && !to.starts_with('#')
        && !carried_along(to, carried)
        && (device_path(to)
            || percent_decode(to).contains(".assets/")
            || ends_as(to, PICTURES)
            || ends_as(to, FILES))
}

/// A list met in the text: the byte of each of its items' marker, and the one they share.
struct List {
    markers: Vec<usize>,
    marker: u8,
}

/// A picture or link being read.
struct Link {
    at: Range<usize>,
    image: bool,
    kind: LinkType,
    to: String,
    /// Its words as read, and where the source writes them.
    words: String,
    inner: Option<Range<usize>>,
}

impl Link {
    fn new(at: Range<usize>, image: bool, kind: LinkType, to: &str) -> Self {
        Self {
            at,
            image,
            kind,
            to: to.to_string(),
            words: String::new(),
            inner: None,
        }
    }
}

/// The byte of the marker of the item starting at `at`: `-`, `*`, `+`, or a number's `.` or `)`.
fn marker_at(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    let skip = rest.len() - rest.trim_start_matches([' ', '\t', '>']).len();
    let rest = &rest[skip..];
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    matches!(
        rest.as_bytes().get(digits),
        Some(b'-' | b'*' | b'+' | b'.' | b')')
    )
    .then_some(at + skip + digits)
}

/// The marker that starts another list where `m` would carry one on (CommonMark).
fn other_marker(m: u8) -> char {
    match m {
        b'-' => '*',
        b'.' => ')',
        b')' => '.',
        _ => '-',
    }
}

/// The `<img …>` tags of the HTML at `at`: each one's range, `src` and `alt`.
fn img_tags(html: &str, at: usize) -> Vec<(Range<usize>, String, String)> {
    static TAG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)<img\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    static ATTR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\s(src|alt)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap()
    });
    let unescape = |s: &str| {
        s.replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    };
    TAG.find_iter(html)
        .map(|tag| {
            let (mut src, mut alt) = (String::new(), String::new());
            for c in ATTR.captures_iter(tag.as_str()) {
                let value = c.get(2).or(c.get(3)).or(c.get(4));
                let value = unescape(value.map_or("", |v| v.as_str()));
                if c[1].eq_ignore_ascii_case("src") {
                    src = value;
                } else {
                    alt = value;
                }
            }
            (at + tag.start()..at + tag.end(), src, alt)
        })
        .collect()
}

/// Whether `text[r]` is all its line holds, and the line's range with its ending.
fn alone_on_line(text: &str, r: &Range<usize>) -> Option<Range<usize>> {
    let start = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[r.end..]
        .find('\n')
        .map_or(text.len(), |i| r.end + i + 1);
    (text[start..r.start].trim().is_empty() && text[r.end..end].trim().is_empty())
        .then_some(start..end)
}

/// The line of `text` starting at `at`, with its ending; empty past the end.
fn line_at(text: &str, at: usize) -> &str {
    let rest = &text[at..];
    &rest[..rest.find('\n').map_or(rest.len(), |i| i + 1)]
}

/// The edit that puts `caption` (plain words) where the picture at `r` was.
fn without_picture(text: &str, r: Range<usize>, caption: &str) -> (Range<usize>, String) {
    let at_line_start = text[..r.start]
        .rsplit('\n')
        .next()
        .is_some_and(|b| b.trim_start_matches([' ', '\t', '>']).is_empty());
    let words = escape(caption.trim());
    if !words.is_empty() {
        let words = if at_line_start {
            hold_start(words)
        } else {
            words
        };
        return (r, words);
    }
    // A picture that was a line of its own, with a blank line on each side, takes one with it.
    if let Some(line) = alone_on_line(text, &r) {
        let before_blank = text[..line.start]
            .strip_suffix('\n')
            .is_none_or(|b| b.rsplit('\n').next().is_some_and(|l| l.trim().is_empty()));
        let after = line_at(text, line.end);
        if before_blank && !after.is_empty() && after.trim().is_empty() {
            return (line.start..line.end + after.len(), String::new());
        }
        // The last line: the blank one before it goes with it.
        if before_blank && after.is_empty() && line.start > 0 {
            let head = text[..line.start].trim_end_matches(['\n', '\r']).len();
            let eol = if text[..line.start].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            return (
                head..line.end,
                if head == 0 { String::new() } else { eol.into() },
            );
        }
    }
    (r, String::new())
}

/// One round of edits on `text`; None when there is nothing to change. Also how many pictures
/// the edits take away.
fn pass(text: &str, carried: Carried<'_>) -> Option<(String, usize)> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS;
    let parser = Parser::new_ext(text, options);
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    let mut pictures = 0;
    for (_, def) in parser.reference_definitions().iter() {
        if lost_link(&def.dest, carried) {
            let line = alone_on_line(text, &def.span).unwrap_or(def.span.clone());
            edits.push((line, String::new()));
        }
    }
    let mut code: Vec<Range<usize>> = vec![];
    // The last block closed in each open container: a list an empty line may have to keep apart.
    let mut before: Vec<Option<List>> = vec![None];
    let mut open: Vec<Option<List>> = vec![];
    // Lines that hold nothing once they leave: no list ends at one.
    let mut gap = false;
    // An image or link being read: its range, where it leads, and the words inside it.
    let mut inside: Vec<Link> = vec![];
    for (event, r) in parser.into_offset_iter() {
        if let Some(link) = inside.last_mut()
            && !matches!(event, Event::End(TagEnd::Image | TagEnd::Link))
        {
            if let Event::Text(t) | Event::Code(t) = &event {
                link.words.push_str(t);
            }
            link.inner = Some(match link.inner.take() {
                Some(i) => i.start..i.end.max(r.end),
                None => r.clone(),
            });
        }
        match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => inside.push(Link::new(r, true, link_type, &dest_url)),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => inside.push(Link::new(r, false, link_type, &dest_url)),
            Event::End(TagEnd::Image | TagEnd::Link) => {
                let Some(Link {
                    at: r,
                    image,
                    kind,
                    to,
                    words,
                    inner,
                }) = inside.pop()
                else {
                    continue;
                };
                let wiki = matches!(kind, LinkType::WikiLink { .. });
                // `![[Some note]]` embeds a note, not a picture.
                let picture = image && (!wiki || ends_as(&to, PICTURES));
                if picture && lost_picture(&to, carried) {
                    pictures += 1;
                    // Obsidian writes a width after the caption (`cap|300`); an embed's
                    // name is no caption.
                    let mut caption = words.as_str();
                    if matches!(kind, LinkType::WikiLink { has_pothole: false }) {
                        caption = "";
                    }
                    let sized = |w: &str| {
                        !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || b == b'x')
                    };
                    if let Some((head, width)) = caption.rsplit_once('|')
                        && sized(width)
                    {
                        caption = head;
                    } else if sized(caption) && wiki {
                        caption = "";
                    }
                    let edit = without_picture(text, r, caption);
                    gap |= edit.1.is_empty();
                    edits.push(edit);
                } else if !image && lost_link(&to, carried) {
                    // Its words stay, as written; an address shown as itself only its name.
                    let words = match kind {
                        LinkType::Autolink | LinkType::Email => None,
                        _ => inner.and_then(|i| text.get(i)).filter(|w| !w.is_empty()),
                    };
                    let name = || {
                        let path = percent_decode(&to);
                        escape(path.rsplit(['/', '\\']).next().unwrap_or_default())
                    };
                    edits.push((r, words.map_or_else(name, str::to_string)));
                }
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                // (the event's text drops a quote's markers: looked for in the source itself)
                let source = text.get(r.clone()).unwrap_or(&html);
                for (tag, src, alt) in img_tags(source, r.start) {
                    if lost_picture(&src, carried) {
                        pictures += 1;
                        edits.push(without_picture(text, tag, &alt));
                    }
                }
            }
            Event::Start(Tag::CodeBlock(_)) => code.push(r),
            Event::Start(Tag::Paragraph) => {}
            Event::Start(Tag::List(_)) => {
                open.push(Some(List {
                    markers: vec![],
                    marker: 0,
                }));
                before.push(None);
            }
            Event::Start(Tag::Item) => {
                before.push(None);
                if let Some(Some(list)) = open.last_mut()
                    && let Some(at) = marker_at(text, r.start)
                {
                    list.marker = text.as_bytes()[at];
                    list.markers.push(at);
                }
            }
            Event::End(TagEnd::Item) => {
                before.pop();
            }
            Event::End(TagEnd::List(_)) => {
                before.pop();
                let Some(Some(mut list)) = open.pop() else {
                    continue;
                };
                let Some(last) = before.last_mut() else {
                    continue;
                };
                if gap && last.as_ref().is_some_and(|l| l.marker == list.marker) {
                    let other = other_marker(list.marker);
                    for &at in &list.markers {
                        edits.push((at..at + 1, other.to_string()));
                    }
                    list.marker = other as u8;
                }
                *last = Some(list);
                gap = false;
            }
            Event::Start(Tag::BlockQuote(_) | Tag::Table(_) | Tag::Heading { .. })
            | Event::Rule => {
                if let Some(last) = before.last_mut() {
                    *last = None;
                }
                gap = false;
            }
            Event::End(TagEnd::Paragraph) => {
                // A paragraph of words between two lists keeps them apart by itself.
                let held = text.get(r).map_or("", str::trim);
                if held == BLANK {
                    gap = true;
                } else if !held.starts_with("![") {
                    if let Some(last) = before.last_mut() {
                        *last = None;
                    }
                    gap = false;
                }
            }
            _ => {}
        }
    }
    // Empty paragraphs: their lines go blank (a quote's keeps its `>`).
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let words = content.trim_start_matches([' ', '\t', '>']);
        if words.trim_end() == BLANK && !code.iter().any(|c| c.contains(&at)) {
            let lead = content[..content.len() - words.len()].trim_end().len();
            edits.push((at + lead..at + content.len(), String::new()));
        }
        at += line.len();
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (r, new) in edits {
        // One inside another already made waits for the next round.
        if r.start < done {
            continue;
        }
        out.push_str(&text[done..r.start]);
        out.push_str(&new);
        done = r.end;
    }
    out.push_str(&text[done..]);
    Some((out, pictures))
}

#[cfg(test)]
mod tests {
    use super::{alone, leaving};
    use crate::editor::core::{Core, Pos, Selection, TITLE};
    use crate::model::Document;

    fn text(md: &str) -> String {
        leaving(md, &alone).text
    }

    #[test]
    fn text_with_nothing_of_the_library_leaves_byte_for_byte() {
        for md in [
            "",
            "one\ntwo\n\n\nthree\n",
            "\u{feff}---\ncover: /x.png\n---\r\n- a\r\n\r\n- b\r\n",
            "`&nbsp;` and \\&nbsp; and a&nbsp;b\n",
            "```\n&nbsp;\n![](/a/b.png)\n```\n",
            "`![](/a/b.png)` [n](Other.md) [h](#top) [w](https://x.org/a.pdf) [[Note]] ![[Note]]\n",
            "![web](https://example.com/a.png) ![](data:image/png;base64,AA==)\n",
            "[s](www.example.com) [[Meeting 3.5]] [v](notes/v1.2) ![c](//cdn.example.com/a.png)\n",
        ] {
            assert_eq!(text(md), md, "{md:?}");
        }
    }

    #[test]
    fn a_copy_is_the_title_then_the_text() {
        use super::copied;
        let md = "---\r\nmine: 1\r\n---\r\n\r\nWords.\r\n";
        assert_eq!(copied(md, "Tea"), "# Tea\r\n\r\nWords.\r\n");
        assert_eq!(copied("\u{feff}Words.\n", "Tea"), "# Tea\n\nWords.\n");
        assert_eq!(copied("", "Tea"), "# Tea\n");
        // A note that starts with its own title as a heading gets no second one.
        assert_eq!(copied("# Tea\n\nWords.\n", "Tea"), "# Tea\n\nWords.\n");
        assert_eq!(copied("# Milk\n", "Tea"), "# Tea\n\n# Milk\n");
        // No title, no heading, and a rule at the top stays a rule.
        let md = "---\nmine: 1\n---\n\n---\n\na\n\n---\n";
        assert_eq!(copied(md, " "), "***\n\na\n\n---\n");
    }

    #[test]
    fn a_title_that_looks_like_markdown_pastes_back_as_typed() {
        for title in [
            "C #",
            "#",
            "a # b ##",
            "*not* bold",
            "1. one",
            "a\\",
            "[[link]]",
        ] {
            let mut note = Core::new(Document::default());
            note.sel = Selection::caret(Pos::new(TITLE, 0));
            note.paste_markdown(&super::copied("Words.\n", title));
            assert_eq!(note.doc.title.plain_text(), title);
        }
    }

    #[test]
    fn an_empty_paragraph_is_a_blank_line() {
        assert_eq!(text("a\n&nbsp;\nb\n"), "a\n\nb\n");
        assert_eq!(
            text("a\r\n\r\n&nbsp;\r\n\r\nb\r\n"),
            "a\r\n\r\n\r\n\r\nb\r\n"
        );
        assert_eq!(text("> a\n> &nbsp;\n> b\n"), "> a\n>\n> b\n");
        assert_eq!(text("- a\n    &nbsp;\n- b\n"), "- a\n\n- b\n");
    }

    #[test]
    fn lists_an_empty_paragraph_kept_apart_stay_apart() {
        assert_eq!(
            text("1. a\n2. b\n\n&nbsp;\n\n1. c\n2. d\n\n&nbsp;\n\n1. e\n"),
            "1. a\n2. b\n\n\n\n1) c\n2) d\n\n\n\n1. e\n"
        );
        assert_eq!(text("- a\n\n&nbsp;\n\n- [ ] b\n"), "- a\n\n\n\n* [ ] b\n");
        // Words between them already do.
        let md = "- a\n\nwords\n\n- b\n";
        assert_eq!(text(md), md);
        // So does a picture that went.
        assert_eq!(text("- a\n\n![](x.png)\n\n- b\n"), "- a\n\n* b\n");
    }

    #[test]
    fn pictures_and_files_left_behind_leave_their_words() {
        let left = leaving(
            "a\n\n![](.assets/x.png)\n\nb\n\n![A cat|300](/Users/me/cat.png)\n\n![[shot.png|200]]\n\n<img src=\"../.assets/y.png\" alt=\"# a &amp; b\" width=\"3\">\n\n> ![q](file:///tmp/q.png)\n\n![](.assets/z.png)\n",
            &alone,
        );
        assert_eq!(left.text, "a\n\nb\n\nA cat\n\n\\# a & b\n\n> q\n");
        assert_eq!(left.pictures, 6);
        assert_eq!(
            text(
                "[re**port**](.assets/r.pdf) [[scan.pdf]] <file:///data/u/a.txt> [n](/data/u/N.md)\n"
            ),
            "re**port** scan.pdf a.txt n\n"
        );
        assert_eq!(
            text("![a][1] [b][2]\n\n[1]: /data/x.png\n[2]: https://x.org\n"),
            "a [b][2]\n\n[2]: https://x.org\n"
        );
        assert_eq!(text("[![i](x.png)](y.pdf)\n"), "i\n");
        assert_eq!(text("| ![c](x.png) |\n| --- |\n"), "| c |\n| --- |\n");
    }

    #[test]
    fn what_is_carried_beside_the_text_stays_and_nothing_else_of_the_device() {
        let md = "![](My%20note.assets/a.png)\n\n[f](My%20note.assets/f.pdf)\n\n![out](/Users/me/b.png)\n\n&nbsp;\n";
        let left = leaving(md, &|s| s.starts_with("My note.assets/"));
        assert_eq!(
            left.text,
            "![](My%20note.assets/a.png)\n\n[f](My%20note.assets/f.pdf)\n\nout\n\n\n"
        );
        assert_eq!(left.pictures, 1);
    }

    proptest::proptest! {
        /// The heading a copy starts with reads back as the very title, whatever it holds: pasted
        /// into a new note's title it is the title once, and no front matter comes along.
        #[test]
        fn a_copy_pasted_into_a_new_note_has_the_title_once(
            title in "[a-zA-Z0-9 #*_`\\[\\]()<>&;:!|~=$.+\"'{}^%@/?,é中-]{1,40}",
            body in proptest::sample::select(vec!["", "words\n", "---\n\nwords\n", "- item\n"]),
            front in proptest::bool::ANY,
        ) {
            proptest::prop_assume!(!title.trim().is_empty());
            let md = if front { format!("---\ntags: [a]\n---\n\n{body}") } else { body.to_string() };
            let copy = super::copied(&md, &title);
            proptest::prop_assert!(!copy.contains("tags:"), "{copy:?}");

            let mut note = Core::new(Document::default());
            note.sel = Selection::caret(Pos::new(TITLE, 0));
            note.paste_markdown(&copy);
            proptest::prop_assert_eq!(note.doc.title.plain_text(), title.trim(), "{:?}", copy);
            let again = note.doc.blocks.iter().filter(|b| b.text.plain_text() == title.trim()).count();
            proptest::prop_assert!(again == 0 || body.contains(title.trim()), "{:?}", copy);
        }

        /// Whatever blocks a note is made of, what leaves names no private path and no
        /// `&nbsp;`, and reads as the same words.
        #[test]
        fn nothing_private_leaves(
            blocks in proptest::collection::vec(0usize..11, 0..12),
            crlf in proptest::bool::ANY,
            tight in proptest::bool::ANY,
        ) {
            const BLOCKS: [&str; 11] = [
                "words", "&nbsp;", "![](.assets/a.png)", "![cap](/data/user/0/a.png)",
                "- item", "1. item", "> quote", "> &nbsp;", "# head",
                "see [f](.assets/f.pdf) here", "```\ncode\n```",
            ];
            let sep = if tight { "\n" } else { "\n\n" };
            let mut md = blocks.iter().map(|&i| BLOCKS[i]).collect::<Vec<_>>().join(sep);
            md.push('\n');
            if crlf {
                md = md.replace('\n', "\r\n");
            }
            let out = leaving(&md, &alone);
            proptest::prop_assert!(!out.text.contains("&nbsp;"), "{md:?} -> {:?}", out.text);
            proptest::prop_assert!(!out.text.contains(".assets"), "{md:?} -> {:?}", out.text);
            proptest::prop_assert!(!out.text.contains("/data/"), "{md:?} -> {:?}", out.text);
            let words = |s: &str| s.matches("words").count() + s.matches("item").count();
            proptest::prop_assert_eq!(words(&out.text), words(&md));
            proptest::prop_assert_eq!(leaving(&out.text, &alone).text, out.text);
        }
    }
}
