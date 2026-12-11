//! Block parsing and splice-only editing.

use crate::error::MdError;
use crate::frontmatter::{self, ByteOffset, Eol, Frontmatter, NoteLayout};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Range;

/// The Markdown dialect Delu reads: GFM tables, tasks, strikethrough, footnotes, math, wikilinks.
pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
}

/// An Obsidian block id (the `abc-123` of ` ^abc-123`): non-empty, only `A-Za-z0-9-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId(String);

impl BlockId {
    /// Validates and wraps an id (without the leading `^`).
    ///
    /// # Errors
    /// Returns [`MdError::InvalidBlockId`] for an empty id or one with other characters.
    ///
    /// ```
    /// assert!(delu_md::BlockId::new("abc-123").is_ok());
    /// assert!(delu_md::BlockId::new("no spaces").is_err());
    /// ```
    pub fn new(id: &str) -> Result<Self, MdError> {
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            Ok(Self(id.to_string()))
        } else {
            Err(MdError::InvalidBlockId(id.to_string()))
        }
    }

    /// The id text, without `^`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for BlockId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// One item of a list block (nested items are listed flat, in document order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    /// Byte range of the item, including any nested list.
    pub range: Range<usize>,
    /// The item's own plain text (nested lists excluded).
    pub text: String,
    /// `Some(checked)` for task items (`- [ ]` / `- [x]`).
    pub task: Option<bool>,
    /// Nesting depth, 0 for top-level items.
    pub depth: usize,
}

/// What a top-level block is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BlockKind {
    /// ATX or setext heading.
    Heading {
        /// 1 to 6.
        level: u8,
    },
    /// A paragraph.
    Paragraph,
    /// A bullet, numbered or task list, with all its items.
    List {
        /// True for `1.` lists.
        ordered: bool,
        /// Every item, nested ones included.
        items: Vec<ListItem>,
    },
    /// A plain block quote.
    Quote,
    /// An Obsidian callout: `> [!kind]± Title`.
    Callout {
        /// Lower-cased kind such as `note` or `toggle`.
        kind: String,
        /// The title as written (may be empty).
        title: String,
        /// `Some(true)` for `-` (folded), `Some(false)` for `+` (open), `None` if neither.
        folded: Option<bool>,
    },
    /// A fenced or indented code block.
    CodeBlock {
        /// First word of the info string of a fence.
        lang: Option<String>,
    },
    /// A GFM table.
    Table,
    /// `---`, `***` or `___`.
    ThematicBreak,
    /// A raw HTML block.
    Html,
    /// A display math block (`$$ ... $$`).
    Math,
    /// A footnote definition `[^label]: ...`.
    Footnote {
        /// The label.
        label: String,
    },
}

/// A top-level block of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// Position in [`Document::blocks`]; stable until the next edit.
    pub index: usize,
    /// The kind of block.
    pub kind: BlockKind,
    /// Byte range in the source, without the trailing line break.
    pub range: Range<usize>,
    /// Plain text with inline markup stripped (callouts: body without the title line).
    pub text: String,
    /// The block's Obsidian id, if it has one.
    pub id: Option<BlockId>,
    /// True if this block is only a `^id` line that names the block before it.
    pub is_id_line: bool,
}

impl Block {
    /// The block's Markdown, sliced from the source it was parsed from.
    #[must_use]
    pub fn slice<'a>(&self, src: &'a str) -> Option<&'a str> {
        src.get(self.range.clone())
    }
}

/// A parsed note: optional frontmatter and a flat list of top-level blocks.
///
/// Blocks are separated by gaps (blank lines); together with the frontmatter, the blocks and
/// the gaps tile the source exactly, and edits never touch the gaps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    frontmatter: Option<Frontmatter>,
    blocks: Vec<Block>,
}

/// Parses a note into blocks.
///
/// ```
/// let doc = delu_md::parse("# Hi\n\nSome *text*.\n");
/// assert_eq!(doc.blocks().len(), 2);
/// assert_eq!(doc.blocks()[1].text, "Some text.");
/// ```
#[must_use]
pub fn parse(src: &str) -> Document {
    Document::parse(src)
}

/// Trims the trailing line break and pulls the start back over the line's indentation, so an
/// indented block (such as indented code) owns its leading spaces.
fn trim_range(src: &str, mut r: Range<usize>) -> Range<usize> {
    while r.start > 0 && matches!(src.as_bytes().get(r.start - 1), Some(b' ' | b'\t')) {
        r.start -= 1;
    }
    while r.end > r.start && matches!(src.as_bytes().get(r.end - 1), Some(b'\n' | b'\r')) {
        r.end -= 1;
    }
    r
}

fn push_nl(s: &mut String) {
    if !s.is_empty() && !s.ends_with('\n') {
        s.push('\n');
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Accumulates one top-level block while its events stream by.
struct Builder {
    kind: BlockKind,
    range: Range<usize>,
    buf: String,
    stack: Vec<usize>,
    has_math: bool,
    other: bool,
}

impl Builder {
    fn new(tag: &Tag, range: Range<usize>) -> Self {
        let kind = match tag {
            Tag::Heading { level, .. } => BlockKind::Heading {
                level: heading_level(*level),
            },
            Tag::BlockQuote(_) => BlockKind::Quote,
            Tag::CodeBlock(CodeBlockKind::Fenced(info)) => BlockKind::CodeBlock {
                lang: info.split_whitespace().next().map(str::to_string),
            },
            Tag::CodeBlock(CodeBlockKind::Indented) => BlockKind::CodeBlock { lang: None },
            Tag::HtmlBlock => BlockKind::Html,
            Tag::List(start) => BlockKind::List {
                ordered: start.is_some(),
                items: Vec::new(),
            },
            Tag::Table(_) => BlockKind::Table,
            Tag::FootnoteDefinition(label) => BlockKind::Footnote {
                label: label.to_string(),
            },
            _ => BlockKind::Paragraph,
        };
        Self {
            kind,
            range,
            buf: String::new(),
            stack: Vec::new(),
            has_math: false,
            other: false,
        }
    }

    fn items_mut(&mut self) -> Option<&mut Vec<ListItem>> {
        match &mut self.kind {
            BlockKind::List { items, .. } => Some(items),
            _ => None,
        }
    }

    fn push(&mut self, s: &str) {
        self.buf.push_str(s);
        let top = self.stack.last().copied();
        if let (Some(i), Some(items)) = (top, self.items_mut())
            && let Some(item) = items.get_mut(i)
        {
            item.text.push_str(s);
        }
    }

    fn sep(&mut self) {
        push_nl(&mut self.buf);
        let top = self.stack.last().copied();
        if let (Some(i), Some(items)) = (top, self.items_mut())
            && let Some(item) = items.get_mut(i)
        {
            push_nl(&mut item.text);
        }
    }

    fn start(&mut self, tag: &Tag, range: Range<usize>) {
        if matches!(tag, Tag::Item) {
            let depth = self.stack.len();
            if let Some(items) = self.items_mut() {
                items.push(ListItem {
                    range,
                    text: String::new(),
                    task: None,
                    depth,
                });
                let idx = items.len() - 1;
                self.stack.push(idx);
            }
        }
    }

    fn end(&mut self, end: TagEnd, src: &str) {
        match end {
            TagEnd::Item => {
                if let Some(i) = self.stack.pop()
                    && let Some(item) = self.items_mut().and_then(|v| v.get_mut(i))
                {
                    item.text = item.text.trim().to_string();
                    item.range = trim_range(src, item.range.clone());
                }
                self.sep();
            }
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::BlockQuote(_) => {
                self.sep();
            }
            TagEnd::TableCell => self.buf.push('\t'),
            TagEnd::TableRow | TagEnd::TableHead => {
                let t = self.buf.trim_end_matches('\t').len();
                self.buf.truncate(t);
                self.buf.push('\n');
            }
            _ => {}
        }
    }

    fn event(&mut self, ev: &Event) {
        match ev {
            Event::Text(t) => {
                if !t.trim().is_empty() {
                    self.other = true;
                }
                self.push(t);
            }
            Event::Code(t) | Event::InlineMath(t) => {
                self.other = true;
                self.push(t);
            }
            Event::DisplayMath(t) => {
                self.has_math = true;
                self.push(t);
            }
            Event::SoftBreak | Event::HardBreak => self.push("\n"),
            Event::Html(t) => {
                if self.kind == BlockKind::Html {
                    self.push(t);
                } else {
                    self.other = true;
                }
            }
            Event::InlineHtml(_) | Event::FootnoteReference(_) => self.other = true,
            Event::TaskListMarker(c) => {
                let top = self.stack.last().copied();
                if let (Some(i), Some(items)) = (top, self.items_mut())
                    && let Some(item) = items.get_mut(i)
                {
                    item.task = Some(*c);
                }
            }
            _ => {}
        }
    }

    fn finish(mut self, src: &str, index: usize) -> Block {
        let range = trim_range(src, self.range.clone());
        let mut text = if matches!(self.kind, BlockKind::CodeBlock { .. }) {
            self.buf.trim_end().to_string()
        } else {
            self.buf.trim().to_string()
        };
        if self.kind == BlockKind::Paragraph && self.has_math && !self.other {
            self.kind = BlockKind::Math;
        }
        if self.kind == BlockKind::Quote {
            let first = src
                .get(range.clone())
                .and_then(|s| s.lines().next())
                .unwrap_or("");
            if let Some((kind, title, folded)) = parse_callout(first) {
                self.kind = BlockKind::Callout {
                    kind,
                    title,
                    folded,
                };
                text = text
                    .split_once('\n')
                    .map_or(String::new(), |(_, rest)| rest.trim().to_string());
            }
        }
        let mut id = None;
        if matches!(self.kind, BlockKind::Paragraph | BlockKind::Heading { .. })
            && let Some(found) = src.get(range.clone()).and_then(trailing_id)
        {
            id = BlockId::new(found).ok();
            if let Some(stripped) = text
                .trim_end()
                .strip_suffix(found)
                .and_then(|t| t.strip_suffix('^'))
            {
                text = stripped.trim_end().to_string();
            }
        }
        Block {
            index,
            kind: self.kind,
            range,
            text,
            id,
            is_id_line: false,
        }
    }
}

/// Parses `> [!kind]± Title` from a quote's first line.
fn parse_callout(line: &str) -> Option<(String, String, Option<bool>)> {
    let rest = line
        .trim_start()
        .strip_prefix('>')?
        .trim_start()
        .strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = rest.get(..close)?;
    if kind.is_empty()
        || !kind
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let after = rest.get(close + 1..)?;
    let (folded, after) = if let Some(a) = after.strip_prefix('-') {
        (Some(true), a)
    } else if let Some(a) = after.strip_prefix('+') {
        (Some(false), a)
    } else {
        (None, after)
    };
    Some((kind.to_lowercase(), after.trim().to_string(), folded))
}

/// A ` ^id` at the end of `s`, preceded by a space or tab.
fn trailing_id(s: &str) -> Option<&str> {
    let line = s.trim_end();
    let (pre, id) = line.rsplit_once('^')?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    (pre.ends_with([' ', '\t']) && !pre.trim().is_empty()).then_some(id)
}

/// `^id` and nothing else.
fn id_line(s: &str) -> Option<&str> {
    let id = s.trim().strip_prefix('^')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(id)
}

/// One block of Markdown, written with `eol` on every line.
fn written_with_eol(new: &str, eol: Eol) -> String {
    let t = new.trim_end_matches(['\n', '\r']).replace("\r\n", "\n");
    match eol {
        Eol::Lf => t,
        Eol::Crlf => t.replace('\n', "\r\n"),
    }
}

/// Parses a note that the caller has already located, without parsing the envelope again.
#[must_use]
pub fn parse_with_layout(layout: &NoteLayout<'_>) -> Document {
    Document::from_layout(layout)
}

impl Document {
    /// Parses `src`; see [`parse`].
    #[must_use]
    pub fn parse(src: &str) -> Self {
        Self::from_layout(&frontmatter::locate(src))
    }

    /// Parses the body of a note whose envelope is already known.
    #[must_use]
    pub fn from_layout(layout: &NoteLayout<'_>) -> Self {
        let src = layout.bytes;
        let start = layout.body_start.0.0;
        let body = src.get(start..).unwrap_or("");
        let mut blocks: Vec<Block> = Vec::new();
        let mut cur: Option<Builder> = None;
        let mut depth = 0usize;
        for (ev, r) in Parser::new_ext(body, options()).into_offset_iter() {
            let range = r.start + start..r.end + start;
            match ev {
                Event::Start(tag) => {
                    if depth == 0 {
                        cur = Some(Builder::new(&tag, range));
                    } else if let Some(b) = cur.as_mut() {
                        b.start(&tag, range);
                    }
                    depth += 1;
                }
                Event::End(end) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        if let Some(b) = cur.take() {
                            blocks.push(b.finish(src, blocks.len()));
                        }
                    } else if let Some(b) = cur.as_mut() {
                        b.end(end, src);
                    }
                }
                Event::Rule if depth == 0 => {
                    let r = trim_range(src, range);
                    let text = String::new();
                    blocks.push(Block {
                        index: blocks.len(),
                        kind: BlockKind::ThematicBreak,
                        range: r,
                        text,
                        id: None,
                        is_id_line: false,
                    });
                }
                other => {
                    if let Some(b) = cur.as_mut() {
                        b.event(&other);
                    }
                }
            }
        }
        Self::link_id_lines(src, &mut blocks);
        Self {
            frontmatter: layout.to_frontmatter(),
            blocks,
        }
    }

    /// Own-line ids: a `^id` paragraph names the quote, table, code or list before it.
    fn link_id_lines(src: &str, blocks: &mut [Block]) {
        for i in 1..blocks.len() {
            let Some(marker) = blocks.get(i) else {
                continue;
            };
            if marker.kind != BlockKind::Paragraph {
                continue;
            }
            let Some(id) = marker
                .slice(src)
                .and_then(id_line)
                .and_then(|s| BlockId::new(s).ok())
            else {
                continue;
            };
            if let Some(m) = blocks.get_mut(i) {
                m.is_id_line = true;
            }
            if let Some(prev) = blocks.get_mut(i - 1)
                && !matches!(prev.kind, BlockKind::Paragraph | BlockKind::Heading { .. })
                && !prev.is_id_line
            {
                prev.id = Some(id);
            }
        }
    }

    /// The frontmatter block, if the note starts with one.
    #[must_use]
    pub fn frontmatter(&self) -> Option<&Frontmatter> {
        self.frontmatter.as_ref()
    }

    /// All top-level blocks in source order.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The block at `index`.
    #[must_use]
    pub fn block(&self, index: usize) -> Option<&Block> {
        self.blocks.get(index)
    }

    /// Index of the block whose range contains the byte `offset`.
    #[must_use]
    pub fn block_at(&self, offset: usize) -> Option<usize> {
        self.blocks.iter().position(|b| b.range.contains(&offset))
    }

    fn checked(&self, src: &str, index: usize) -> Result<&Block, MdError> {
        let b = self.blocks.get(index).ok_or(MdError::NoSuchBlock {
            index,
            len: self.blocks.len(),
        })?;
        if src.get(b.range.clone()).is_none() {
            return Err(MdError::StaleDocument);
        }
        Ok(b)
    }

    /// Replaces one block's bytes; everything else stays byte-identical.
    ///
    /// `new_markdown` has trailing line breaks trimmed and its line endings converted to the
    /// EOL of the line the block replaces (the old note-wide style is gone).
    ///
    /// # Errors
    /// [`MdError::NoSuchBlock`] for a bad index, [`MdError::StaleDocument`] if `src` is not
    /// the text this document was parsed from.
    ///
    /// ```
    /// let src = "# A\n\nold\n\nend\n";
    /// let doc = delu_md::parse(src);
    /// assert_eq!(doc.replace_block(src, 1, "new")?, "# A\n\nnew\n\nend\n");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    pub fn replace_block(
        &self,
        src: &str,
        index: usize,
        new_markdown: &str,
    ) -> Result<String, MdError> {
        let b = self.checked(src, index)?;
        let eol = frontmatter::locate(src).neighbour_eol(ByteOffset(b.range.start));
        splice(src, b.range.clone(), &written_with_eol(new_markdown, eol))
    }

    /// Inserts a new block after block `index`, separated by a blank line.
    ///
    /// # Errors
    /// Same as [`Document::replace_block`].
    ///
    /// ```
    /// let src = "one\n";
    /// let doc = delu_md::parse(src);
    /// assert_eq!(doc.insert_block_after(src, 0, "two")?, "one\n\ntwo\n");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    pub fn insert_block_after(
        &self,
        src: &str,
        index: usize,
        new_markdown: &str,
    ) -> Result<String, MdError> {
        let b = self.checked(src, index)?;
        let eol_kind = frontmatter::locate(src).neighbour_eol(ByteOffset(b.range.end));
        let eol = eol_kind.as_str();
        let mut ins = format!("{eol}{eol}{}", written_with_eol(new_markdown, eol_kind));
        if let Some(next) = self.blocks.get(index + 1) {
            let gap = src
                .get(b.range.end..next.range.start)
                .ok_or(MdError::StaleDocument)?;
            if gap.matches('\n').count() < 2 {
                ins.push_str(eol);
            }
        }
        splice(src, b.range.end..b.range.end, &ins)
    }

    /// Adds a new block after the last block, or into a note that has none yet. Everything
    /// already in `src` stays byte-identical; a missing final line break is not added to the
    /// old text, the separator carries it.
    ///
    /// # Errors
    /// [`MdError::StaleDocument`] if `src` is not the text this document was parsed from.
    ///
    /// ```
    /// let src = "one\n";
    /// let doc = delu_md::parse(src);
    /// assert_eq!(doc.insert_at_end(src, "two")?, "one\n\ntwo\n");
    /// assert_eq!(delu_md::parse("").insert_at_end("", "two")?, "two\n");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    pub fn insert_at_end(&self, src: &str, new_markdown: &str) -> Result<String, MdError> {
        let eol_kind = frontmatter::locate(src).neighbour_eol(ByteOffset(src.len()));
        let eol = eol_kind.as_str();
        let body = written_with_eol(new_markdown, eol_kind);
        let Some(last) = self.blocks.last() else {
            // No blocks: an empty note, or only frontmatter or blank lines.
            let sep = if src.is_empty() || src.ends_with("\n\n") || src.ends_with("\r\n\r\n") {
                ""
            } else if src.ends_with('\n') {
                eol
            } else {
                // Same two line breaks as after a block.
                return Ok(format!("{src}{eol}{eol}{body}{eol}"));
            };
            return Ok(format!("{src}{sep}{body}{eol}"));
        };
        let end = last.range.end;
        let tail = src.get(end..).ok_or(MdError::StaleDocument)?;
        let head = src.get(..end).ok_or(MdError::StaleDocument)?;
        // Keep whatever followed the last block (its line break, trailing blank lines) after the
        // new block, so the file still ends the way it did.
        let ending = if tail.is_empty() { eol } else { tail };
        Ok(format!("{head}{eol}{eol}{body}{ending}"))
    }

    /// Removes a block together with one separator, so no stray blank lines remain.
    ///
    /// # Errors
    /// Same as [`Document::replace_block`].
    ///
    /// ```
    /// let src = "a\n\nb\n\nc\n";
    /// let doc = delu_md::parse(src);
    /// assert_eq!(doc.remove_block(src, 1)?, "a\n\nc\n");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    ///
    /// Only blank lines between blocks are removed with it. Text in the gap that is not a block
    /// (a link reference definition such as `[ref]: https://x`) is kept.
    ///
    /// ```
    /// let src = "a\n\n[r]: https://x\n\nb\n";
    /// let doc = delu_md::parse(src);
    /// assert_eq!(doc.remove_block(src, 0)?, "[r]: https://x\n\nb\n");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    pub fn remove_block(&self, src: &str, index: usize) -> Result<String, MdError> {
        let b = self.checked(src, index)?;
        let range = if let Some(next) = self.blocks.get(index + 1) {
            let gap = src
                .get(b.range.end..next.range.start)
                .ok_or(MdError::StaleDocument)?;
            // The blank run right after the block goes with it; anything after that stays.
            let blank = gap.len() - gap.trim_start().len();
            b.range.start..b.range.end + blank
        } else if let Some(prev) = index.checked_sub(1).and_then(|p| self.blocks.get(p)) {
            let gap = src
                .get(prev.range.end..b.range.start)
                .ok_or(MdError::StaleDocument)?;
            let blank = gap.len() - gap.trim_end().len();
            b.range.start - blank..b.range.end
        } else {
            b.range.clone()
        };
        splice(src, range, "")
    }

    /// Makes sure the block carries an Obsidian id and returns the new text and the id.
    ///
    /// If the block already has an id, the text is returned unchanged with that id. Paragraphs
    /// and headings get ` ^id` appended; other blocks (quotes, callouts, tables, code, lists)
    /// get `^id` on its own line after a blank line, as Obsidian requires.
    ///
    /// # Errors
    /// Same as [`Document::replace_block`].
    ///
    /// ```
    /// use delu_md::BlockId;
    /// let src = "A claim.\n";
    /// let doc = delu_md::parse(src);
    /// let (out, id) = doc.ensure_block_id(src, 0, &BlockId::new("c1")?)?;
    /// assert_eq!(out, "A claim. ^c1\n");
    /// assert_eq!(id.as_str(), "c1");
    /// # Ok::<(), delu_md::MdError>(())
    /// ```
    pub fn ensure_block_id(
        &self,
        src: &str,
        index: usize,
        new_id: &BlockId,
    ) -> Result<(String, BlockId), MdError> {
        let b = self.checked(src, index)?;
        if let Some(id) = &b.id {
            return Ok((src.to_string(), id.clone()));
        }
        if b.is_id_line {
            let own = b
                .slice(src)
                .and_then(id_line)
                .map(BlockId::new)
                .transpose()?;
            return Ok((src.to_string(), own.unwrap_or_else(|| new_id.clone())));
        }
        let end = b.range.end;
        if matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading { .. }) {
            let out = splice(src, end..end, &format!(" ^{new_id}"))?;
            return Ok((out, new_id.clone()));
        }
        let eol = frontmatter::locate(src)
            .neighbour_eol(ByteOffset(end))
            .as_str();
        let mut ins = format!("{eol}{eol}^{new_id}");
        if let Some(next) = self.blocks.get(index + 1) {
            let gap = src
                .get(end..next.range.start)
                .ok_or(MdError::StaleDocument)?;
            if gap.matches('\n').count() < 2 {
                ins.push_str(eol);
            }
        }
        Ok((splice(src, end..end, &ins)?, new_id.clone()))
    }
}

fn splice(src: &str, r: Range<usize>, with: &str) -> Result<String, MdError> {
    let head = src.get(..r.start).ok_or(MdError::StaleDocument)?;
    let tail = src.get(r.end..).ok_or(MdError::StaleDocument)?;
    let mut out = String::with_capacity(head.len() + with.len() + tail.len());
    out.push_str(head);
    out.push_str(with);
    out.push_str(tail);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_id_needs_space_before_caret() {
        assert_eq!(trailing_id("text ^a-1"), Some("a-1"));
        assert_eq!(trailing_id("text^a"), None);
        assert_eq!(trailing_id("^a"), None);
        assert_eq!(trailing_id("text ^a_b"), None);
    }

    #[test]
    fn callout_first_line() {
        assert_eq!(
            parse_callout("> [!NOTE]+ Hi"),
            Some(("note".into(), "Hi".into(), Some(false)))
        );
        assert_eq!(parse_callout("> plain"), None);
        assert_eq!(parse_callout("> [!] x"), None);
    }

    #[test]
    fn eol_normalisation() {
        assert_eq!(written_with_eol("a\r\nb\n", Eol::Lf), "a\nb");
        assert_eq!(written_with_eol("a\nb", Eol::Crlf), "a\r\nb");
    }

    #[test]
    fn indented_block_owns_its_indent() {
        let doc = parse("para\n\n    code\n");
        assert_eq!(doc.blocks()[1].range, 6..14);
    }
}
