//! GUI-independent editing operations on a [`Document`].
//!
//! Positions are `(block id, utf-8 byte offset)`. The title is addressed with
//! the reserved id [`TITLE`]. Every mutation goes through [`Core`], which keeps
//! the selection valid and records undo snapshots.

use crate::model::*;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

// Where a word ends is `words`'s to say; this is the name the editor and the app call it by.
use super::words::is_cj_writing;
pub use super::words::{next_word, prev_word, word_at, word_holding, word_under};
use web_time::Instant;

pub const TITLE: BlockId = BlockId(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub block: BlockId,
    pub offset: usize,
}

impl Pos {
    pub fn new(block: BlockId, offset: usize) -> Self {
        Pos { block, offset }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Self {
        Selection { anchor: p, head: p }
    }
    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
}

/// The editor's selections: the primary one (where the IME composes, where
/// the caret is drawn first) and the secondary carets in document order.
/// A command that takes one caret clears the others; typing, Backspace,
/// Delete and the occurrence commands act on all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSet {
    primary: Selection,
    others: Vec<Selection>,
}

impl SelectionSet {
    pub fn new(primary: Selection, others: impl IntoIterator<Item = Selection>) -> Self {
        SelectionSet {
            primary,
            others: others.into_iter().collect(),
        }
    }

    pub fn primary(&self) -> Selection {
        self.primary
    }

    pub fn others(&self) -> &[Selection] {
        &self.others
    }

    /// The primary first, then the secondary carets in document order.
    pub fn iter(&self) -> impl Iterator<Item = Selection> + '_ {
        std::iter::once(self.primary).chain(self.others.iter().copied())
    }

    /// The number of selections, the primary included.
    pub fn len(&self) -> usize {
        1 + self.others.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Child(usize),
    Cell(usize, usize, usize),
}

pub type Path = Vec<Seg>;

/// A selectable stop in document order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub id: BlockId,
    /// Text-bearing (caret can move inside) vs. atomic (divider, image, ...).
    pub text: bool,
    /// Table this unit lives in, if any (selection never crosses this boundary).
    pub scope: Option<BlockId>,
}

/// The sync clash tokens (§3.4): hidden in the editor, atomic for edits.
pub(crate) const CLASH_TOKENS: [&str; 3] = [
    "<!-- delu-clash -->",
    "<!-- delu-clash-also -->",
    "<!-- /delu-clash -->",
];

/// One clash token occurrence in a document: a whole raw block, or an
/// inline span inside a text block.
#[derive(Clone, Debug)]
pub(crate) enum TokSpan {
    Block(BlockId),
    Inline(BlockId, Range<usize>),
}

/// One clash pair as a single atomic span (round-2 owner decision): pos
/// keys are (unit index, offset); a block-form span runs from its open
/// token unit through its close unit, an inline span is one block's pair
/// range. `before`/`after` are the caret stops just outside the pair.
#[derive(Clone)]
pub(crate) struct PairSpan {
    pub start: Pos,
    pub end: Pos,
    pub start_key: (usize, usize),
    pub end_key: (usize, usize),
    pub blocks: Vec<BlockId>,
    pub inline: Option<(BlockId, Range<usize>)>,
    pub before: Pos,
    pub after: Pos,
}

impl PairSpan {
    /// Whether `key` lies strictly inside the pair (its edges are valid
    /// caret stops for inline pairs; every position in a block pair's
    /// member blocks is interior).
    pub fn contains(&self, key: (usize, usize)) -> bool {
        match &self.inline {
            Some(_) => self.start_key < key && key < self.end_key,
            None => self.start_key <= key && key < self.end_key,
        }
    }
}

/// Whether `b` is a raw block holding exactly one clash token.
pub(crate) fn is_clash_token_block(b: &Block) -> bool {
    matches!(&b.kind, BlockKind::Raw { xml, .. } if CLASH_TOKENS.contains(&xml.trim()))
}

/// Clash token spans in `text` with kinds (0 open, 1 also, 2 close).
pub(crate) fn inline_token_spans(text: &str) -> Vec<(Range<usize>, u8)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = text.get(from..).and_then(|r| r.find("<!--")) {
        let at = from + rel;
        let found = CLASH_TOKENS
            .iter()
            .enumerate()
            .find(|(_, tok)| text.get(at..).is_some_and(|r| r.starts_with(**tok)));
        match found {
            Some((kind, tok)) => {
                out.push((at..at + tok.len(), kind as u8));
                from = at + tok.len();
            }
            None => from = at + 4,
        }
    }
    out
}

/// Clash tokens in user-supplied text, broken so they can never be live
/// markup again: a zero-width space after the `<` (round-2 review R2-H3).
/// Pasted, dropped, IME-committed and Vim-replaced text goes through here;
/// tokens already in the document (from sync) are never touched by this.
pub(crate) fn neutralise_clash_tokens(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("<!--") {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = text.to_string();
    for tok in CLASH_TOKENS {
        let neutral = format!("<\u{200b}{}", &tok[1..]);
        out = out.replace(tok, &neutral);
    }
    std::borrow::Cow::Owned(out)
}

/// Neutralises clash tokens in a block about to be pasted (raw token blocks
/// become plain text; inline tokens inside text are broken open).
/// Removes clash token markup from copied text: copy carries the visible
/// words of both versions, never the tokens (round-2 owner decision).
/// Export to a file keeps tokens (see `markdown::escape`).
pub(crate) fn strip_clash_tokens(text: &str) -> String {
    if !text.contains("<!--") {
        return text.to_string();
    }
    let mut out = text.to_string();
    for tok in CLASH_TOKENS {
        out = out.replace(tok, "");
    }
    out
}

fn neutralise_block_tokens(b: &mut Block) {
    let raw_token = match &b.kind {
        BlockKind::Raw { xml, .. } if CLASH_TOKENS.contains(&xml.trim()) => {
            Some(xml.trim().to_string())
        }
        _ => None,
    };
    if let Some(xml) = raw_token {
        let neutral = neutralise_clash_tokens(&xml);
        b.kind = BlockKind::Text;
        b.text = RichText::plain(&*neutral);
    } else if !matches!(b.kind, BlockKind::Code { .. }) && b.text.text.contains("<!--") {
        let neutral = neutralise_clash_tokens(&b.text.text);
        if neutral != b.text.text {
            b.text = RichText::plain(&*neutral);
        }
    }
    for c in &mut b.children {
        neutralise_block_tokens(c);
    }
}

/// Whether any block in the tree mentions a clash token (text or raw XML):
/// the [`Core::clash_maybe`] fast-path flag's initial value.
fn doc_has_clash_tokens(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| {
        b.text.text.contains("<!--")
            || matches!(&b.kind, BlockKind::Raw { xml, .. } if xml.contains("<!--"))
            || doc_has_clash_tokens(&b.children)
    })
}

// ------------------------------------------------------------------ tree access

pub fn find_path(blocks: &[Block], id: BlockId) -> Option<Path> {
    for (i, b) in blocks.iter().enumerate() {
        if b.id == id {
            return Some(vec![Seg::Child(i)]);
        }
        if let Some(mut p) = find_path(&b.children, id) {
            p.insert(0, Seg::Child(i));
            // Child paths are relative to `b`; re-root below.
            return Some(p);
        }
        if let BlockKind::Table(t) = &b.kind {
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    if let Some(mut p) = find_path(&cell.blocks, id) {
                        let first = match p[0] {
                            Seg::Child(k) => Seg::Cell(r, c, k),
                            s => s,
                        };
                        p[0] = first;
                        p.insert(0, Seg::Child(i));
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Paths of every block (table cells included), for bulk lookups that would
/// otherwise call `find_path` once per block.
pub fn path_index(blocks: &[Block]) -> HashMap<BlockId, Path> {
    fn walk(
        blocks: &[Block],
        base: &[Seg],
        seg: &dyn Fn(usize) -> Seg,
        out: &mut HashMap<BlockId, Path>,
    ) {
        for (i, b) in blocks.iter().enumerate() {
            let mut p = base.to_vec();
            p.push(seg(i));
            walk(&b.children, &p, &Seg::Child, out);
            if let BlockKind::Table(t) = &b.kind {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        walk(&cell.blocks, &p, &move |k| Seg::Cell(r, c, k), out);
                    }
                }
            }
            out.entry(b.id).or_insert(p);
        }
    }
    let mut out = HashMap::default();
    walk(blocks, &[], &Seg::Child, &mut out);
    out
}

/// Whether a block is one of `ids` or nested inside one of them.
fn inside_of(paths: HashMap<BlockId, Path>, ids: &[BlockId]) -> impl Fn(BlockId) -> bool + use<> {
    let set: HashSet<Path> = ids.iter().filter_map(|id| paths.get(id)).cloned().collect();
    move |id| {
        paths
            .get(&id)
            .is_some_and(|p| (1..=p.len()).any(|n| set.contains(&p[..n])))
    }
}

/// Every block by id (table cells included).
pub fn block_index(doc: &Document) -> HashMap<BlockId, &Block> {
    fn walk<'a>(blocks: &'a [Block], out: &mut HashMap<BlockId, &'a Block>) {
        for b in blocks {
            out.entry(b.id).or_insert(b);
            walk(&b.children, out);
            if let BlockKind::Table(t) = &b.kind {
                t.rows.iter().flatten().for_each(|c| walk(&c.blocks, out));
            }
        }
    }
    let mut out = HashMap::default();
    walk(&doc.blocks, &mut out);
    out
}

/// Position of every unit in document order.
pub fn unit_positions(units: &[Unit]) -> HashMap<BlockId, usize> {
    units.iter().enumerate().map(|(i, u)| (u.id, i)).collect()
}

// A path is interpreted as: first seg indexes the root list; each following
// seg indexes into the previous block's children (Child) or table cell (Cell).

pub fn block_at<'a>(blocks: &'a [Block], path: &[Seg]) -> Option<&'a Block> {
    let Seg::Child(i) = path[0] else { return None };
    let mut b = blocks.get(i)?;
    for seg in &path[1..] {
        b = match *seg {
            Seg::Child(k) => b.children.get(k)?,
            Seg::Cell(r, c, k) => match &b.kind {
                BlockKind::Table(t) => t.rows.get(r)?.get(c)?.blocks.get(k)?,
                _ => return None,
            },
        };
    }
    Some(b)
}

pub fn block_at_mut<'a>(blocks: &'a mut [Block], path: &[Seg]) -> Option<&'a mut Block> {
    let Seg::Child(i) = path[0] else { return None };
    let mut b = blocks.get_mut(i)?;
    for seg in &path[1..] {
        b = match *seg {
            Seg::Child(k) => b.children.get_mut(k)?,
            Seg::Cell(r, c, k) => match &mut b.kind {
                BlockKind::Table(t) => t.rows.get_mut(r)?.get_mut(c)?.blocks.get_mut(k)?,
                _ => return None,
            },
        };
    }
    Some(b)
}

/// The list containing the block at `path`, and its index in that list.
pub fn siblings_at<'a>(blocks: &'a [Block], path: &[Seg]) -> Option<(&'a [Block], usize)> {
    let (last, outer) = path.split_last()?;
    if outer.is_empty() {
        let Seg::Child(i) = *last else { return None };
        return Some((blocks, i));
    }
    let parent = block_at(blocks, outer)?;
    match (*last, &parent.kind) {
        (Seg::Child(k), _) => Some((&parent.children, k)),
        (Seg::Cell(r, c, k), BlockKind::Table(t)) => Some((&t.rows.get(r)?.get(c)?.blocks, k)),
        _ => None,
    }
}

/// `siblings_at` for writing.
pub fn container_mut<'a>(
    blocks: &'a mut Vec<Block>,
    path: &[Seg],
) -> Option<(&'a mut Vec<Block>, usize)> {
    if path.len() == 1 {
        let Seg::Child(i) = path[0] else { return None };
        return Some((blocks, i));
    }
    let parent = block_at_mut(blocks, &path[..path.len() - 1])?;
    match *path.last()? {
        Seg::Child(k) => Some((&mut parent.children, k)),
        Seg::Cell(r, c, k) => match &mut parent.kind {
            BlockKind::Table(t) => Some((&mut t.rows.get_mut(r)?.get_mut(c)?.blocks, k)),
            _ => None,
        },
    }
}

pub fn parent_path(path: &[Seg]) -> Option<&[Seg]> {
    if path.len() > 1 {
        Some(&path[..path.len() - 1])
    } else {
        None
    }
}

/// Maximum nesting of text blocks below one container.
pub const MAX_NEST_DEPTH: usize = 16;

/// Nesting depth of the block at `path` counted from its nearest container
/// (document root or table cell).
fn nest_depth(path: &[Seg]) -> usize {
    path.iter()
        .rev()
        .take_while(|s| matches!(s, Seg::Child(_)))
        .count()
}

fn seg_index(s: Seg) -> usize {
    match s {
        Seg::Child(i) | Seg::Cell(_, _, i) => i,
    }
}

fn with_index(s: Seg, i: usize) -> Seg {
    match s {
        Seg::Child(_) => Seg::Child(i),
        Seg::Cell(r, c, _) => Seg::Cell(r, c, i),
    }
}

pub fn units(doc: &Document) -> Vec<Unit> {
    units_of(doc, false)
}

/// [`units`] with every fold open: what Find reads, so folded words are never out of reach.
pub fn units_with_folds_open(doc: &Document) -> Vec<Unit> {
    units_of(doc, true)
}

fn units_of(doc: &Document, open: bool) -> Vec<Unit> {
    let mut out = vec![Unit {
        id: TITLE,
        text: true,
        scope: None,
    }];
    fn walk(blocks: &[Block], open: bool, scope: Option<BlockId>, out: &mut Vec<Unit>) {
        let mut hide_below: Option<u8> = None;
        for b in blocks {
            // Folded headings hide following siblings until a heading of the
            // same or higher level.
            if let Some(level) = hide_below {
                match b.kind {
                    BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                    _ => continue,
                }
            }
            if b.kind.has_text() {
                out.push(Unit {
                    id: b.id,
                    text: true,
                    scope,
                });
                if let BlockKind::Heading { level, .. } = b.kind
                    && b.folded
                    && !open
                {
                    hide_below = Some(level);
                }
                if open || !b.folded {
                    walk(&b.children, open, scope, out);
                }
            } else if b.kind.is_container() {
                match folded_first_line(b).filter(|_| !open) {
                    Some(first) if first.kind.has_text() => out.push(Unit {
                        id: first.id,
                        text: true,
                        scope,
                    }),
                    Some(first) => walk(std::slice::from_ref(first), open, scope, out),
                    None => walk(&b.children, open, scope, out),
                }
            } else if let BlockKind::Table(t) = &b.kind {
                for row in &t.rows {
                    for cell in row {
                        walk(&cell.blocks, open, Some(b.id), out);
                    }
                }
            } else {
                out.push(Unit {
                    id: b.id,
                    text: false,
                    scope,
                });
            }
        }
    }
    walk(&doc.blocks, open, None, &mut out);
    out
}

/// The one line a folded toggle shows: its first block (the bold title, or the first paragraph).
fn folded_first_line(b: &Block) -> Option<&Block> {
    b.children
        .first()
        .filter(|_| b.is_toggle() && b.is_folded())
}

/// Whether the path `p` goes through what the toggle `a`, at `p[..n]`, still shows folded: its
/// first line.
fn on_title_line(a: &Block, p: &[Seg], n: usize) -> bool {
    p[n] == Seg::Child(0)
        && (n + 1 == p.len() || a.children.first().is_some_and(|f| !f.kind.has_text()))
}

/// Whether the block at `path` is inside a folded toggle, its first line included.
fn in_folded_toggle(blocks: &[Block], path: &[Seg]) -> bool {
    (1..path.len())
        .any(|n| block_at(blocks, &path[..n]).is_some_and(|a| a.is_toggle() && a.is_folded()))
}

/// The grapheme start before `offset`. An offset past the end or inside a
/// character is first floored to a character edge, so this never panics.
pub fn prev_grapheme(s: &str, offset: usize) -> usize {
    let offset = s.floor_char_boundary(offset);
    s[..offset]
        .grapheme_indices(true)
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

/// The grapheme end after `offset`. An offset past the end or inside a
/// character is first floored to a character edge, so this never panics.
pub fn next_grapheme(s: &str, offset: usize) -> usize {
    let offset = s.floor_char_boundary(offset);
    s[offset..]
        .graphemes(true)
        .next()
        .map(|g| offset + g.len())
        .unwrap_or(s.len())
}

/// `t` as title text: plain, on one line (line breaks become spaces), the
/// way paste writes the title (C07-08).
fn title_text(t: &RichText) -> RichText {
    RichText::plain(t.plain_text().replace(['\r', '\n'], " "))
}

/// Every character of `s` with its case swapped (⌘⇧U, Vim `~`).
pub(crate) fn swap_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_lowercase() {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// `range` of `t` rebuilt run by run: `f` maps each run's text and marks,
/// so a bold word or a link inside the range keeps its own marks (C07-05).
fn remap_runs(
    t: &RichText,
    range: &Range<usize>,
    mut f: impl FnMut(&str, &Marks) -> (String, Marks),
) -> RichText {
    let mut out = RichText::default();
    for (r, m) in t.spans() {
        let (s, e) = (r.start.max(range.start), r.end.min(range.end));
        let Some(part) = t.text.get(s..e).filter(|p| !p.is_empty()) else {
            continue;
        };
        let (text, marks) = f(part, m);
        if !text.is_empty() {
            out.push(&text, marks);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropPlace {
    Before,
    After,
    FirstChild,
}

// ------------------------------------------------------------------ core

#[derive(Clone)]
struct Snapshot {
    doc: Document,
    sel: Selection,
    /// The secondary carets at the step, restored with the primary.
    extras: Vec<Selection>,
    /// Rough heap size of `doc`, for the undo budget.
    bytes: usize,
}

/// The undo history keeps at most this many steps …
const UNDO_STEPS: usize = 500;
/// … and roughly this much memory (every step is a whole document), but
/// never fewer than `UNDO_MIN_STEPS` steps however long the document.
/// 32 MiB keeps a long session in a large note well inside the app's memory
/// budget (X04-12); short notes still get the full `UNDO_STEPS`.
const UNDO_BYTES: usize = 32 << 20;
const UNDO_MIN_STEPS: usize = 20;

fn doc_bytes(doc: &Document) -> usize {
    let mut n = doc.title.text.len();
    doc.for_each_block(|b| {
        n += std::mem::size_of::<Block>()
            + b.text.text.len()
            + b.text.runs.len() * std::mem::size_of::<crate::model::Run>();
        // A link's address and an inline object's source are often longer than their run.
        for r in &b.text.runs {
            n += r.marks.link.as_ref().map_or(0, String::len)
                + r.marks.inline.as_ref().map_or(0, |i| i.xml.len());
        }
        if let BlockKind::Raw { xml, .. } = &b.kind {
            n += xml.len();
        }
    });
    n
}

impl Snapshot {
    fn new(doc: Document, sel: Selection, extras: Vec<Selection>) -> Self {
        let bytes = doc_bytes(&doc);
        Snapshot {
            doc,
            sel,
            extras,
            bytes,
        }
    }
}

/// A note's undo and redo steps, taken out of its editor ([`Core::take_history`]) to be given
/// back when the note is opened again ([`ClosedHistories`](super::closed::ClosedHistories)).
/// Steps are only ever moved, never copied.
#[derive(Default)]
pub struct History {
    undo: std::collections::VecDeque<std::sync::Arc<Snapshot>>,
    redo: Vec<std::sync::Arc<Snapshot>>,
}

impl History {
    /// Whether there is no step either way.
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }

    /// Rough heap size of all the steps.
    pub fn bytes(&self) -> usize {
        self.steps().map(|s| s.bytes).sum()
    }

    fn steps(&self) -> impl Iterator<Item = &std::sync::Arc<Snapshot>> {
        self.undo.iter().chain(&self.redo)
    }

    /// Every file source these steps can still bring back.
    pub fn asset_refs(&self) -> Vec<String> {
        let mut out = vec![];
        for s in self.steps() {
            asset_refs_of(&s.doc, &mut out);
        }
        out
    }

    /// Drops the steps farthest from the note, the oldest Undo first, until the rest fits `max`.
    pub(crate) fn trim(&mut self, max: usize) {
        let mut total = self.bytes();
        while total > max {
            let old = match self.undo.pop_front() {
                Some(s) => s,
                None if !self.redo.is_empty() => self.redo.remove(0),
                None => break,
            };
            total -= old.bytes;
        }
    }

    /// The note was renamed: no step brings the old title, and with it the old file name, back.
    pub(crate) fn receive_file_title(&mut self, title: &str) {
        for snapshot in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            let snapshot = std::sync::Arc::make_mut(snapshot);
            retitle(&mut snapshot.doc, &mut snapshot.sel, title);
            snapshot.bytes = doc_bytes(&snapshot.doc);
        }
    }
}

/// Puts `title` in `doc`, keeping a caret in the title on a character of it.
fn retitle(doc: &mut Document, sel: &mut Selection, title: &str) {
    doc.title = RichText::plain(title);
    for pos in [&mut sel.anchor, &mut sel.head] {
        if pos.block == TITLE {
            pos.offset = title
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain(std::iter::once(title.len()))
                .take_while(|i| *i <= pos.offset)
                .last()
                .unwrap_or(0);
        }
    }
}

/// The cover, images and attachments (inline ones too) of `doc`.
fn asset_refs_of(doc: &Document, out: &mut Vec<String>) {
    out.extend(doc.cover.as_ref().map(|c| c.src.clone()));
    doc.for_each_block(|b| {
        match &b.kind {
            BlockKind::Image { src, .. } | BlockKind::File(FileBlock { src, .. }) => {
                out.push(src.clone())
            }
            _ => {}
        }
        out.extend(
            b.text
                .runs
                .iter()
                .filter_map(|r| r.marks.inline.as_ref().and_then(Inline::file))
                .map(|f| f.src.clone()),
        );
    });
}

/// The object replacement character standing for an equation.
pub const EQUATION: &str = "\u{fffc}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Delete,
    /// Typing in an equation's editor.
    Equation,
    Other,
}

/// A smart-punctuation substitution (W5, "The typographer's blink"): the glyph
/// that replaced what was typed. The editor may show it briefly; it is never
/// stored with the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Typographic {
    /// `--` became —.
    EmDash,
    /// `...` became ….
    Ellipsis,
    /// A `"` typed after a space or an opening mark became “.
    OpenDoubleQuote,
    /// A `"` typed after a word became ”.
    CloseDoubleQuote,
    /// A `'` typed after a space or an opening mark became ‘.
    OpenSingleQuote,
    /// A `'` typed after a letter became ’ (an apostrophe or a closing quote).
    Apostrophe,
}

/// Block-selection mode: blocks from `anchor` to `head` in visible order.
/// The icon is file-level meta, and folding is not undoable:
/// undo and redo keep both as they are now instead of the snapshot's.
fn keep_outside_history(now: &Document, restored: &mut Document) {
    restored.icon = now.icon.clone();
    let mut folded = HashMap::default();
    now.for_each_block(|b| {
        folded.insert(b.id, b.folded);
    });
    // Of the blocks in table cells only code blocks fold.
    fn walk(blocks: &mut [Block], folded: &HashMap<BlockId, bool>) {
        for b in blocks {
            if let Some(f) = folded.get(&b.id) {
                b.folded = *f;
            }
            walk(&mut b.children, folded);
            if let BlockKind::Table(t) = &mut b.kind {
                t.rows
                    .iter_mut()
                    .flatten()
                    .for_each(|cell| walk(&mut cell.blocks, folded));
            }
        }
    }
    walk(&mut restored.blocks, &folded);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSel {
    pub anchor: BlockId,
    pub head: BlockId,
}

#[derive(Clone, Debug, PartialEq)]
enum Stop {
    Cell(BlockId, usize, usize),
    Block(BlockId),
    Root,
}

/// Whether the block at `outer` is the one at `inner` or one of its ancestors.
fn covers(outer: &[Seg], inner: &[Seg]) -> bool {
    outer.len() <= inner.len() && inner.starts_with(outer)
}

/// See [`Core::address_of`].
pub type AddressOf = std::rc::Rc<dyn Fn(&InlineKind) -> Option<String>>;

/// See [`Core::title_of`].
pub type TitleOf = std::rc::Rc<dyn Fn(&str) -> Option<String>>;

#[derive(Clone)]
pub struct Core {
    pub doc: Document,
    pub sel: Selection,
    /// Secondary carets and selections (code editor mode), in document order.
    /// The primary stays in `sel`, so the IME, the caret and every existing
    /// single-caret path keep working.
    extras: Vec<Selection>,
    /// The sets the occurrence commands replaced, for ⌘U (latest last).
    selection_history: Vec<SelectionSet>,
    /// The selection before each ⌃⇧→ step, for ⌃⇧← to walk back.
    expansions: Vec<(Selection, Option<BlockSel>)>,
    /// Set while whole blocks are selected (Esc, handle click, ⌘A, ⇧↑ at a block edge).
    pub block_sel: Option<BlockSel>,
    /// Set while table cells are selected (a cell drag, a row / column bar
    /// click). The caret stays collapsed in the anchor cell meanwhile.
    pub cell_sel: Option<super::table_ops::CellSel>,
    /// Marks to apply to the next typed text (set by ⌘B etc. on a caret).
    pub pending_marks: Option<Marks>,
    undo: std::collections::VecDeque<std::sync::Arc<Snapshot>>,
    redo: Vec<std::sync::Arc<Snapshot>>,
    last_edit: Option<(EditKind, Instant, BlockId)>,
    pub dirty: bool,
    /// Bumped by every change to the document, including folding.
    pub generation: u64,
    /// `find_path` memo. Entries are checked against the tree on use, so
    /// edits never need to invalidate it; a stale entry triggers a rebuild.
    paths: RefCell<HashMap<BlockId, Path>>,
    /// Clash pair scan memo, keyed by `generation` (round-1 review M9: the
    /// scan is cached per document revision, not rebuilt per keystroke).
    clash_cache: RefCell<(u64, Vec<Vec<TokSpan>>)>,
    /// Fast-path flag: the document may contain clash tokens at all
    /// (round-2 review (c): notes without any skip every token scan and
    /// keep the pre-clash typing allocation counts).
    clash_maybe: Cell<bool>,
    /// Memo hits since the last rebuild.
    path_hits: Cell<u32>,
    /// Misses since the last rebuild, and how many it takes to rebuild.
    path_misses: Cell<(u32, u32)>,
    /// A message for the view to toast (e.g. 当前位置不支持粘贴表格).
    pub notice: Option<&'static str>,
    /// The spaces the last `enter` split trimmed from its seam, with the two
    /// halves as it left them. Merging those exact halves back restores the
    /// spaces, so an accidental Enter + Backspace is a no-op; any other merge
    /// joins verbatim. Replaced by the next split, consumed by its merge.
    split_seam: Option<SplitSeam>,
    /// Backspace at the start of the body merges the first paragraph into the
    /// title and moves the caret there (设置 › 退格键回到标题).
    pub backspace_to_title: bool,
    /// The blocks with commented or highlighted words and where the last of them ends, as the
    /// view draws them. Comments are found in the note's text, which the title is not part of,
    /// so words that carry one do not join it.
    pub anchored: Vec<(BlockId, usize)>,
    /// The address the note's file writes for a file card or a mention. Set by the view,
    /// which has the library; without it a file is named by its path as held.
    pub address_of: Option<AddressOf>,
    /// The title a mentioned page has now, by its id, as its chip shows it. Set by the view;
    /// without it a mention is named by its title as held.
    pub title_of: Option<TitleOf>,
    /// The note is a Markdown file, which cannot keep heading numbers: a number typed on a
    /// heading stays text.
    pub markdown_file: bool,
    /// Where the caret last typed between a `$` / `$$` pair (#69): the pair
    /// becomes an equation once the caret leaves it (`equation_on_leave`).
    typed_in_equation: Option<Pos>,
    /// An open edit group (`begin_group`): its edits are one undo step.
    group: EditGroup,
}

/// Vim's undo unit (one command, or one Insert from the command that began it to Esc), however
/// many checkpoints its edits take and however slowly it is typed: `Some(false)` open with no
/// snapshot yet, `Some(true)` once its first checkpoint took one. A copy of the `Core` (another
/// window taking this document) starts outside any group: its own edits must record their own.
#[derive(Debug, Default)]
struct EditGroup(Option<bool>);

impl Clone for EditGroup {
    fn clone(&self) -> Self {
        EditGroup(None)
    }
}

/// The post-move note as one value. The held frame paints these blocks; the
/// drop puts the very same worked-out blocks in the note, so the two cannot
/// disagree.
#[derive(Clone, Debug)]
pub struct MoveFrame {
    /// The blocks the move carries or changes, as they are after it, in
    /// document order, with their real ids, kinds and children. A block the
    /// move removes is absent, and so is one that only shifts.
    pub blocks: Vec<Block>,
    /// The affected blocks after the deletion only: the hit-test text for each
    /// affected id, never the pre-lift layout.
    pub stable: Vec<(BlockId, RichText)>,
    /// The carried run's ranges in [`Self::blocks`], for the tint.
    pub carried: Vec<(BlockId, Range<usize>)>,
    /// The selection the commit leaves.
    pub selection: (Pos, Pos),
    /// The one old-to-new map the preview and the sidecar write share.
    pub map: MoveMap,
    /// [`Core::generation`] when the frame was planned. An edit, undo or
    /// fold since then makes the frame stale: committing it would overwrite
    /// that change, so [`Core::commit_move_frame`] refuses it (A02-01).
    pub generation: u64,
    /// The top-level blocks the drop replaces, and what replaces them. Shared:
    /// the app keeps a clone of the frame for every held block.
    replaced: Range<usize>,
    replacement: Arc<[Block]>,
}

/// A move worked out on a copy of the top-level blocks it touches, containers
/// and nested blocks included, so the copy is edited exactly as the note would
/// be. The note itself is untouched.
struct WorkedMove {
    /// The note's top-level blocks to replace...
    replaced: Range<usize>,
    /// ...and what replaces them.
    replacement: Vec<Block>,
    /// The affected blocks after the move, in document order.
    blocks: Vec<Block>,
    stable: Vec<(BlockId, RichText)>,
    carried: Vec<(BlockId, Range<usize>)>,
    selection: (Pos, Pos),
}

/// The one rule that maps marks, anchors and find hits through a move.
/// Filled by [`Core::plan_move_frame`] from the plan's own text traces.
#[derive(Clone, Debug, Default)]
pub struct MoveMap {
    blocks: Vec<BlockTrace>,
    rehome: Vec<MarkRehome>,
}

#[derive(Clone, Debug)]
struct BlockTrace {
    id: BlockId,
    #[allow(dead_code, reason = "the map records the plan's own text traces")]
    old: RichText,
    #[allow(dead_code, reason = "the map records the plan's own text traces")]
    stable: RichText,
    new: RichText,
    /// The lifted run's old bytes in this block, when this is the source.
    run: Option<Range<usize>>,
    /// The carried run's bytes in the new block, for a mark wholly on it.
    carried_new: Option<Range<usize>>,
    /// The source deletion's byte shift; the target insertion uses
    /// `insert_at` and `insert_len` from the plan's own text.
    seam: isize,
    insert_at: usize,
    insert_len: isize,
    is_source: bool,
    is_target: bool,
    /// The block left its place and arrived as itself: marks stay as they were.
    whole: bool,
}

#[derive(Clone, Debug)]
struct MarkRehome {
    from_block: BlockId,
    from: Range<usize>,
    to_block: BlockId,
    to: Range<usize>,
}

impl MoveMap {
    fn at_char_boundaries(text: &str, start: usize, end: usize) -> Option<Range<usize>> {
        let len = text.len();
        let mut a = start.min(len);
        while a > 0 && !text.is_char_boundary(a) {
            a -= 1;
        }
        let mut b = end.min(len);
        while b < len && !text.is_char_boundary(b) {
            b += 1;
        }
        (a <= b && text.get(a..b).is_some()).then_some(a..b)
    }

    /// The one rule that maps a mark, find hit, link or annotation from the
    /// document before the move onto the frame. Never detaches: a move only
    /// relocates text, so one contiguous range always exists.
    #[must_use]
    pub fn mark_range(&self, id: BlockId, range: Range<usize>) -> Option<(BlockId, Range<usize>)> {
        if range.start > range.end {
            return None;
        }
        if let Some(re) = self
            .rehome
            .iter()
            .find(|r| r.from_block == id && range.start >= r.from.start && range.end <= r.from.end)
        {
            let trace = self.blocks.iter().find(|t| t.id == re.to_block)?;
            let a = re.to.start + (range.start - re.from.start);
            let b = re.to.start + (range.end - re.from.start);
            return Some((
                re.to_block,
                Self::at_char_boundaries(&trace.new.text, a, b)?,
            ));
        }
        let trace = self.blocks.iter().find(|t| t.id == id)?;
        if trace.whole || (!trace.is_source && !trace.is_target) {
            return Some((
                id,
                Self::at_char_boundaries(&trace.new.text, range.start, range.end)?,
            ));
        }
        if let (Some(run), Some(carried)) = (&trace.run, &trace.carried_new) {
            let overlap = range
                .end
                .min(run.end)
                .saturating_sub(range.start.max(run.start));
            if overlap.saturating_mul(2) > range.end.saturating_sub(range.start) {
                return Some((id, carried.clone()));
            }
        }
        let edge = |off: usize, is_end: bool| -> usize {
            if trace.is_source {
                let run = trace.run.clone().unwrap_or(0..0);
                let len = run.end.saturating_sub(run.start);
                if off <= run.start {
                    off
                } else if off >= run.end {
                    (off as isize - len as isize + trace.seam).max(0) as usize
                } else {
                    (run.start as isize + trace.seam).max(0) as usize
                }
            } else if off < trace.insert_at {
                off
            } else if off > trace.insert_at {
                (off as isize + trace.insert_len).max(0) as usize
            } else if is_end {
                off
            } else {
                (off as isize + trace.insert_len).max(0) as usize
            }
        };
        let (a, mut b) = (edge(range.start, false), edge(range.end, true));
        let insertion_split =
            (a as isize) < trace.insert_at as isize && (b as isize) > trace.insert_at as isize;
        if trace.is_source {
            let run = trace.run.clone().unwrap_or(0..0);
            if (!run.is_empty() && range.start < run.start && range.end > run.end)
                || insertion_split
            {
                // The run is inside the mark in the new text: one hull covers
                // both surviving sides and the run at its new place.
                b = (b as isize + trace.insert_len).max(0) as usize;
            }
        } else if range.start < trace.insert_at && range.end > trace.insert_at {
            b = (b as isize + trace.insert_len).max(0) as usize;
        }
        Some((id, Self::at_char_boundaries(&trace.new.text, a, b)?))
    }
}

/// A validated move, ready to commit: the ordered source, the mapped
/// destination, the two seams and the carried blocks. Built by
/// [`Self::plan_move_op`]; consumed by [`Self::commit_move_op`]. The
/// preview and the edit both run that one commit.
struct MoveOp {
    s: Pos,
    e: Pos,
    mapped: Pos,
    source_seam: Seam,
    dest_seam: Seam,
    blocks: Vec<Block>,
}

impl Core {
    pub fn new(doc: Document) -> Self {
        let first = units(&doc).get(1).map(|u| u.id).unwrap_or(TITLE);
        // A note does not open with the caret in a folded toggle or code block.
        let hidden = find_path(&doc.blocks, first).is_some_and(|p| {
            in_folded_toggle(&doc.blocks, &p)
                || block_at(&doc.blocks, &p)
                    .is_some_and(|b| b.folded && matches!(b.kind, BlockKind::Code { .. }))
        });
        let start = if doc.title.is_empty() || hidden {
            TITLE
        } else {
            first
        };
        let clash_maybe = Cell::new(doc_has_clash_tokens(&doc.blocks));
        Core {
            doc,
            sel: Selection::caret(Pos::new(start, 0)),
            extras: vec![],
            selection_history: vec![],
            expansions: vec![],
            block_sel: None,
            cell_sel: None,
            pending_marks: None,
            undo: Default::default(),
            redo: vec![],
            last_edit: None,
            dirty: false,
            generation: 0,
            paths: Default::default(),
            clash_cache: RefCell::new((u64::MAX, Vec::new())),
            clash_maybe,
            path_hits: Cell::new(u32::MAX),
            path_misses: Cell::new((0, 1)),
            notice: None,
            backspace_to_title: false,
            anchored: Vec::new(),
            address_of: None,
            title_of: None,
            markdown_file: false,
            split_seam: None,
            typed_in_equation: None,
            group: EditGroup(None),
        }
    }

    // ---- lookup

    pub fn text_of(&self, id: BlockId) -> Option<&RichText> {
        if id == TITLE {
            return Some(&self.doc.title);
        }
        let p = self.path(id)?;
        // Atomic blocks (divider, image, ...) have no caret text.
        block_at(&self.doc.blocks, &p)
            .filter(|b| b.kind.has_text())
            .map(|b| &b.text)
    }

    /// Path of block `id` (cf. `find_path`), answered from the memo when
    /// its entry still points at the block.
    pub fn path(&self, id: BlockId) -> Option<Path> {
        if let Some(p) = self.paths.borrow().get(&id)
            && block_at(&self.doc.blocks, p).is_some_and(|b| b.id == id)
        {
            self.path_hits.set(self.path_hits.get().saturating_add(1));
            return Some(p.clone());
        }
        // A rebuild costs many searches. When the last one went stale before
        // it paid off (a loop restructuring the tree at every step), search
        // directly for a while, backing off further each time.
        let (misses, need) = self.path_misses.get();
        if misses + 1 < need {
            self.path_misses.set((misses + 1, need));
            return find_path(&self.doc.blocks, id);
        }
        let need = if self.path_hits.get() < 64 {
            (need * 2).min(1 << 16)
        } else {
            1
        };
        self.path_misses.set((0, need));
        *self.paths.borrow_mut() = path_index(&self.doc.blocks);
        self.path_hits.set(0);
        self.paths.borrow().get(&id).cloned()
    }

    pub fn text_mut(&mut self, id: BlockId) -> Option<&mut RichText> {
        self.clash_cache.borrow_mut().0 = u64::MAX;
        if id == TITLE {
            return Some(&mut self.doc.title);
        }
        let p = self.path(id)?;
        block_at_mut(&mut self.doc.blocks, &p)
            .filter(|b| b.kind.has_text())
            .map(|b| &mut b.text)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        let p = self.path(id)?;
        block_at(&self.doc.blocks, &p)
    }

    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.generation += 1;
        let p = self.path(id)?;
        block_at_mut(&mut self.doc.blocks, &p)
    }

    pub fn parent_of(&self, id: BlockId) -> Option<&Block> {
        let p = self.path(id)?;
        let pp = parent_path(&p)?;
        block_at(&self.doc.blocks, pp)
    }

    pub fn is_in_table(&self, id: BlockId) -> bool {
        self.path(id)
            .is_some_and(|p| p.iter().any(|s| matches!(s, Seg::Cell(..))))
    }

    pub fn units(&self) -> Vec<Unit> {
        units(&self.doc)
    }

    fn unit_index(&self, units: &[Unit], id: BlockId) -> Option<usize> {
        units.iter().position(|u| u.id == id)
    }

    pub fn len_of(&self, id: BlockId) -> usize {
        self.text_of(id).map(|t| t.len()).unwrap_or(0)
    }

    /// (start, end) of the selection in document order.
    pub fn ordered(&self) -> (Pos, Pos) {
        self.order(self.sel.anchor, self.sel.head)
    }

    /// `a` and `b`, the earlier in document order first.
    pub fn order(&self, a: Pos, b: Pos) -> (Pos, Pos) {
        if a.block == b.block {
            return if a.offset <= b.offset { (a, b) } else { (b, a) };
        }
        self.ordered_points(a, b, &self.units())
    }

    /// `ordered` with the units already at hand.
    pub fn ordered_in(&self, us: &[Unit]) -> (Pos, Pos) {
        let s = self.sel;
        if s.anchor.block == s.head.block {
            return self.ordered();
        }
        let a = self.unit_index(us, s.anchor.block).unwrap_or(0);
        let h = self.unit_index(us, s.head.block).unwrap_or(0);
        if a <= h {
            (s.anchor, s.head)
        } else {
            (s.head, s.anchor)
        }
    }

    /// Selected byte range inside block `id`, if the selection touches it.
    pub fn range_in(&self, id: BlockId, units: &[Unit]) -> Option<Range<usize>> {
        self.range_in_selection(self.sel, id, units)
    }

    /// [`Self::range_in`] for a selection other than the primary (secondary
    /// carets are painted with it).
    pub fn range_in_selection(
        &self,
        sel: Selection,
        id: BlockId,
        units: &[Unit],
    ) -> Option<Range<usize>> {
        let (s, e) = self.ordered_points(sel.anchor, sel.head, units);
        if s.block == e.block {
            return (s.block == id).then_some(s.offset..e.offset);
        }
        let si = self.unit_index(units, s.block)?;
        let ei = self.unit_index(units, e.block)?;
        let i = self.unit_index(units, id)?;
        if i < si || i > ei {
            return None;
        }
        let len = self.len_of(id);
        let a = if i == si { s.offset } else { 0 };
        let b = if i == ei { e.offset } else { len };
        Some(a..b)
    }

    // ---- several selections (code editor mode)

    /// The secondary selections, in document order; the primary is [`Self::sel`].
    pub fn extras(&self) -> &[Selection] {
        &self.extras
    }

    /// The primary plus the secondary selections.
    pub fn selections(&self) -> SelectionSet {
        SelectionSet::new(self.sel, self.extras.iter().copied())
    }

    pub fn set_selections(&mut self, set: SelectionSet) {
        self.sel = set.primary;
        self.extras = set.others;
        self.expansions.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.sort_extras();
    }

    /// Back to one caret: every single-caret command goes through here.
    /// The occurrence history goes too: it describes a caret set that a
    /// movement or an edit has made stale.
    pub fn clear_extras(&mut self) {
        self.extras.clear();
        self.selection_history.clear();
        self.expansions.clear();
    }

    /// Add a collapsed caret at `p` (Alt+click, ⌘⌥↑/↓). Refused in the title,
    /// on an atomic block, inside an existing selection, or where the primary
    /// already is.
    pub fn add_caret(&mut self, p: Pos) -> bool {
        self.expansions.clear();
        let p = self.clash_clamp_pos_dir(p, true);
        if self.block_sel.is_some() || self.cell_sel.is_some() || p.block == TITLE {
            return false;
        }
        let Some(len) = self.text_of(p.block).map(|t| t.len()) else {
            return false;
        };
        // A caret never sits inside a character: the multi-caret edits slice
        // the text at it (C07-01).
        let Some(offset) = self
            .text_of(p.block)
            .map(|t| t.text.floor_char_boundary(p.offset))
        else {
            return false;
        };
        let p = Pos::new(p.block, offset.min(len));
        let new = Selection::caret(p);
        if self.sel.is_collapsed() && new.anchor == self.sel.head {
            return false;
        }
        if self.selections_overlap(self.sel, new)
            || self.extras.iter().any(|s| self.selections_overlap(*s, new))
        {
            return false;
        }
        self.extras.push(new);
        self.sort_extras();
        true
    }

    /// Whether two selections share text (touching is not overlapping).
    fn selections_overlap(&self, a: Selection, b: Selection) -> bool {
        if a.anchor.block != a.head.block || b.anchor.block != b.head.block {
            return false;
        }
        if a.anchor.block != b.anchor.block {
            return false;
        }
        let (a0, a1) = if a.anchor.offset <= a.head.offset {
            (a.anchor.offset, a.head.offset)
        } else {
            (a.head.offset, a.anchor.offset)
        };
        let (b0, b1) = if b.anchor.offset <= b.head.offset {
            (b.anchor.offset, b.head.offset)
        } else {
            (b.head.offset, b.anchor.offset)
        };
        a0 <= b1 && b0 <= a1
    }

    /// Sort the secondary carets into document order.
    fn sort_extras(&mut self) {
        if self.clash_maybe.get() {
            let clamped: Vec<Selection> = self
                .extras
                .iter()
                .map(|s| Selection {
                    anchor: self.clash_clamp_pos_dir(s.anchor, true),
                    head: self.clash_clamp_pos_dir(s.head, true),
                })
                .collect();
            self.extras = clamped;
        }
        let us = self.units();
        let mut keyed: Vec<(Selection, (usize, usize))> = self
            .extras
            .iter()
            .map(|s| (*s, self.selection_order(*s, &us)))
            .collect();
        keyed.sort_by_key(|(_, key)| *key);
        self.extras = keyed.into_iter().map(|(s, _)| s).collect();
    }

    fn selection_order(&self, sel: Selection, us: &[Unit]) -> (usize, usize) {
        let (a, b) = if sel.anchor.offset <= sel.head.offset {
            (sel.anchor, sel.head)
        } else {
            (sel.head, sel.anchor)
        };
        let ia = self.unit_index(us, a.block).unwrap_or(usize::MAX);
        let ib = self.unit_index(us, b.block).unwrap_or(usize::MAX);
        if ia < ib || (ia == ib && a.offset <= b.offset) {
            (ia, a.offset)
        } else {
            (ib, b.offset)
        }
    }

    /// ⌘⌥↑: add a caret on the line above the primary, at the same column.
    pub fn add_caret_above(&mut self) -> bool {
        self.add_caret_vertically(false)
    }

    /// ⌘⌥↓: add a caret on the line below the primary, at the same column.
    pub fn add_caret_below(&mut self) -> bool {
        self.add_caret_vertically(true)
    }

    fn add_caret_vertically(&mut self, down: bool) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let head = self.sel.head;
        if head.block == TITLE || self.is_in_table(head.block) {
            return false;
        }
        let Some(text) = self.text_of(head.block).map(|t| t.text.clone()) else {
            return false;
        };
        let (line, line_start, _) = line_at(&text, head.offset);
        // The column is counted in characters, not bytes: a byte column
        // applied to another line can land inside a character (C07-01).
        let column = text
            .get(line_start..text.floor_char_boundary(head.offset))
            .map_or(0, |s| s.chars().count());
        let at_column = |t: &str, (start, end): (usize, usize)| {
            start
                + t.get(start..end)
                    .map_or(0, |l| char_column_offset(l, column))
        };
        let target = if down {
            if line + 1 < line_count(&text) {
                Some(Pos::new(
                    head.block,
                    at_column(&text, nth_line(&text, line + 1)),
                ))
            } else {
                self.adjacent_text_block(head.block, true).and_then(|id| {
                    let t = &self.text_of(id)?.text;
                    Some(Pos::new(id, at_column(t, nth_line(t, 0))))
                })
            }
        } else if line > 0 {
            Some(Pos::new(
                head.block,
                at_column(&text, nth_line(&text, line - 1)),
            ))
        } else {
            self.adjacent_text_block(head.block, false).and_then(|id| {
                let t = &self.text_of(id)?.text;
                Some(Pos::new(
                    id,
                    at_column(t, nth_line(t, line_count(t).saturating_sub(1))),
                ))
            })
        };
        target.is_some_and(|p| self.add_caret(p))
    }

    /// The immediately neighbouring text unit, for a caret moved a line up or
    /// down across a block edge.
    fn adjacent_text_block(&self, id: BlockId, down: bool) -> Option<BlockId> {
        let us = self.units();
        let i = self.unit_index(&us, id)?;
        let next = if down {
            us.get(i + 1)?
        } else {
            i.checked_sub(1).and_then(|k| us.get(k))?
        };
        (next.text && next.scope == us[i].scope && next.id != TITLE && !self.is_in_table(next.id))
            .then_some(next.id)
    }

    // ---- occurrences (⌘D, ⌘⇧L, ⌘K ⌘D, ⌘U in code mode)

    /// What an occurrence command repeats: the selection's text, or the word
    /// under a collapsed caret (selecting it is the command's first step).
    fn occurrence_query(&self) -> Option<(String, Selection, bool)> {
        let sel = self.sel;
        if !sel.is_collapsed() {
            if sel.anchor.block != sel.head.block || sel.anchor.block == TITLE {
                return None;
            }
            let t = self.text_of(sel.anchor.block)?;
            let (a, b) = if sel.anchor.offset <= sel.head.offset {
                (sel.anchor.offset, sel.head.offset)
            } else {
                (sel.head.offset, sel.anchor.offset)
            };
            let needle = t.text.get(a..b)?.to_string();
            if needle.is_empty() {
                return None;
            }
            return Some((
                needle,
                Selection {
                    anchor: Pos::new(sel.anchor.block, a),
                    head: Pos::new(sel.anchor.block, b),
                },
                false,
            ));
        }
        if sel.head.block == TITLE {
            return None;
        }
        let t = self.text_of(sel.head.block)?;
        let r = word_at(&t.text, sel.head.offset);
        if r.is_empty() {
            return None;
        }
        let needle = t.text.get(r.clone())?.to_string();
        Some((
            needle,
            Selection {
                anchor: Pos::new(sel.head.block, r.start),
                head: Pos::new(sel.head.block, r.end),
            },
            true,
        ))
    }

    /// Every match of `needle` in the document's text blocks, in order.
    /// `whole_word` keeps the matches that the word rules read as one word (the
    /// word under a caret, not the same letters inside a longer word).
    fn occurrence_matches(&self, needle: &str, whole_word: bool) -> Vec<Selection> {
        let mut out = vec![];
        for u in self.units() {
            if !u.text || u.id == TITLE {
                continue;
            }
            let Some(t) = self.text_of(u.id) else {
                continue;
            };
            for (i, _) in t.text.match_indices(needle) {
                let r = i..i + needle.len();
                if whole_word && word_under(&t.text, i, true) != r {
                    continue;
                }
                if self.in_clash_pair_block(u.id)
                    && (self.inline_pair_ranges(u.id).is_empty()
                        || self
                            .inline_pair_ranges(u.id)
                            .iter()
                            .any(|pr| pr.start < r.end && r.start < pr.end))
                {
                    continue;
                }
                out.push(Selection {
                    anchor: Pos::new(u.id, r.start),
                    head: Pos::new(u.id, r.end),
                });
            }
        }
        out
    }

    /// Whether `sel` is exactly a word of its block (so matches are whole words).
    fn is_word_selection(&self, sel: Selection, needle: &str) -> bool {
        let Some(t) = self.text_of(sel.anchor.block) else {
            return false;
        };
        let a = sel.anchor.offset.min(sel.head.offset);
        word_under(&t.text, a, true) == (a..a + needle.len())
    }

    fn overlaps_chosen(&self, m: Selection) -> bool {
        self.selections_overlap(self.sel, m)
            || self.extras.iter().any(|s| self.selections_overlap(*s, m))
    }

    /// The first free occurrence after `after`, wrapping to the start.
    fn next_occurrence(
        &self,
        needle: &str,
        whole_word: bool,
        after: Selection,
        wrap: bool,
    ) -> Option<Selection> {
        let us = self.units();
        let after_key = self.selection_order(after, &us);
        let matches = self.occurrence_matches(needle, whole_word);
        if let Some(m) = matches
            .iter()
            .copied()
            .find(|m| self.selection_order(*m, &us) > after_key && !self.overlaps_chosen(*m))
        {
            return Some(m);
        }
        wrap.then(|| {
            matches
                .into_iter()
                .find(|m| !self.overlaps_chosen(*m) && !self.selections_overlap(*m, after))
        })
        .flatten()
    }

    fn push_selection_history(&mut self) {
        self.expansions.clear();
        if self.selection_history.len() >= 64 {
            self.selection_history.remove(0);
        }
        self.selection_history.push(self.selections());
    }

    /// ⌘D: select the word under the caret the first time, then add the next
    /// occurrence of the selection.
    pub fn select_next_occurrence(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let Some((needle, word, collapsed)) = self.occurrence_query() else {
            return false;
        };
        if collapsed {
            self.push_selection_history();
            self.select_word_over_carets(word);
            return true;
        }
        let whole_word = self.is_word_selection(word, &needle);
        let Some(next) = self.next_occurrence(&needle, whole_word, self.sel, true) else {
            return false;
        };
        self.push_selection_history();
        self.extras.push(next);
        self.sort_extras();
        true
    }

    /// The caret becomes its word; the carets now inside it are part of that
    /// selection. Two selections over the same text would be edited twice.
    fn select_word_over_carets(&mut self, word: Selection) {
        self.sel = word;
        let mut extras = std::mem::take(&mut self.extras);
        extras.retain(|s| !self.selections_overlap(word, *s));
        self.extras = extras;
    }

    /// ⌘⇧L: select every occurrence of the selection (or of the caret's word).
    pub fn select_all_occurrences(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let Some((needle, word, collapsed)) = self.occurrence_query() else {
            return false;
        };
        let whole_word = self.is_word_selection(word, &needle);
        let mut chosen = vec![word];
        for m in self.occurrence_matches(&needle, whole_word) {
            if chosen.iter().any(|s| self.selections_overlap(*s, m)) {
                continue;
            }
            chosen.push(m);
        }
        if chosen.len() == 1 && !collapsed && word == self.sel {
            return false;
        }
        self.push_selection_history();
        self.sel = chosen[0];
        self.extras = chosen[1..].to_vec();
        self.sort_extras();
        true
    }

    /// ⌘K ⌘D: skip the next occurrence, then add the one after it.
    pub fn skip_occurrence(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let Some((needle, word, collapsed)) = self.occurrence_query() else {
            return false;
        };
        let whole_word = self.is_word_selection(word, &needle);
        let skip = if collapsed {
            self.next_occurrence(&needle, whole_word, word, true)
        } else {
            self.next_occurrence(&needle, whole_word, self.sel, true)
        };
        let Some(skip) = skip else {
            return false;
        };
        let Some(next) = self.next_occurrence(&needle, whole_word, skip, true) else {
            return false;
        };
        self.push_selection_history();
        if collapsed {
            self.select_word_over_carets(word);
        }
        self.extras.push(next);
        self.sort_extras();
        true
    }

    /// ⌘U: undo the last occurrence selection (not a document edit).
    pub fn undo_last_selection(&mut self) -> bool {
        let Some(set) = self.selection_history.pop() else {
            return false;
        };
        self.sel = set.primary;
        self.extras = set.others;
        self.sort_extras();
        true
    }

    /// ⌃⇧→ in code mode: grow the selection one step, word → line →
    /// paragraph (whole block text) → whole blocks → the enclosing block.
    /// Selection only, no undo step; ⌃⇧← walks the same steps back.
    pub fn expand_selection(&mut self) -> bool {
        if self.cell_sel.is_some() {
            return false;
        }
        self.extras.clear();
        self.selection_history.clear();
        let head_block = self.block_sel.map_or(self.sel.head.block, |bs| bs.head);
        if self.is_in_table(head_block) {
            return false;
        }
        let Some(next) = self.expanded_selection() else {
            return false;
        };
        if next.0 == self.sel && next.1 == self.block_sel {
            return false;
        }
        if self.expansions.len() >= 32 {
            self.expansions.remove(0);
        }
        self.expansions.push((self.sel, self.block_sel));
        self.sel = next.0;
        self.block_sel = next.1;
        self.cell_sel = None;
        true
    }

    /// The next ⌃⇧→ step, if there is one.
    fn expanded_selection(&self) -> Option<(Selection, Option<BlockSel>)> {
        if self.block_sel.is_some() {
            let ids = self.block_sel_ids();
            let (&first, &last) = (ids.first()?, ids.last()?);
            let (fp, lp) = (self.path(first)?, self.path(last)?);
            if parent_path(&fp) != parent_path(&lp) {
                return None;
            }
            let pp = parent_path(&fp)?;
            let parent = block_at(&self.doc.blocks, pp)?;
            return Some((
                self.sel,
                Some(BlockSel {
                    anchor: parent.id,
                    head: parent.id,
                }),
            ));
        }
        let sel = self.sel;
        let id = sel.head.block;
        if id == TITLE {
            let len = self.doc.title.len();
            let (s, e) = self.ordered();
            if sel.is_collapsed() {
                let r = word_at(&self.doc.title.text, sel.head.offset);
                if r.is_empty() {
                    return None;
                }
                return Some((
                    Selection {
                        anchor: Pos::new(TITLE, r.start),
                        head: Pos::new(TITLE, r.end),
                    },
                    None,
                ));
            }
            return (s.offset > 0 || e.offset < len).then_some((
                Selection {
                    anchor: Pos::new(TITLE, 0),
                    head: Pos::new(TITLE, len),
                },
                None,
            ));
        }
        let block = BlockSel {
            anchor: id,
            head: id,
        };
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return Some((sel, Some(block)));
        };
        let (s, e) = self.ordered();
        if sel.is_collapsed() {
            let r = word_at(&text, sel.head.offset);
            if r.is_empty() {
                return Some((sel, Some(block)));
            }
            return Some((
                Selection {
                    anchor: Pos::new(id, r.start),
                    head: Pos::new(id, r.end),
                },
                None,
            ));
        }
        if s.block != e.block {
            if s.block == TITLE {
                return None;
            }
            return Some((
                sel,
                Some(BlockSel {
                    anchor: s.block,
                    head: e.block,
                }),
            ));
        }
        let (first, _, _) = line_at(&text, s.offset);
        let (mut last, _, _) = line_at(&text, e.offset);
        // A selection that stops at the start of a line does not include it.
        if last > first && text.as_bytes().get(e.offset.saturating_sub(1)) == Some(&b'\n') {
            last -= 1;
        }
        let (line_start, _) = nth_line(&text, first);
        let (_, line_end) = nth_line(&text, last);
        if s.offset > line_start || e.offset < line_end {
            return Some((
                Selection {
                    anchor: Pos::new(id, line_start),
                    head: Pos::new(id, line_end),
                },
                None,
            ));
        }
        if line_start > 0 || line_end < text.len() {
            return Some((
                Selection {
                    anchor: Pos::new(id, 0),
                    head: Pos::new(id, text.len()),
                },
                None,
            ));
        }
        Some((sel, Some(block)))
    }

    /// ⌃⇧← in code mode: walk the selection back through ⌃⇧→'s steps.
    pub fn shrink_selection(&mut self) -> bool {
        if !self.extras.is_empty() {
            self.extras.clear();
            return false;
        }
        let Some((sel, block)) = self.expansions.pop() else {
            return false;
        };
        self.sel = sel;
        self.block_sel = block;
        self.cell_sel = None;
        true
    }

    /// Atomic blocks fully covered by the selection (rendered as selected).
    pub fn atomic_selected(&self, id: BlockId, units: &[Unit]) -> bool {
        let (s, e) = self.ordered_in(units);
        if s.block == id && e.block == id {
            return true;
        }
        let (Some(si), Some(ei), Some(i)) = (
            self.unit_index(units, s.block),
            self.unit_index(units, e.block),
            self.unit_index(units, id),
        ) else {
            return false;
        };
        si != ei && i >= si && i <= ei
    }

    /// Whether a click at `pos` lands inside what is already selected.
    ///
    /// A right-click inside the selection keeps it; anywhere else it has to
    /// replace it (browsers get this wrong and Copy then acts on something
    /// the user can no longer see selected).
    pub fn selection_holds(&self, pos: Pos) -> bool {
        if self.block_sel.is_some() {
            return self.block_sel_ids().contains(&pos.block);
        }
        if self.sel.is_collapsed() {
            return false;
        }
        let us = self.units();
        self.range_in(pos.block, &us)
            .is_some_and(|r| pos.offset >= r.start && pos.offset <= r.end)
    }

    pub fn selected_text(&self) -> String {
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        let index = block_index(&self.doc);
        let mut out = String::new();
        for u in us[si..=ei.max(si)].iter().filter(|u| u.text) {
            let Some(t) = (if u.id == TITLE {
                Some(&self.doc.title)
            } else {
                index.get(&u.id).map(|b| &b.text)
            }) else {
                continue;
            };
            let a = if u.id == s.block { s.offset } else { 0 };
            let b = if u.id == e.block { e.offset } else { t.len() };
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&self.read_words(&t.slice(a.min(b)..b)));
        }
        if self.clash_maybe.get() {
            strip_clash_tokens(&out)
        } else {
            out
        }
    }

    /// `t` as the clipboard's plain text holds it: what each chip shows and each link's words
    /// (a formula as its LaTeX source, #69), with no marks.
    fn read_words(&self, t: &RichText) -> String {
        if !t.text.contains('\u{fffc}') {
            return t.text.clone();
        }
        let title = |id: &str| self.title_of.as_ref().and_then(|f| f(id));
        crate::markdown::plain_words(t, crate::markdown::Spelled::Read(&title))
    }

    /// What ⌘C copies: the text for the clipboard and the blocks (for the
    /// DocxXML and HTML beside it); None with nothing selected. The text is
    /// the user's text as written, no Markdown marks (「复制为 Markdown」 is
    /// its own command): whole blocks and cells as the document's plain text,
    /// a selection inside the text as it reads, chips in words either way.
    /// A caret on a picture or other textless block selects it (`atomic_selected`): ⌘C copies
    /// it and ⌘X removes it.
    pub fn caret_on_atomic(&self) -> bool {
        self.cell_sel.is_none()
            && !self.in_block_mode()
            && self.sel.is_collapsed()
            && self.sel.head.block != TITLE
            && self.text_of(self.sel.head.block).is_none()
    }

    pub fn copied(&self) -> Option<(String, Vec<Block>)> {
        // Several selections copy together, one per line; each keeps its
        // marks in its own paragraph block for an in-app paste.
        if !self.extras.is_empty() && self.block_sel.is_none() && self.cell_sel.is_none() {
            let mut text = String::new();
            let mut blocks = vec![];
            for sel in self.selections().iter() {
                if sel.is_collapsed() {
                    continue;
                }
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&self.selection_text(sel));
                blocks.extend(self.selection_blocks(sel));
            }
            return (!text.is_empty()).then_some((strip_clash_tokens(&text), blocks));
        }
        let cells = self.cell_sel.is_some();
        let blocks = if cells {
            self.selected_cells_content()
        } else {
            self.selected_blocks_content()
        };
        // The text as it reads leaves out folded lines; those the copy takes have to be in
        // it, or a cut drops them for a plain paste.
        let whole = self.in_block_mode() || cells || self.caret_on_atomic();
        let text = if whole || (!self.sel.is_collapsed() && self.takes_folded(&blocks)) {
            Document {
                blocks: blocks.clone(),
                ..Default::default()
            }
            .text_with(&|t| self.read_words(t))
        } else if self.sel.is_collapsed() {
            return None;
        } else {
            self.selected_text()
        };
        Some((strip_clash_tokens(&text), blocks))
    }

    /// What Copy all copies: the whole note exactly as ⌘C copies it with
    /// everything selected (the ⌘A whole-document block selection, whose
    /// plain text is the document's blocks plainly read). The title field
    /// is never read: a title held outside the blocks (a docxml `<title>`)
    /// stays out, exactly as in that copy, while a title that is also a
    /// block (a Markdown note's `# Title` line) rides along in both.
    /// `None` when the note has no blocks, or only blank ones (a title over an
    /// empty body: writing an empty clipboard item would clobber whatever was
    /// copied before, and ⌘A+⌘C copies nothing there either). The selection is
    /// not read or changed.
    pub fn copied_all(&self) -> Option<(String, Vec<Block>)> {
        if self.doc.blocks.is_empty() {
            return None;
        }
        fn blank(b: &Block) -> bool {
            matches!(
                b.kind,
                BlockKind::Text
                    | BlockKind::Heading { .. }
                    | BlockKind::Bullet
                    | BlockKind::Ordered { .. }
                    | BlockKind::Todo { .. }
                    | BlockKind::Quote
            ) && b.text.is_empty()
                && b.children.iter().all(blank)
        }
        // No clone for the text: it walks blocks only (the title is never
        // in it), so the document itself reads directly; the one clone returned is
        // the payload's.
        let text = strip_clash_tokens(&self.doc.text_with(&|t| self.read_words(t)));
        if text.trim().is_empty() && self.doc.blocks.iter().all(blank) {
            return None;
        }
        Some((text, self.doc.blocks.clone()))
    }

    /// The plain text of one selection (blocks joined with `\n`).
    fn selection_text(&self, sel: Selection) -> String {
        let us = self.units();
        let (s, e) = self.ordered_points(sel.anchor, sel.head, &us);
        if s.block == e.block {
            return self
                .text_of(s.block)
                .map(|t| self.read_words(&t.slice(s.offset..e.offset)))
                .unwrap_or_default();
        }
        let (Some(si), Some(ei)) = (self.unit_index(&us, s.block), self.unit_index(&us, e.block))
        else {
            return String::new();
        };
        let mut out = String::new();
        let mut wrote = false;
        for (i, u) in us[si..=ei].iter().enumerate() {
            if !u.text {
                continue;
            }
            let Some(t) = self.text_of(u.id) else {
                continue;
            };
            let a = if i == 0 { s.offset } else { 0 };
            let b = if si + i == ei { e.offset } else { t.len() };
            if wrote {
                out.push('\n');
            }
            out.push_str(&self.read_words(&t.slice(a.min(t.len())..b.min(t.len()))));
            wrote = true;
        }
        out
    }

    /// Whether a copy of the selection took lines a fold keeps out of sight.
    fn takes_folded(&self, blocks: &[Block]) -> bool {
        let lines: HashSet<BlockId> =
            hidden_lines(&self.doc.blocks, &unit_positions(&self.units()))
                .into_iter()
                .map(|(_, line)| line)
                .collect();
        blocks.iter().any(|b| holds_any(b, &lines))
    }

    /// One text block per block the selection touches, marks included.
    fn selection_blocks(&self, sel: Selection) -> Vec<Block> {
        let us = self.units();
        let (s, e) = self.ordered_points(sel.anchor, sel.head, &us);
        if s.block == e.block {
            return self
                .text_of(s.block)
                .map(|t| vec![Block::new(BlockKind::Text, t.slice(s.offset..e.offset))])
                .unwrap_or_default();
        }
        let (Some(si), Some(ei)) = (self.unit_index(&us, s.block), self.unit_index(&us, e.block))
        else {
            return vec![];
        };
        let mut out = vec![];
        for (i, u) in us[si..=ei].iter().enumerate() {
            if !u.text {
                continue;
            }
            let Some(t) = self.text_of(u.id) else {
                continue;
            };
            let a = if i == 0 { s.offset } else { 0 };
            let b = if si + i == ei { e.offset } else { t.len() };
            out.push(Block::new(
                BlockKind::Text,
                t.slice(a.min(t.len())..b.min(t.len())),
            ));
        }
        out
    }

    // ---- undo

    /// Record a snapshot before mutating. Consecutive typing in the same block
    /// coalesces into one undo step while each keystroke follows the previous
    /// one within 700 ms (the window slides).
    pub fn checkpoint(&mut self, kind: EditKind) {
        self.generation += 1;
        let now = Instant::now();
        let block = self.sel.head.block;
        let coalesce = matches!(
            self.last_edit,
            Some((k, t, b)) if k == kind && kind != EditKind::Other && b == block
                && (kind == EditKind::Equation || now.duration_since(t) < Duration::from_millis(700))
        );
        // A step whose state is the one already on top would undo to the same
        // document: a caller that checkpoints and then calls an edit that
        // checkpoints again (a link's text, Vim `~`) opens one step, not two
        // (A03-15, C07-03).
        if !coalesce
            && self.group.0 != Some(true)
            && !self.undo.back().is_some_and(|s| s.doc == self.doc)
        {
            self.push_undo(Snapshot::new(
                self.doc.clone(),
                self.sel,
                self.extras.clone(),
            ));
        }
        if self.group.0.is_some() {
            self.group.0 = Some(true);
        }
        // The step keeps the other carets for Undo; the edit itself ends them. One that types or
        // deletes at every caret read them first and puts them back where they land.
        self.clear_extras();
        self.last_edit = Some((kind, now, block));
        self.redo.clear();
        self.dirty = true;
    }

    /// Put `doc` back outside the edit history (阅读模式 refusing an edit).
    pub fn restore(&mut self, doc: Document) {
        self.generation += 1;
        self.doc = doc;
        self.extras.clear();
        self.selection_history.clear();
        self.expansions.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.last_edit = None;
        if self.group.0.is_some() {
            self.group.0 = Some(false);
        }
        self.dirty = false;
        self.fix_selection();
        self.rearm_clash_tokens();
    }

    /// Points every image whose source is `from` at `to`, in the document and
    /// across the undo / redo history, outside the edit history: a pasted web
    /// image becoming its downloaded copy (#220) is the same picture, so an
    /// undo must not bring the expiring link back. Whether the document changed.
    pub fn relink_image(&mut self, from: &str, to: &str) -> bool {
        fn walk(blocks: &mut [Block], from: &str, to: &str) -> bool {
            let mut hit = false;
            for b in blocks {
                hit |= walk(&mut b.children, from, to);
                match &mut b.kind {
                    BlockKind::Image { src, .. } if src == from => {
                        *src = to.to_string();
                        hit = true;
                    }
                    BlockKind::Table(t) => {
                        for cell in t.rows.iter_mut().flatten() {
                            hit |= walk(&mut cell.blocks, from, to);
                        }
                    }
                    _ => {}
                }
            }
            hit
        }
        let has = |doc: &Document| {
            let mut n = false;
            doc.for_each_block(|b| {
                n |= matches!(&b.kind, BlockKind::Image { src, .. } if src == from)
            });
            n
        };
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if has(&s.doc) {
                walk(&mut std::sync::Arc::make_mut(s).doc.blocks, from, to);
            }
        }
        let hit = walk(&mut self.doc.blocks, from, to);
        if hit {
            self.generation += 1;
        }
        hit
    }

    /// Links to files a move rewrote on disk (`Store::follow_moved_links`:
    /// `to` gives the new URL of one that changed), in the document and across
    /// the undo / redo history, outside the edit history, so neither writes the
    /// old path back. Whether the document changed.
    pub fn relink_files(&mut self, to: &dyn Fn(&str) -> Option<String>) -> bool {
        let has = |doc: &Document| doc.links().iter().any(|l| to(l).is_some());
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if has(&s.doc) {
                std::sync::Arc::make_mut(s).doc.map_links(&mut |l| to(l));
            }
        }
        let hit = self.doc.map_links(&mut |l| to(l));
        if hit {
            self.generation += 1;
        }
        hit
    }

    /// Links a move rewrote on disk (`Store::follow_relinks`: links to files, `[[…]]` links and
    /// embeds), in the document and across the undo / redo history, outside the edit history, so
    /// neither writes the old link back. What was typed stays. Whether the document changed.
    pub fn relink(&mut self, relinks: &crate::store::Relinks) -> bool {
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if relinks.touches(&s.doc) {
                relinks.apply(&mut std::sync::Arc::make_mut(s).doc);
            }
        }
        let hit = relinks.apply(&mut self.doc);
        if hit {
            self.generation += 1;
        }
        hit
    }

    /// Every file source this editor can still bring back: the cover, images,
    /// attachments (inline ones too) of the open document, and
    /// of the undo and redo snapshots behind it. The unused-asset sweep reads
    /// the disk, so without these a picture deleted a moment ago — still one
    /// Undo away — would be taken as unused (#237).
    pub fn asset_refs(&self) -> Vec<String> {
        let mut out = vec![];
        asset_refs_of(&self.doc, &mut out);
        for s in self.undo.iter().chain(self.redo.iter()) {
            asset_refs_of(&s.doc, &mut out);
        }
        out
    }

    /// Moves the undo and redo steps out, leaving none here.
    pub fn take_history(&mut self) -> History {
        self.last_edit = None;
        History {
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
        }
    }

    /// Gives back the steps [`Self::take_history`] moved out of the editor that last had this
    /// note; its document is the note as that one left it.
    pub fn give_history(&mut self, history: History) {
        self.last_edit = None;
        self.undo = history.undo;
        self.redo = history.redo;
    }

    pub fn break_coalescing(&mut self) {
        self.last_edit = None;
    }

    /// Run `f` inside one typing step: its checkpoints join the step instead
    /// of pushing another. When `f` changes nothing the typing coalescing
    /// state is kept, so the next keystroke still joins the same undo step.
    pub fn with_typing_group(&mut self, f: impl FnOnce(&mut Core) -> bool) -> bool {
        let saved_last = self.last_edit;
        let saved_group = self.group.0;
        self.begin_group();
        let changed = f(self);
        if changed {
            self.end_group();
        } else {
            self.group.0 = saved_group;
            self.last_edit = saved_last;
        }
        changed
    }

    /// Opens an edit group (see `EditGroup`): the edits until `end_group` undo as one step.
    /// Nothing when one is open already.
    pub fn begin_group(&mut self) {
        if self.group.0.is_none() {
            self.group.0 = Some(false);
            self.last_edit = None;
        }
    }

    /// Closes the edit group; the next edit starts a step of its own.
    pub fn end_group(&mut self) {
        self.group.0 = None;
        self.last_edit = None;
    }

    /// How many undo steps the history holds (the fuzzer's one-undo check).
    #[cfg(test)]
    pub(crate) fn undo_len(&self) -> usize {
        self.undo.len()
    }

    fn push_undo(&mut self, s: Snapshot) {
        self.undo.push_back(std::sync::Arc::new(s));
        let mut total: usize = self.undo.iter().map(|s| s.bytes).sum();
        while self.undo.len() > UNDO_STEPS
            || (total > UNDO_BYTES && self.undo.len() > UNDO_MIN_STEPS)
        {
            let Some(old) = self.undo.pop_front() else {
                break;
            };
            total -= old.bytes;
        }
    }

    pub fn receive_file_title(&mut self, title: &str) {
        if self.doc.title.text == title {
            return;
        }
        retitle(&mut self.doc, &mut self.sel, title);
        let mut history = self.take_history();
        history.receive_file_title(title);
        self.give_history(history);
        self.generation += 1;
    }

    /// Re-arms clash token tracking after the document was swapped whole
    /// (undo/redo/restore/replace): the flag and the pair cache must
    /// describe the new document, or a restored pair reads as editable
    /// text (round-3 review R3-H1).
    fn rearm_clash_tokens(&mut self) {
        self.clash_maybe.set(doc_has_clash_tokens(&self.doc.blocks));
        *self.clash_cache.borrow_mut() = (u64::MAX, Vec::new());
    }

    pub fn undo(&mut self) -> bool {
        self.typed_in_equation = None;
        let Some(s) = self.undo.pop_back() else {
            return false;
        };
        // An open group's step is gone (or redone): what it edits next records its own.
        if self.group.0.is_some() {
            self.group.0 = Some(false);
        }
        self.generation += 1;
        let mut doc = s.doc.clone();
        keep_outside_history(&self.doc, &mut doc);
        self.redo.push(std::sync::Arc::new(Snapshot::new(
            std::mem::replace(&mut self.doc, doc),
            self.sel,
            self.extras.clone(),
        )));
        self.sel = s.sel;
        self.extras = s.extras.clone();
        self.selection_history.clear();
        self.expansions.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.last_edit = None;
        self.dirty = true;
        // The selection was taken with the folds of its time; folds stay outside the history.
        self.leave_folds(&[]);
        self.fix_selection();
        self.rearm_clash_tokens();
        true
    }

    /// Replaces the whole document as one undo step: the current document
    /// is checkpointed first, so one undo returns it. Used by History's
    /// pick save, where the incoming document is the user's own composed
    /// bytes parsed — the writing already happened in `replace_text`.
    pub fn replace_document(&mut self, doc: Document) {
        self.checkpoint(EditKind::Other);
        self.doc = doc;
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        self.last_edit = None;
        self.dirty = false;
        self.fix_selection();
        self.leave_folds(&[]);
        self.rearm_clash_tokens();
        self.break_coalescing();
    }

    /// [`Self::replace_document`] for an earlier version put back: one Undo step.
    ///
    /// A note's properties live in its file, not in the document, so each side of
    /// the step says which the file is to hold. `before` and `after` are the
    /// file's front matter around the restore, as
    /// [`own_front`](crate::store::own_front) gives it.
    pub fn restore_document(&mut self, mut doc: Document, before: String, after: String) {
        if before != after {
            self.doc.front = Some(TypedFront {
                was: after.clone(),
                now: before.clone(),
            });
            doc.front = Some(TypedFront {
                was: before,
                now: after,
            });
        }
        self.replace_document(doc);
    }

    pub fn redo(&mut self) -> bool {
        self.typed_in_equation = None;
        let Some(s) = self.redo.pop() else {
            return false;
        };
        if self.group.0.is_some() {
            self.group.0 = Some(false);
        }
        self.generation += 1;
        let mut doc = s.doc.clone();
        keep_outside_history(&self.doc, &mut doc);
        let back = Snapshot::new(
            std::mem::replace(&mut self.doc, doc),
            self.sel,
            self.extras.clone(),
        );
        self.push_undo(back);
        self.sel = s.sel;
        self.extras = s.extras.clone();
        self.selection_history.clear();
        self.expansions.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.last_edit = None;
        self.dirty = true;
        // The selection was taken with the folds of its time; folds stay outside the history.
        self.leave_folds(&[]);
        self.fix_selection();
        self.rearm_clash_tokens();
        true
    }

    /// Clamp the selection to existing blocks / valid char boundaries.
    pub fn fix_selection(&mut self) {
        let us = self.units();
        let fix = |core: &Core, p: Pos| -> Pos {
            match core.text_of(p.block) {
                Some(t) => {
                    let mut o = p.offset.min(t.len());
                    while !t.text.is_char_boundary(o) {
                        o -= 1;
                    }
                    Pos::new(p.block, o)
                }
                None if us.iter().any(|u| u.id == p.block) => Pos::new(p.block, 0),
                // A picture or other atomic block a fold hides is still there (`reveal_caret` shows it).
                None if core.block(p.block).is_some_and(|b| {
                    !b.kind.is_container() && !matches!(b.kind, BlockKind::Table(_))
                }) =>
                {
                    Pos::new(p.block, 0)
                }
                None => Pos::new(us.get(1).map(|u| u.id).unwrap_or(TITLE), 0),
            }
        };
        self.sel = Selection {
            anchor: fix(self, self.sel.anchor),
            head: fix(self, self.sel.head),
        };
        // A secondary caret an edit left past its block's end, inside a
        // character or in a block that is gone is dropped: the multi-caret
        // edits slice the text at it (C07-09).
        let valid = |core: &Core, p: Pos| {
            core.text_of(p.block)
                .is_some_and(|t| t.text.is_char_boundary(p.offset))
        };
        let extras = std::mem::take(&mut self.extras);
        self.extras = extras
            .into_iter()
            .filter(|s| valid(self, s.anchor) && valid(self, s.head))
            .collect();
        // A text selection stays inside one table cell or outside tables (an undo can bring back
        // one that crossed: its blocks have moved since); then it is the caret where its head is.
        let scope = |id: BlockId| us.iter().find(|u| u.id == id).map(|u| u.scope);
        if self.cell_sel.is_none() && scope(self.sel.anchor.block) != scope(self.sel.head.block) {
            self.sel = Selection::caret(self.sel.head);
        }
    }

    // ---- primitive mutations (no checkpoint)

    fn ensure_non_empty(&mut self) {
        if self.doc.blocks.is_empty() {
            self.doc.blocks.push(Block::text(""));
        }
    }

    /// Remove a block; its children are lifted into its place.
    fn remove_lift(&mut self, id: BlockId) {
        let Some(p) = self.path(id) else { return };
        let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) else {
            return;
        };
        let b = list.remove(i);
        let kids = b.children;
        for (k, c) in kids.into_iter().enumerate() {
            list.insert(i + k, c);
        }
    }

    /// Opens the folded heading `id` if a deletion left its section reaching lines that
    /// were in sight: `before` has what was hidden then.
    fn open_if_it_took_in(&mut self, id: BlockId, before: &[(BlockId, BlockId)]) {
        if !self
            .block(id)
            .is_some_and(|b| b.folded && matches!(b.kind, BlockKind::Heading { .. }))
        {
            return;
        }
        let now = hidden_lines(&self.doc.blocks, &unit_positions(&self.units()));
        if now
            .iter()
            .any(|(_, line)| !before.iter().any(|(_, old)| old == line))
            && let Some(b) = self.block_mut(id)
        {
            b.folded = false;
        }
    }

    /// Whether a selection ending at `e` takes all of that block's text.
    fn takes_to_its_end(&self, e: Pos) -> bool {
        e.offset > 0 && e.offset >= self.len_of(e.block)
    }

    fn remove_subtree(&mut self, id: BlockId) -> Option<Block> {
        let p = self.path(id)?;
        let (list, i) = container_mut(&mut self.doc.blocks, &p)?;
        Some(list.remove(i))
    }

    pub fn insert_after(&mut self, id: BlockId, b: Block) {
        if id == TITLE {
            self.doc.blocks.insert(0, b);
            return;
        }
        let Some(p) = self.path(id) else { return };
        if let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) {
            list.insert(i + 1, b);
        }
    }

    /// `blocks` in order right after `id` (at the top for the title).
    fn insert_all_after(&mut self, id: BlockId, blocks: Vec<Block>) {
        let mut anchor = id;
        for b in blocks {
            let next = b.id;
            self.insert_after(anchor, b);
            anchor = next;
        }
    }

    fn insert_before(&mut self, id: BlockId, b: Block) {
        let Some(p) = self.path(id) else { return };
        if let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) {
            list.insert(i, b);
        }
    }

    /// Drop empty containers left behind after deletions/moves.
    fn normalize(&mut self) {
        fn walk(list: &mut Vec<Block>, in_cell: bool) {
            for b in list.iter_mut() {
                walk(&mut b.children, false);
                if let BlockKind::Table(t) = &mut b.kind {
                    for row in &mut t.rows {
                        for cell in row {
                            walk(&mut cell.blocks, true);
                            if cell.blocks.is_empty() && !cell.is_covered() {
                                cell.blocks.push(Block::text(""));
                            }
                        }
                    }
                }
                if matches!(b.kind, BlockKind::Grid) {
                    drop_empty_columns(&mut b.children);
                }
            }
            list.retain(|b| {
                !(matches!(b.kind, BlockKind::Quote | BlockKind::Callout { .. })
                    && b.children.is_empty())
            });
            // A grid left with one column dissolves into its content.
            let mut i = 0;
            while i < list.len() {
                if matches!(list[i].kind, BlockKind::Grid) && list[i].children.len() <= 1 {
                    let g = list.remove(i);
                    let content: Vec<Block> =
                        g.children.into_iter().flat_map(|c| c.children).collect();
                    let n = content.len();
                    list.splice(i..i, content);
                    i += n;
                } else {
                    i += 1;
                }
            }
            let _ = in_cell;
        }
        walk(&mut self.doc.blocks, false);
        self.ensure_non_empty();
    }

    // ---- clash tokens are atomic (round-1 review H4)
    //
    // The sync clash tokens (`<!-- delu-clash -->` and friends) are hidden
    // in the editor, so an edit that touches one must never orphan or
    // corrupt it: a deletion intersecting a pair dissolves the whole pair
    // (all its tokens go, both versions stay — the Keep-both end state),
    // and the caret never rests strictly inside a token.

    /// Every clash pair's token spans in document order (stack matching, so
    /// nested pairs pair outermost-first like the sync reader).
    fn clash_pairs(&self) -> Vec<Vec<TokSpan>> {
        {
            let cache = self.clash_cache.borrow();
            if cache.0 == self.generation {
                return cache.1.clone();
            }
        }
        let (pairs, any_token) = self.scan_clash_pairs();
        self.clash_maybe.set(any_token);
        *self.clash_cache.borrow_mut() = (self.generation, pairs.clone());
        pairs
    }

    fn scan_clash_pairs(&self) -> (Vec<Vec<TokSpan>>, bool) {
        fn walk(list: &[Block], evs: &mut Vec<(u8, TokSpan)>) {
            for b in list {
                if is_clash_token_block(b) {
                    let kind = match &b.kind {
                        BlockKind::Raw { xml, .. } if xml.trim() == CLASH_TOKENS[1] => 1,
                        BlockKind::Raw { xml, .. } if xml.trim() == CLASH_TOKENS[2] => 2,
                        _ => 0,
                    };
                    evs.push((kind, TokSpan::Block(b.id)));
                } else {
                    if !matches!(b.kind, BlockKind::Code { .. }) {
                        for (range, kind) in inline_token_spans(&b.text.text) {
                            evs.push((kind, TokSpan::Inline(b.id, range)));
                        }
                    }
                    walk(&b.children, evs);
                }
            }
        }
        let mut evs: Vec<(u8, TokSpan)> = Vec::new();
        walk(&self.doc.blocks, &mut evs);
        let any_token = !evs.is_empty();
        let mut pairs: Vec<Vec<TokSpan>> = Vec::new();
        let mut stack: Vec<(Vec<TokSpan>, bool)> = Vec::new();
        for (kind, span) in evs {
            match kind {
                0 => stack.push((vec![span], false)),
                1 => {
                    if let Some(frame) = stack.last_mut().filter(|f| !f.1) {
                        frame.0.push(span);
                        frame.1 = true;
                    }
                }
                _ => {
                    if let Some((mut spans, _)) = stack.pop() {
                        spans.push(span);
                        pairs.push(spans);
                    }
                }
            }
        }
        (pairs, any_token)
    }

    /// Every clash pair as one atomic span (round-2 owner decision),
    /// in document order. Not flag-gated: the scan refreshes the flag, so
    /// a token that arrived by a path which did not set it is still found.
    pub(crate) fn pair_spans(&self) -> Vec<PairSpan> {
        let us = self.units();
        let ix = |id: BlockId| self.unit_index(&us, id);
        let mut out = Vec::new();
        for tokens in self.clash_pairs() {
            let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
                continue;
            };
            let (start, _start_key, lo_ix) = match first {
                TokSpan::Block(id) => (Pos::new(*id, 0), (ix(*id), 0), ix(*id)),
                TokSpan::Inline(id, r) => (Pos::new(*id, r.start), (ix(*id), r.start), ix(*id)),
            };
            let (end, _end_key, hi_ix) = match last {
                TokSpan::Block(id) => (Pos::new(*id, 0), (ix(*id).map(|i| i + 1), 0), ix(*id)),
                TokSpan::Inline(id, r) => (Pos::new(*id, r.end), (ix(*id), r.end), ix(*id)),
            };
            let (Some(lo_ix), Some(hi_ix)) = (lo_ix, hi_ix) else {
                continue;
            };
            let start_key = (
                lo_ix,
                match first {
                    TokSpan::Block(_) => 0,
                    TokSpan::Inline(_, r) => r.start,
                },
            );
            let end_key = match last {
                TokSpan::Block(_) => (hi_ix + 1, 0),
                TokSpan::Inline(_, r) => (hi_ix, r.end),
            };
            let blocks: Vec<BlockId> = us
                .get(lo_ix..=hi_ix)
                .map(|slice| slice.iter().map(|u| u.id).collect())
                .unwrap_or_default();
            let inline = match (first, last) {
                (TokSpan::Inline(id, r1), TokSpan::Inline(id2, r2)) if id == id2 => {
                    Some((*id, r1.start..r2.end))
                }
                _ => None,
            };
            let before = if lo_ix > 0 {
                Pos::new(us[lo_ix - 1].id, self.len_of(us[lo_ix - 1].id))
            } else {
                start
            };
            let after = if hi_ix + 1 < us.len() {
                Pos::new(us[hi_ix + 1].id, 0)
            } else {
                end
            };
            out.push(PairSpan {
                start,
                end,
                start_key,
                end_key,
                blocks,
                inline,
                before,
                after,
            });
        }
        out
    }

    /// Whether `id` is a member block of any clash pair (atomic check for
    /// move/find/copy guards).
    pub fn in_clash_pair_block(&self, id: BlockId) -> bool {
        self.clash_maybe.get() && self.pair_spans().iter().any(|s| s.blocks.contains(&id))
    }

    /// The inline pair ranges inside block `id` (sentence pairs), if any.
    pub fn inline_pair_ranges(&self, id: BlockId) -> Vec<Range<usize>> {
        if !self.clash_maybe.get() {
            return Vec::new();
        }
        self.pair_spans()
            .iter()
            .filter_map(|s| match &s.inline {
                Some((bid, r)) if *bid == id => Some(r.clone()),
                _ => None,
            })
            .collect()
    }

    /// Expands `s..e` to cover whole every clash pair it partially
    /// overlaps (atomic pairs: a deletion never splits one). `None` when
    /// the range touches no pair or already covers every touched pair.
    fn clash_expand_range(&self, s: Pos, e: Pos) -> Option<(Pos, Pos)> {
        if !self.clash_maybe.get() {
            return None;
        }
        let us = self.units();
        let key = |p: Pos| {
            (
                self.unit_index(&us, p.block).unwrap_or(usize::MAX),
                p.offset,
            )
        };
        let (sk, ek) = (key(s), key(e));
        let (mut ns, mut ne) = (s, e);
        let mut changed = false;
        for span in self.pair_spans() {
            let overlap = span.start_key < ek && sk < span.end_key;
            // A block pair is covered once the range reaches its close
            // token's start (the deletion removes that unit too); the
            // inline pair needs its full range end.
            let cover_end = match &span.inline {
                Some(_) => span.end_key,
                None => (span.end_key.0 - 1, span.end_key.1),
            };
            let covered = sk <= span.start_key && cover_end <= ek;
            if overlap && !covered {
                if key(ns) > span.start_key {
                    ns = span.start;
                }
                if key(ne) < span.end_key {
                    ne = span.end;
                }
                changed = true;
            }
        }
        changed.then_some((ns, ne))
    }

    /// Whether the deletion range `s..e` touches any clash pair at all.
    fn range_touches_pair(&self, s: Pos, e: Pos) -> bool {
        if !self.clash_maybe.get() {
            return false;
        }
        let us = self.units();
        let key = |p: Pos| {
            (
                self.unit_index(&us, p.block).unwrap_or(usize::MAX),
                p.offset,
            )
        };
        let (sk, ek) = (key(s), key(e));
        self.pair_spans()
            .iter()
            .any(|span| span.start_key < ek && sk < span.end_key)
    }

    /// `p` moved out of any clash pair it sits inside (to the pair's far
    /// edge in the direction of travel, so arrow keys step over the whole
    /// atomic pair both ways), and out of any orphan token it sits
    /// strictly inside. Skipped entirely when the document has no clash
    /// tokens (the fast-path flag, round-2 review (c)).
    pub fn clash_clamp_pos_dir(&self, p: Pos, forward: bool) -> Pos {
        if !self.clash_maybe.get() || p.block == TITLE {
            return p;
        }
        let us = self.units();
        let pkey = (
            self.unit_index(&us, p.block).unwrap_or(usize::MAX),
            p.offset,
        );
        for span in self.pair_spans() {
            if span.contains(pkey) {
                return if forward { span.after } else { span.before };
            }
        }
        let Some(b) = self.block(p.block) else {
            return p;
        };
        if is_clash_token_block(b) {
            if let Some(ix) = self.unit_index(&us, p.block) {
                let next = us[ix + 1..]
                    .iter()
                    .find(|u| u.text)
                    .map(|u| Pos::new(u.id, 0));
                let prev = us[..ix]
                    .iter()
                    .rev()
                    .find(|u| u.text)
                    .map(|u| Pos::new(u.id, self.len_of(u.id)));
                return match (forward, next, prev) {
                    (true, Some(n), _) => n,
                    (true, None, Some(pv)) => pv,
                    (false, _, Some(pv)) => pv,
                    (false, Some(n), None) => n,
                    _ => p,
                };
            }
            return p;
        }
        if matches!(b.kind, BlockKind::Code { .. }) {
            return p;
        }
        for (r, _kind) in inline_token_spans(&b.text.text) {
            if r.start < p.offset && p.offset < r.end {
                return Pos::new(p.block, if forward { r.end } else { r.start });
            }
        }
        p
    }

    fn clash_clamp_pos(&self, p: Pos) -> Pos {
        self.clash_clamp_pos_dir(p, true)
    }

    /// Keeps the caret and selection anchor out of clash pairs and orphan
    /// tokens (a caret at a pair's edge is fine, strictly inside is not).
    /// No-op on the typing hot path when the document has no clash tokens.
    pub fn clamp_caret_out_of_tokens(&mut self) {
        if !self.clash_maybe.get() {
            return;
        }
        self.sel.head = self.clash_clamp_pos(self.sel.head);
        self.sel.anchor = self.clash_clamp_pos(self.sel.anchor);
    }

    /// Expands a single-block range so it covers whole inline clash pairs
    /// it intersects (multi-caret deletions never split a pair).
    fn expand_over_inline_tokens(&self, id: BlockId, range: Range<usize>) -> Range<usize> {
        if !self.clash_maybe.get() {
            return range;
        }
        let mut range = range;
        for pr in self.inline_pair_ranges(id) {
            if pr.start < range.end && range.start < pr.end {
                range.start = range.start.min(pr.start);
                range.end = range.end.max(pr.end);
            }
        }
        range
    }

    /// Neutralises clash tokens that an insertion assembled across its own
    /// boundaries (typed char by char): token spans overlapping the inserted
    /// range that were not already there (shifted) are broken open.
    /// Returns the caret delta in bytes.
    fn neutralise_new_tokens(
        &mut self,
        id: BlockId,
        inserted: Range<usize>,
        pre_spans: &[Range<usize>],
    ) -> isize {
        if self.is_code(id) {
            return 0;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return 0;
        };
        let shift = inserted.end - inserted.start;
        let pre_shifted: Vec<Range<usize>> = pre_spans
            .iter()
            .map(|r| {
                if r.start >= inserted.start {
                    (r.start + shift)..(r.end + shift)
                } else {
                    r.clone()
                }
            })
            .collect();
        let mut spans: Vec<Range<usize>> = inline_token_spans(&text)
            .into_iter()
            .map(|(r, _)| r)
            .filter(|r| {
                r.start < inserted.end && inserted.start < r.end && !pre_shifted.contains(r)
            })
            .collect();
        spans.sort_by_key(|r| std::cmp::Reverse(r.start));
        let mut delta = 0isize;
        for r in spans {
            let neutral = neutralise_clash_tokens(text.get(r.clone()).unwrap_or_default());
            delta += neutral.len() as isize - (r.end - r.start) as isize;
            if let Some(t) = self.text_mut(id) {
                t.replace(r, &RichText::plain(&*neutral));
            }
        }
        delta
    }

    /// Delete the current selection (if any). Returns the collapsed caret.
    /// A range that partially overlaps a clash pair expands to cover the
    /// whole pair first (atomic pairs, round-2 owner decision): the pair
    /// is deleted whole — snapshotted by the caller's checkpoint and
    /// undoable — never split. A range already covering a pair whole
    /// deletes it through the normal path.
    fn delete_selection_inner(&mut self) -> Pos {
        let (s, e) = self.ordered();
        if s == e {
            return s;
        }
        if let Some((s2, e2)) = self.clash_expand_range(s, e) {
            self.sel = Selection {
                anchor: s2,
                head: e2,
            };
            return self.delete_selection_inner();
        }
        if s.block == e.block {
            if let Some(t) = self.text_mut(s.block) {
                t.replace(s.offset..e.offset, &RichText::default());
            } else {
                // Atomic block selected on its own.
                return self.delete_atomic(s.block);
            }
            self.sel = Selection::caret(s);
            return s;
        }
        let us = self.units();
        // Both ends must be visible units; one hidden or gone leaves the
        // document as it is rather than slicing a reversed range (C07-11).
        let (Some(si), Some(ei)) = (self.unit_index(&us, s.block), self.unit_index(&us, e.block))
        else {
            self.sel = Selection::caret(s);
            return s;
        };
        let (Some(&start_unit), Some(&end_unit)) = (us.get(si), us.get(ei)) else {
            self.sel = Selection::caret(s);
            return s;
        };
        // Tail of the end block survives and joins the start block.
        let tail = if end_unit.text {
            self.text_of(e.block)
                .map(|t| t.slice(e.offset..t.len()))
                .unwrap_or_default()
        } else {
            RichText::default()
        };
        let middle: Vec<BlockId> = us
            .get(si + 1..ei)
            .unwrap_or_default()
            .iter()
            .map(|u| u.id)
            .collect();
        // What a fold hides goes when the selection takes its title whole, and stays where
        // it is when the selection only starts or ends in that title.
        let seen = unit_positions(&us);
        let lines = hidden_lines(&self.doc.blocks, &seen);
        let (mut keeps_s, mut keeps_e) = (false, false);
        let mut gone = Vec::new();
        for &(title, line) in &lines {
            if !seen.get(&title).is_some_and(|i| (si..=ei).contains(i)) {
                continue;
            }
            if title == s.block && s.offset > 0 {
                keeps_s = true;
            } else if title == e.block && !self.takes_to_its_end(e) {
                keeps_e = true;
            } else {
                gone.push((title, line));
            }
        }
        for (title, line) in gone {
            self.remove_subtree(line);
            if let Some(b) = self.block_mut(title).filter(|b| !b.kind.is_container()) {
                b.folded = false;
            }
        }
        if start_unit.text {
            // A title that keeps its hidden lines stays a line of its own, and so does a rest
            // the start block cannot take whole.
            let keeps_e = keeps_e || !self.joins_whole(s.block, e, &tail);
            let tail = if keeps_e {
                if let Some(t) = self.text_mut(e.block) {
                    t.replace(0..e.offset, &RichText::default());
                }
                RichText::default()
            } else if s.block == TITLE {
                // The title is one plain line (C07-08).
                title_text(&tail)
            } else if self.is_code(s.block) {
                // At most an inline-code mark is left to drop, which code says already.
                RichText::plain(tail.text)
            } else {
                tail
            };
            if let Some(t) = self.text_mut(s.block) {
                let len = t.len();
                t.replace(s.offset..len, &tail);
            }
            for id in middle.iter().rev() {
                self.remove_lift(*id);
            }
            if keeps_s && !keeps_e && e.block != TITLE {
                // Never into the fold: the end block's children stay where they are.
                self.remove_lift(e.block);
            } else if !keeps_e && e.block != TITLE {
                // Children of the end block move under the start block when
                // it can hold them; otherwise they follow it.
                let kids = self
                    .block_mut(e.block)
                    .map(|b| std::mem::take(&mut b.children))
                    .unwrap_or_default();
                self.remove_lift(e.block);
                match self.block_mut(s.block) {
                    Some(b) if b.kind.nests() => {
                        let mut kids = kids;
                        kids.append(&mut b.children);
                        b.children = kids;
                    }
                    _ => self.insert_all_after(s.block, kids),
                }
            }
            self.normalize();
            self.open_if_it_took_in(s.block, &lines);
            self.sel = Selection::caret(s);
            s
        } else {
            // Selection starts on an atomic block: remove everything up to the end.
            for id in middle.iter().rev() {
                self.remove_lift(*id);
            }
            if end_unit.text {
                if let Some(t) = self.text_mut(e.block) {
                    t.replace(0..e.offset, &RichText::default());
                }
                self.remove_subtree(s.block);
                self.normalize();
                let p = Pos::new(e.block, 0);
                self.sel = Selection::caret(p);
                p
            } else {
                self.remove_subtree(e.block);
                self.delete_atomic(s.block)
            }
        }
    }

    /// Whether `words`, the text from `from` on, can join block `into` with nothing lost.
    /// Code holds words alone, so any style or object keeps them apart (inline code says
    /// nothing more there). The title is plain text too: a style is let go, but a link, an
    /// object or a comment is content of its own.
    fn joins_whole(&self, into: BlockId, from: Pos, words: &RichText) -> bool {
        if self.is_code(into) {
            words.runs.iter().all(|r| {
                Marks {
                    code: false,
                    ..r.marks.clone()
                } == Marks::default()
            })
        } else if into == TITLE {
            words
                .runs
                .iter()
                .all(|r| r.marks.link.is_none() && r.marks.inline.is_none())
                && !self
                    .anchored
                    .iter()
                    .any(|&(block, end)| block == from.block && end > from.offset)
        } else {
            true
        }
    }

    /// Delete a run that spans blocks without joining the end block's tail to
    /// the start block. A drag moves characters, not the paragraph break
    /// between two source blocks (QA 69 X5).
    fn delete_selection_keep_break(&mut self, s: Pos, e: Pos) -> Pos {
        let us = self.units();
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        // A missing end gives an empty middle, not a reversed slice (C07-11).
        let middle: Vec<BlockId> = us
            .get(si + 1..ei)
            .unwrap_or_default()
            .iter()
            .map(|u| u.id)
            .collect();
        let start = if let Some(t) = self.text_mut(s.block) {
            let at = s.offset.min(t.len());
            t.replace(at..t.len(), &RichText::default());
            at
        } else {
            s.offset
        };
        if let Some(t) = self.text_mut(e.block) {
            let end = e.offset.min(t.len());
            t.replace(0..end, &RichText::default());
        }
        for id in middle.iter().rev() {
            self.remove_lift(*id);
        }
        self.normalize();
        let start = Pos::new(s.block, start);
        self.sel = Selection::caret(start);
        start
    }

    /// Remove an atomic block, putting the caret on a neighbor (or a fresh paragraph).
    fn delete_atomic(&mut self, id: BlockId) -> Pos {
        let us = self.units();
        let i = self.unit_index(&us, id).unwrap_or(0);
        let p = self.path(id);
        let Some(p) = p else { return self.sel.head };
        let in_scope = us[i].scope;
        let next = us
            .get(i + 1)
            .filter(|u| u.text && u.scope == in_scope)
            .map(|u| u.id);
        let prev = us
            .get(i.wrapping_sub(1))
            .filter(|u| u.text && u.scope == in_scope && u.id != TITLE)
            .map(|u| u.id);
        let Some((list, k)) = container_mut(&mut self.doc.blocks, &p) else {
            return self.sel.head;
        };
        let pos = if let Some(n) = next.or(prev) {
            list.remove(k);
            if Some(n) == next {
                Pos::new(n, 0)
            } else {
                Pos::new(n, self.len_of(n))
            }
        } else {
            let nb = Block::text("");
            let nid = nb.id;
            list[k] = nb;
            Pos::new(nid, 0)
        };
        self.normalize();
        self.sel = Selection::caret(pos);
        pos
    }

    // ---- public editing commands

    pub fn delete_selection(&mut self) {
        if !self.extras.is_empty() {
            if self.multi_edit_ready() {
                self.delete_at_selections();
                return;
            }
            self.extras.clear();
        }
        if !self.sel.is_collapsed() {
            self.checkpoint(EditKind::Other);
            self.delete_selection_inner();
        }
    }

    // ---- move a run

    /// Whether [`Self::move_range`] would accept `source` to `to`.
    /// Layout and paint use it to show an insertion caret only over a real
    /// target, without touching the document.
    pub fn can_move_range(&self, source: (Pos, Pos), to: Pos) -> bool {
        self.plan_move(source, to).is_some()
    }

    /// The validated plan of a move: the ordered source and the destination
    /// mapped through the deletion (the end block's tail joins the start
    /// block). Refusals are the ones [`Self::move_range`] documents.
    fn plan_move(&self, source: (Pos, Pos), to: Pos) -> Option<(Pos, Pos, Pos)> {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return None;
        }
        let us = self.units();
        let (s, e) = self.ordered_points(source.0, source.1, &us);
        if s == e || s.block == TITLE || e.block == TITLE {
            return None;
        }
        let si = self.unit_index(&us, s.block)?;
        let ei = self.unit_index(&us, e.block)?;
        let ti = self.place_index(&us, to)?;
        // A run of paragraphs also goes before or after a block that takes no words.
        let beside = s.block != e.block && !self.takes_words(to.block);
        // Both ends text, and no atomic or table unit anywhere in the run.
        if !us[si].text
            || !us[ei].text
            || us[si].scope.is_some()
            || us[si].scope != us[ei].scope
            || us[si..=ei]
                .iter()
                .any(|u| !u.text || self.is_code(u.id) || self.is_in_table(u.id))
            || [s.block, e.block, to.block]
                .iter()
                .any(|id| self.is_in_table(*id) || *id == TITLE)
            || self.is_code(s.block)
            || self.is_code(e.block)
            || (self.is_code(to.block) && !beside)
        {
            return None;
        }
        // Across blocks, a line out of sight under the run (folded under an item, or
        // under a folded toggle's title) would be copied and stay behind too, and a
        // folded heading without its section hides what it lands before.
        if s.block != e.block {
            let seen = unit_positions(&us);
            let folds = hidden_lines(&self.doc.blocks, &seen)
                .iter()
                .any(|(title, _)| seen.get(title).is_some_and(|i| (si..=ei).contains(i)));
            if folds
                || us[si..=ei].iter().any(|u| {
                    self.block(u.id)
                        .is_some_and(|b| b.folded && matches!(b.kind, BlockKind::Heading { .. }))
                })
            {
                return None;
            }
        }
        if !beside {
            self.text_of(to.block)?;
        }
        let s = Pos::new(s.block, s.offset.min(self.len_of(s.block)));
        let e = Pos::new(e.block, e.offset.min(self.len_of(e.block)));
        let to = if beside {
            Pos::new(to.block, to.offset.min(1))
        } else {
            Pos::new(to.block, to.offset.min(self.len_of(to.block)))
        };
        if self.clash_maybe.get() {
            let (sk, ek, tk) = ((si, s.offset), (ei, e.offset), (ti, to.offset));
            for span in self.pair_spans() {
                let src_overlap = span.start_key < ek && sk < span.end_key;
                let src_covers = sk <= span.start_key && span.end_key <= ek;
                if src_overlap && !src_covers {
                    return None;
                }
                if !src_covers && span.start_key < tk && tk < span.end_key {
                    return None;
                }
            }
        }
        // The destination must lie before the start or after the end. Exactly
        // at an edge is the run's own place, a no-op rather than an edit.
        let before = ti < si || (ti == si && to.offset < s.offset);
        let after = ti > ei || (ti == ei && to.offset > e.offset);
        if !before && !after {
            return None;
        }
        // Nothing but blank space between the place and the run: every word
        // keeps its order, so this is the run's own place too. One such edit is
        // kept: a run inside one paragraph may join the paragraph beside it.
        let (from, till) = if before { (to, s) } else { (e, to) };
        let own_place = if beside {
            // Only the edge of the block that faces the run can be where the run is.
            (before == (to.offset > 0))
                && self.faces(&us, to.block, if before { s } else { e }, ti, before)
        } else {
            (from.block == till.block || s.block != e.block) && self.blank_between(&us, from, till)
        };
        if own_place {
            return None;
        }
        let mapped = if ti == ei && to.offset > e.offset {
            Pos::new(s.block, s.offset + (to.offset - e.offset))
        } else {
            to
        };
        Some((s, e, mapped))
    }

    /// Whether only blank space and paragraph breaks lie from `from` to
    /// `till`, which follows it, among neighbours of one container. A line
    /// break, a picture, a code block or the edge of a quote, a callout, a
    /// column or a nested list is something a run can be moved across.
    fn blank_between(&self, us: &[Unit], from: Pos, till: Pos) -> bool {
        let (Some(i), Some(j)) = (
            self.unit_index(us, from.block),
            self.unit_index(us, till.block),
        ) else {
            return false;
        };
        let Some(home) = self.path(from.block) else {
            return false;
        };
        us.get(i..=j).unwrap_or_default().iter().all(|u| {
            let neighbour = self
                .path(u.id)
                .is_some_and(|p| parent_path(&p) == parent_path(&home));
            let Some(t) = self.text_of(u.id).filter(|_| u.text && neighbour) else {
                return false;
            };
            let a = if u.id == from.block { from.offset } else { 0 };
            let b = if u.id == till.block {
                till.offset
            } else {
                t.len()
            };
            !self.is_code(u.id)
                && t.text
                    .get(a..b)
                    .is_some_and(|gap| gap.chars().all(|c| c.is_whitespace() && c != '\n'))
        })
    }

    /// Whether `id` holds words a run can join: not a code block, a table, a picture or
    /// any other block without a line of its own.
    pub fn takes_words(&self, id: BlockId) -> bool {
        self.text_of(id).is_some() && !self.is_code(id)
    }

    /// Where the place `to` stands among the units. A table is no unit of its own: before
    /// it (offset 0) is its first cell's place, after it its last cell's.
    fn place_index(&self, us: &[Unit], to: Pos) -> Option<usize> {
        self.unit_index(us, to.block).or_else(|| {
            let cell = |u: &Unit| u.scope == Some(to.block);
            if to.offset == 0 {
                us.iter().position(cell)
            } else {
                us.iter().rposition(cell)
            }
        })
    }

    /// Whether the run's end `run` has only blank lines between it and `block`, its
    /// neighbour in one container; `at` is the unit of `block` on the run's side.
    fn faces(&self, us: &[Unit], block: BlockId, run: Pos, at: usize, before: bool) -> bool {
        let parent = |id: BlockId| self.path(id).map(|p| parent_path(&p).map(<[Seg]>::to_vec));
        let next = if before { at + 1 } else { at.wrapping_sub(1) };
        let Some(next) = us.get(next) else {
            return false;
        };
        let (from, till) = if before {
            (Pos::new(next.id, 0), run)
        } else {
            (run, Pos::new(next.id, self.len_of(next.id)))
        };
        parent(block) == parent(run.block) && self.blank_between(us, from, till)
    }

    /// Validate a move and extract what it carries, without touching the
    /// document: the shape [`Self::commit_move_op`] and [`Self::plan_move_frame`]
    /// both execute.
    fn plan_move_op(&self, source: (Pos, Pos), to: Pos) -> Option<MoveOp> {
        let (s, e, mapped) = self.plan_move(source, to)?;
        // This move pastes the run into `to`'s line, so it needs one: only
        // [`Self::plan_inline_move`] puts blocks beside a block without words.
        if !self.takes_words(to.block) {
            return None;
        }
        let source_mid = self.mid_word_at(s.block, s.offset) || self.mid_word_at(e.block, e.offset);
        let dest_mid = self.mid_word_at(to.block, to.offset);
        let source_space = self.char_at(s.block, s.offset) == Some(' ')
            || self.char_before(e.block, e.offset) == Some(' ');
        let source_seam = if source_space {
            Seam::RestoreOne
        } else if source_mid {
            Seam::NoChange
        } else {
            Seam::InsertOne
        };
        let dest_seam = if dest_mid {
            Seam::NoChange
        } else {
            Seam::InsertOne
        };
        let blocks = self.selected_blocks_content_of(Selection { anchor: s, head: e });
        if blocks.is_empty() {
            return None;
        }
        Some(MoveOp {
            s,
            e,
            mapped,
            source_seam,
            dest_seam,
            blocks,
        })
    }

    /// Commit a planned move on this document. No checkpoint: the caller
    /// takes the undo snapshot. The keyboard paths use the same edit as before;
    /// the drag uses [`Self::commit_move_frame`] with its stored frame.
    fn commit_move_op(&mut self, op: MoveOp) -> Option<(Pos, Pos)> {
        let mapped = self.delete_move_op(&op)?;
        self.paste_move_op(op, mapped)
    }

    /// The deletion half of a move: removes the run and normalizes the source
    /// seam. Returns the destination, rebased through that seam. The scratch
    /// preview reads the source-closed text between this and [`Self::paste_move_op`].
    fn delete_move_op(&mut self, op: &MoveOp) -> Option<Pos> {
        let (s, mapped) = (op.s, op.mapped);
        self.sel = Selection {
            anchor: s,
            head: op.e,
        };
        self.delete_selection_inner();
        let mut mapped = mapped;
        // A target is an offset in the closed-up text. One before the source
        // keeps its byte; one after it shifts with what the join added or
        // removed (QA 71 X1, QA 75 N34). None lies among the blanks the join
        // closes up: that is the run's own place.
        let source_shift = self.join_seam(s.block, s.offset, op.source_seam, true);
        if mapped.block == s.block
            && mapped.offset > s.offset
            && let Some(t) = self.text_of(s.block)
        {
            let text = t.text.as_str();
            let len = text.len();
            let shifted = mapped.offset as isize + source_shift;
            let mut off = shifted.clamp(0, len as isize) as usize;
            while off > 0 && !text.is_char_boundary(off) {
                off -= 1;
            }
            while off < len && !text.is_char_boundary(off) {
                off += 1;
            }
            mapped.offset = off;
        }
        Some(mapped)
    }

    /// The paste half: inserts the carried blocks at the rebased destination
    /// and normalizes its two seams. Returns the moved run's selection.
    fn paste_move_op(&mut self, op: MoveOp, mapped: Pos) -> Option<(Pos, Pos)> {
        let MoveOp {
            s,
            dest_seam,
            blocks,
            ..
        } = op;
        if self.block(mapped.block).is_none() {
            // The destination block was removed with the run (a child of a
            // removed middle block); put it at the merged head instead.
            self.sel = Selection::caret(Pos::new(s.block, s.offset));
        } else {
            self.sel = Selection::caret(mapped);
        }
        let (mut start, mut end) = self.paste_blocks_now(blocks)?;
        // The destination joins are decided by the characters actually
        // adjacent to the run after the paste.
        let shift = self.join_seam(start.block, start.offset, dest_seam, false);
        if shift != 0 {
            // A removed or added space moves the run's offsets too: rebasing
            // only an added space cuts the following word (QA 73 X1).
            let text = self
                .text_of(start.block)
                .map(|t| t.text.as_str())
                .unwrap_or("");
            let len = text.len();
            let rebase = |off: usize| {
                let mut off = (off as isize + shift).clamp(0, len as isize) as usize;
                if shift > 0 {
                    while off < len && !text.is_char_boundary(off) {
                        off += 1;
                    }
                } else {
                    while off > 0 && !text.is_char_boundary(off) {
                        off -= 1;
                    }
                }
                off
            };
            start.offset = rebase(start.offset);
            if end.block == start.block && end.offset >= start.offset {
                end.offset = rebase(end.offset);
            }
        }
        // Only spaces taken from before the run's end move it: its own
        // trailing ones. One removed after it leaves the run as it was.
        let own = self.text_of(end.block).map_or(0, |t| {
            let head = t.text.get(..end.offset).unwrap_or_default();
            head.len() - head.trim_end_matches(' ').len()
        });
        if self.join_seam(end.block, end.offset, dest_seam, false) != 0 {
            end.offset = end.offset.saturating_sub(own);
        }
        self.sel = Selection {
            anchor: start,
            head: end,
        };
        // A pasted container or a folded block at an edge is not a caret unit;
        // put the selection on the nearest text unit before returning it.
        self.fix_selection();
        Some((self.sel.anchor, self.sel.head))
    }

    /// Move the text in `source` to `to`, as one undo step.
    ///
    /// The run may stay in one text block or span several. Inside one block it
    /// is inserted inline and its character marks travel with it; across
    /// blocks the selected blocks travel and are inserted at `to` with the
    /// destination's block kind for the head and tail. The document is not
    /// touched before this call. Smart punctuation and Markdown triggers are
    /// not re-run: the run is already the writer's text.
    ///
    /// Refused, with no edit and no undo step: an empty source, a title, code,
    /// a table, an atomic block at either end or in the run, whole-block or
    /// cell selections, a destination inside the source (or exactly at its
    /// edges, a no-op), and a destination in a title, code block, table or
    /// atomic block.
    ///
    /// Returns the moved run's selection, or `None` when the move was refused.
    pub fn move_range(&mut self, source: (Pos, Pos), to: Pos) -> Option<(Pos, Pos)> {
        let op = self.plan_move_op(source, to)?;
        self.sel = Selection {
            anchor: op.s,
            head: op.e,
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.commit_move_op(op)
    }

    /// Run the move's two halves on a copy of the top-level blocks from the
    /// first to the last one it touches. `None`: the move is refused.
    fn work_out_move(&self, source: (Pos, Pos), to: Pos) -> Option<WorkedMove> {
        enum Plan {
            Run(MoveOp),
            Blocks(InlineMove),
        }
        let (s, e) = self.order(source.0, source.1);
        let one_block = s.block == e.block;
        let plan = if one_block {
            Plan::Run(self.plan_move_op(source, to)?)
        } else {
            Plan::Blocks(self.plan_inline_move(source, to)?)
        };
        let affected: HashSet<BlockId> = self.move_affected_ids(source, to).into_iter().collect();
        let top = |id: BlockId| self.path(id)?.first().copied().map(seg_index);
        let ends = [top(s.block)?, top(e.block)?, top(to.block)?];
        let replaced = *ends.iter().min()?..*ends.iter().max()? + 1;
        let mut scratch = Core::new(Document {
            title: RichText::default(),
            blocks: self.doc.blocks.get(replaced.clone())?.to_vec(),
            ..Default::default()
        });
        let mut old = HashSet::default();
        scratch.doc.for_each_block(|b| {
            old.insert(b.id);
        });
        let kept = |scratch: &Core, ids: &[BlockId]| {
            let mut stable: Vec<(BlockId, RichText)> = Vec::new();
            for id in ids {
                if let Some(b) = scratch.block(*id)
                    && !stable.iter().any(|(i, _)| i == id)
                {
                    stable.push((*id, b.text.clone()));
                }
            }
            stable
        };
        let stable = match plan {
            Plan::Run(op) => {
                let mapped = scratch.delete_move_op(&op)?;
                let stable = kept(&scratch, &[s.block, to.block]);
                scratch.paste_move_op(op, mapped)?;
                stable
            }
            Plan::Blocks(mut op) => {
                scratch.inline_delete(&mut op)?;
                let stable = kept(&scratch, &[op.s.block, op.e.block, op.mapped.block]);
                scratch.inline_paste(&op)?;
                stable
            }
        };
        let units = scratch.units();
        let mut blocks = Vec::new();
        let mut carried = Vec::new();
        scratch.doc.for_each_block(|b| {
            if affected.contains(&b.id) || !old.contains(&b.id) {
                blocks.push(b.clone());
            }
        });
        for b in &blocks {
            if let Some(r) = scratch.range_in_selection(scratch.sel, b.id, &units)
                && !r.is_empty()
            {
                carried.push((b.id, r));
            }
        }
        Some(WorkedMove {
            replaced,
            selection: (scratch.sel.anchor, scratch.sel.head),
            replacement: scratch.doc.blocks,
            blocks,
            stable,
            carried,
        })
    }

    /// Put a worked-out move in the note, as one undo step.
    fn put_move(
        &mut self,
        replaced: Range<usize>,
        replacement: &[Block],
        selection: (Pos, Pos),
    ) -> Option<(Pos, Pos)> {
        self.doc.blocks.get(replaced.clone())?;
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.place_move(replaced, replacement, selection)
    }

    /// The edit itself, shared by the drop and by the held picture of it.
    fn place_move(
        &mut self,
        replaced: Range<usize>,
        replacement: &[Block],
        selection: (Pos, Pos),
    ) -> Option<(Pos, Pos)> {
        self.doc.blocks.get(replaced.clone())?;
        self.doc
            .blocks
            .splice(replaced, replacement.iter().cloned());
        self.sel = Selection {
            anchor: selection.0,
            head: selection.1,
        };
        self.fix_selection();
        // Dropped into a folded section, the words open it, as a paste does.
        self.reveal_caret();
        Some((self.sel.anchor, self.sel.head))
    }
}

impl Core {
    /// The blocks a move carries or changes, in document order: the run's own and the
    /// destination. The rows between only shift, so a plan has nothing to say about them
    /// and costs the same however far the run goes.
    fn move_affected_ids(&self, source: (Pos, Pos), to: Pos) -> Vec<BlockId> {
        let us = self.units();
        let (s, e) = self.ordered_points(source.0, source.1, &us);
        let (Some(si), Some(ei)) = (self.unit_index(&us, s.block), self.unit_index(&us, e.block))
        else {
            return Vec::new();
        };
        let run = si.min(ei)..=si.max(ei);
        us.iter()
            .enumerate()
            .filter(|(i, u)| run.contains(i) || u.id == to.block)
            .map(|(_, u)| u.id)
            .collect()
    }

    /// Plan the post-move document without touching this one. The same
    /// worked-out move is the preview and the drop's edit.
    pub fn plan_move_frame(&self, source: (Pos, Pos), to: Pos) -> Option<MoveFrame> {
        let moved = self.work_out_move(source, to)?;
        let (s, e) = self.order(source.0, source.1);
        let old_ids = self.move_affected_ids(source, to);
        let blocks = moved.blocks;
        fn common_prefix(a: &str, b: &str, limit: usize) -> usize {
            let mut at = 0;
            while at < limit && at < a.len() && at < b.len() && a.as_bytes()[at] == b.as_bytes()[at]
            {
                at += 1;
            }
            at
        }
        let source_id = s.block;
        let source_run = (e.block == source_id).then_some(s.offset..e.offset);
        let carried_elsewhere = moved
            .carried
            .iter()
            .find(|(id, _)| *id != source_id)
            .cloned();
        let traces = old_ids
            .iter()
            .map(|id| {
                let old = self.text_of(*id).cloned().unwrap_or_default();
                let stable = moved
                    .stable
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, t)| t.clone())
                    .unwrap_or_default();
                let new = blocks
                    .iter()
                    .find(|b| b.id == *id)
                    .map(|b| b.text.clone())
                    .unwrap_or_default();
                let carried = moved
                    .carried
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, r)| r.clone());
                let insert_at = carried
                    .as_ref()
                    .map(|r| common_prefix(&stable.text, &new.text, r.start))
                    .unwrap_or(0);
                let insert_len = new.text.len() as isize - stable.text.len() as isize;
                let seam = if *id == source_id {
                    stable.text.len() as isize - old.text.len() as isize
                        + source_run.as_ref().map_or(0, |r| r.end - r.start) as isize
                } else {
                    0
                };
                BlockTrace {
                    id: *id,
                    old,
                    stable,
                    new,
                    run: if *id == source_id {
                        source_run.clone()
                    } else {
                        None
                    },
                    carried_new: carried.clone(),
                    seam,
                    insert_at,
                    insert_len,
                    is_source: *id == source_id,
                    is_target: carried.is_some() && *id != source_id,
                    // Carried, and gone from the note once the run was lifted.
                    whole: carried.is_some() && moved.stable.iter().all(|(i, _)| i != id),
                }
            })
            .collect();
        let rehome = source_run
            .zip(carried_elsewhere)
            .map(|(from, (to_block, to))| MarkRehome {
                from_block: source_id,
                from,
                to_block,
                to,
            })
            .into_iter()
            .collect();
        Some(MoveFrame {
            generation: self.generation,
            blocks,
            stable: moved.stable,
            carried: moved.carried,
            selection: moved.selection,
            map: MoveMap {
                blocks: traces,
                rehome,
            },
            replaced: moved.replaced,
            replacement: moved.replacement.into(),
        })
    }

    /// A copy of the note as dropping `frame` leaves it: the same blocks, ids
    /// and open folds, for the picture shown while the run is held. This note
    /// is not touched. `None`: the frame is stale.
    #[must_use]
    pub fn after_move(&self, frame: &MoveFrame) -> Option<Core> {
        if frame.generation != self.generation {
            return None;
        }
        let mut after = Core::new(self.doc.clone());
        after.markdown_file = self.markdown_file;
        after.place_move(frame.replaced.clone(), &frame.replacement, frame.selection)?;
        Some(after)
    }

    /// Commit exactly the stored frame. No second hit test and no recomputed
    /// move: the value the writer saw while held is the value saved.
    ///
    /// A frame planned before the document last changed (typing, Backspace
    /// or undo while the button is held) commits nothing and returns `None`,
    /// so the caller cancels the drag rather than undoing that edit (A02-01).
    pub fn commit_move_frame(&mut self, frame: &MoveFrame) -> Option<(Pos, Pos)> {
        if frame.generation != self.generation {
            return None;
        }
        self.put_move(frame.replaced.clone(), &frame.replacement, frame.selection)
    }
}
/// A validated multi-block move. The preview and the drop both execute it:
/// the source keeps its paragraph break, and the carried blocks are inserted
/// as their own blocks before or after the target paragraph, which is never cut.
struct InlineMove {
    s: Pos,
    e: Pos,
    mapped: Pos,
    /// Before the target paragraph, else after it.
    before: bool,
    source_seam: Seam,
    blocks: Vec<Block>,
}

impl Core {
    fn plan_inline_move(&self, source: (Pos, Pos), to: Pos) -> Option<InlineMove> {
        // What a move refuses, this one refuses too.
        let (s, e, _) = self.plan_move(source, to)?;
        if s.block == e.block {
            return None;
        }
        // Only between blocks: at the start of a paragraph or at its end, or before or
        // after a block that takes no words.
        let to = if self.takes_words(to.block) {
            let to = Pos::new(to.block, to.offset.min(self.len_of(to.block)));
            if to.offset != 0 && to.offset != self.len_of(to.block) {
                return None;
            }
            to
        } else {
            to
        };
        let mapped = if to.block == e.block {
            Pos::new(e.block, to.offset - e.offset)
        } else {
            to
        };
        let mut blocks = self.selected_blocks_content_of(Selection { anchor: s, head: e });
        if blocks.len() < 2 || blocks.iter().any(|b| !b.children.is_empty()) {
            return None;
        }
        // Empty lines do not travel, and a run of nothing else is no move.
        blocks.retain(|b| !b.text.text.is_empty());
        if blocks.is_empty() {
            return None;
        }
        let source_mid = self.mid_word_at(s.block, s.offset) || self.mid_word_at(e.block, e.offset);
        let source_space = self.char_at(s.block, s.offset) == Some(' ')
            || self.char_before(e.block, e.offset) == Some(' ');
        let source_seam = if source_space {
            Seam::RestoreOne
        } else if source_mid {
            Seam::NoChange
        } else {
            Seam::InsertOne
        };
        Some(InlineMove {
            s,
            e,
            mapped,
            before: to.offset == 0,
            source_seam,
            blocks,
        })
    }

    fn inline_delete(&mut self, op: &mut InlineMove) -> Option<()> {
        self.sel = Selection {
            anchor: op.s,
            head: op.e,
        };
        self.delete_selection_keep_break(op.s, op.e);
        // A whole-block source leaves an empty paragraph where the run was;
        // that band is not a paragraph the writer kept.
        for id in [op.s.block, op.e.block] {
            if id == op.mapped.block
                || !self.text_of(id).is_some_and(|t| t.text.is_empty())
                || !self.block(id).is_some_and(|b| b.children.is_empty())
            {
                continue;
            }
            self.remove_lift(id);
        }
        let _ = self.join_seam(op.s.block, op.s.offset, op.source_seam, true);
        let shift = self.join_seam(op.e.block, 0, op.source_seam, true);
        if shift < 0 && op.mapped.block == op.e.block {
            op.mapped.offset = op.mapped.offset.saturating_sub((-shift) as usize);
        }
        Some(())
    }

    fn inline_paste(&mut self, op: &InlineMove) -> Option<()> {
        let target = op.mapped.block;
        self.block(target)?;
        let inserted: Vec<Block> = op
            .blocks
            .iter()
            .map(|b| {
                // A paragraph moved whole has left its place: it arrives as
                // itself, with its id and `^id`. A part of one is a new block.
                if self.block(b.id).is_none() {
                    return b.clone();
                }
                let mut part = Block::new(b.kind.clone(), b.text.clone());
                part.align = b.align;
                part.bg = b.bg.clone();
                part
            })
            .collect();
        let first = inserted.first()?.id;
        let last = inserted.last()?.id;
        if op.before {
            for block in inserted {
                self.insert_before(target, block);
            }
        } else {
            self.insert_all_after(target, inserted);
        }
        self.normalize();
        let anchor = Pos::new(first, 0);
        let head = Pos::new(last, self.len_of(last));
        self.sel = Selection { anchor, head };
        // Dropped into a folded section, the words open it, as a paste does.
        // Before the selection is tidied: that would move it off a hidden block.
        self.reveal_caret();
        self.fix_selection();
        Some(())
    }
}
impl Core {
    fn char_at(&self, id: BlockId, at: usize) -> Option<char> {
        let t = self.text_of(id)?;
        t.text.get(at..)?.chars().next()
    }

    fn char_before(&self, id: BlockId, at: usize) -> Option<char> {
        let t = self.text_of(id)?;
        t.text.get(..at.min(t.text.len()))?.chars().next_back()
    }

    /// Whether `at` sits inside a word: both neighbours are alphanumeric.
    fn mid_word_at(&self, id: BlockId, at: usize) -> bool {
        let Some(t) = self.text_of(id) else {
            return false;
        };
        let at = at.min(t.text.len());
        let before = t.text[..at].chars().next_back();
        let after = t.text[at..].chars().next();
        before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric)
    }

    /// Normalize the seam at `at` in `id`: the neighbours get exactly one
    /// space when words meet (none at a block edge, before closing
    /// punctuation or after opening punctuation), and no doubled
    /// or edge spaces otherwise. Preview and drop both reach this through
    /// [`Self::plan_move_frame`] / [`Self::commit_move_op`], so a run that carried
    /// a space cannot leave a second one behind.
    ///
    /// Beside Chinese or Japanese writing no space is invented and one that was
    /// there stays. `taken` marks the seam a run was taken from: the pair of
    /// spaces around an English word goes with it there.
    fn join_seam(&mut self, id: BlockId, at: usize, seam: Seam, taken: bool) -> isize {
        let Some(t) = self.text_of(id).map(|t| t.text.clone()) else {
            return 0;
        };
        if seam == Seam::NoChange {
            return 0;
        }
        let at = at.min(t.len());
        let left = &t[..at];
        let right = &t[at..];
        let before_spaces = left.len() - left.trim_end_matches(' ').len();
        let after_spaces = right.len() - right.trim_start_matches(' ').len();
        let spaces = before_spaces + after_spaces;
        let want = left[..left.len() - before_spaces]
            .chars()
            .next_back()
            .zip(right[after_spaces..].chars().next())
            .is_some_and(|(b, a)| {
                let (cj_b, cj_a) = (is_cj_writing(b), is_cj_writing(a));
                if !cj_b && !cj_a {
                    return seam_space(b, a);
                }
                let around = before_spaces > 0 && after_spaces > 0;
                spaces > 0
                    && !b.is_whitespace()
                    && !a.is_whitespace()
                    && !(taken && around && cj_b && cj_a)
            });
        if (want && spaces == 1) || (!want && spaces == 0) {
            return 0;
        }
        let start = at - before_spaces;
        let end = at + after_spaces;
        let marks = self.text_of(id).map(|t| t.marks_at(at)).unwrap_or_default();
        let Some(t) = self.text_mut(id) else {
            return 0;
        };
        t.replace(start..end, &RichText::default());
        if want {
            t.insert_plain(start, " ", marks);
        }
        if want {
            1 - spaces as isize
        } else {
            -(spaces as isize)
        }
    }

    /// Move a selection that spans blocks. The carried blocks go between
    /// paragraphs, as their own blocks: before `to`'s paragraph when `to` is its
    /// start, after it when `to` is its end. A place inside a paragraph is
    /// refused, so no paragraph is cut. A `to` in a block that takes no words
    /// (see [`Self::takes_words`]) is before it at offset 0, else after it. Single-block runs use
    /// [`Self::move_range`]. The held preview works out the same move.
    pub fn move_range_inline(&mut self, source: (Pos, Pos), to: Pos) -> Option<(Pos, Pos)> {
        let us = self.units();
        let (s, e) = self.ordered_points(source.0, source.1, &us);
        if s.block == e.block {
            return self.move_range(source, to);
        }
        let moved = self.work_out_move(source, to)?;
        self.put_move(moved.replaced, &moved.replacement, moved.selection)
    }

    /// The keyboard alternative to a drag: move the selected text into the
    /// previous or next text paragraph, keeping it selected. No-op at the
    /// document's ends or when the neighbour is not a text block.
    pub fn move_selection_paragraph(&mut self, down: bool) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        if s == e {
            return false;
        }
        let Some(si) = self.unit_index(&us, s.block) else {
            return false;
        };
        let Some(ei) = self.unit_index(&us, e.block) else {
            return false;
        };
        if self.clash_maybe.get() && us[si..=ei].iter().any(|u| self.in_clash_pair_block(u.id)) {
            return false;
        }
        // Several paragraphs step over an empty line: moving into it is no move.
        let stop =
            |u: &&Unit| u.text && u.id != TITLE && (s.block == e.block || self.len_of(u.id) > 0);
        let target = if down {
            us[ei + 1..]
                .iter()
                .find(stop)
                .map(|u| Pos::new(u.id, self.len_of(u.id)))
        } else {
            us[..si].iter().rev().find(stop).map(|u| Pos::new(u.id, 0))
        };
        let Some(target) = target else {
            return false;
        };
        if self.in_clash_pair_block(target.block) {
            return false;
        }
        self.move_range_inline((s, e), target).is_some()
    }

    // ---- line commands (the code editor shortcut mode)

    /// The lines a line command works on: one text block, the first and last
    /// line indexes, and the block's line count. `None` when the selection
    /// covers several blocks (whole-block commands take those), or when the
    /// caret is on the title, in a table or on an atomic block.
    fn line_span(&self) -> Option<(BlockId, usize, usize, usize)> {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return None;
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        if s.block != e.block {
            return None;
        }
        let id = s.block;
        if id == TITLE || self.is_in_table(id) {
            return None;
        }
        let text = &self.text_of(id)?.text;
        if text.is_empty() {
            return Some((id, 0, 0, 1));
        }
        let first = line_index(text, s.offset);
        let mut last = line_index(text, e.offset);
        // A selection that stops at the start of a line does not touch it.
        if last > first && text.as_bytes().get(e.offset.saturating_sub(1)) == Some(&b'\n') {
            last -= 1;
        }
        Some((id, first, last, line_count(text)))
    }

    /// ⌥↑ / ⌥↓ in code mode: move the selected lines (or the blocks the
    /// selection covers) up or down, as one undo step. The moved text stays
    /// selected. Whole blocks keep their ids and children; lines inside a
    /// block travel as rich-text slices, and at the block's edge they become
    /// lines of the neighbouring text block (raw-text behaviour).
    pub fn move_lines(&mut self, down: bool) -> bool {
        if self.cell_sel.is_some() {
            return false;
        }
        let Some((id, first, last, count)) = self.line_span() else {
            return self.move_selected_blocks(down);
        };
        if first == 0 && last + 1 == count {
            return self.move_selected_blocks(down);
        }
        if self.in_clash_pair_block(id) {
            return false;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        if down {
            if last + 1 < count {
                self.swap_lines_with(id, &text, first, last, true)
            } else {
                self.move_lines_across(id, &text, first, last, true)
            }
        } else if first > 0 {
            self.swap_lines_with(id, &text, first, last, false)
        } else {
            self.move_lines_across(id, &text, first, last, false)
        }
    }

    /// ⇧⌥↑ / ⇧⌥↓ in code mode: duplicate the selected lines below (or above),
    /// as one undo step. A whole block duplicates with fresh ids and keeps its
    /// children; the copy is selected.
    pub fn duplicate_lines(&mut self, down: bool) -> bool {
        if self.cell_sel.is_some() {
            return false;
        }
        let Some((id, first, last, count)) = self.line_span() else {
            return self.duplicate_selected_blocks(down);
        };
        if first == 0 && last + 1 == count {
            return self.duplicate_selected_blocks(down);
        }
        let Some(t) = self.text_of(id).cloned() else {
            return false;
        };
        let text = t.text.clone();
        let group = t.slice(nth_line(&text, first).0..nth_line(&text, last).1);
        let glen = group.len();
        let mut ins = RichText::default();
        let at;
        // Below the last line the break comes first, and the copy starts after it.
        let mut lead = 0;
        if down {
            let (_, group_end) = nth_line(&text, last);
            if group_end < text.len() {
                at = group_end + 1;
                let marks = t.marks_at(group_end);
                ins.append(&group);
                ins.push("\n", marks);
            } else {
                at = text.len();
                let marks = t.marks_at(at.saturating_sub(1));
                ins.push("\n", marks);
                ins.append(&group);
                lead = 1;
            }
        } else {
            at = nth_line(&text, first).0;
            let marks = t.marks_at(at);
            ins.append(&group);
            ins.push("\n", marks);
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(dst) = self.text_mut(id) else {
            return false;
        };
        dst.replace(at..at, &ins);
        self.sel = Selection {
            anchor: Pos::new(id, at + lead),
            head: Pos::new(id, at + lead + glen),
        };
        true
    }

    /// ⌘⇧K in code mode: delete the selected lines (or the blocks the
    /// selection covers), as one undo step.
    pub fn delete_lines(&mut self) -> bool {
        if self.cell_sel.is_some() {
            return false;
        }
        let Some((id, first, last, count)) = self.line_span() else {
            return self.remove_selected_blocks();
        };
        if first == 0 && last + 1 == count {
            return self.remove_selected_blocks();
        }
        if self.in_clash_pair_block(id) {
            return false;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        let (group_start, _) = nth_line(&text, first);
        let (_, group_end) = nth_line(&text, last);
        let (range, caret) = if group_end < text.len() {
            (group_start..group_end + 1, group_start)
        } else {
            // The last line takes the newline before it.
            let start = group_start.saturating_sub(1);
            (start..group_end, start)
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(dst) = self.text_mut(id) else {
            return false;
        };
        dst.replace(range, &RichText::default());
        self.sel = Selection::caret(Pos::new(id, caret));
        true
    }

    /// ⌘↵ / ⌘⇧↵ in code mode: insert an empty line below or above the caret's
    /// line, as one undo step. Inside a block it is a soft break; at the
    /// block's edge it is a block of the same kind, as Enter makes one.
    pub fn insert_line(&mut self, above: bool) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let id = self.sel.head.block;
        if id == TITLE || self.is_in_table(id) {
            return false;
        }
        let Some(block) = self.block(id).cloned() else {
            return false;
        };
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        let (line, line_start, line_end) = line_at(&text, self.sel.head.offset);
        let indent: String = text[line_start..line_end]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if !above {
            if self.is_code(id) {
                // A second line in the same code block, indented like this one.
                let ins = format!("\n{indent}");
                let marks = self
                    .text_of(id)
                    .map(|t| t.marks_at(line_end))
                    .unwrap_or_default();
                let Some(dst) = self.text_mut(id) else {
                    return false;
                };
                dst.insert_plain(line_end, &ins, marks);
                self.sel = Selection::caret(Pos::new(id, line_end + ins.len()));
                return true;
            }
            if line_end < text.len() {
                let at = line_end + 1;
                let marks = self.text_of(id).map(|t| t.marks_at(at)).unwrap_or_default();
                let Some(dst) = self.text_mut(id) else {
                    return false;
                };
                dst.insert_plain(at, "\n", marks);
                self.sel = Selection::caret(Pos::new(id, at));
                return true;
            }
            let kind = match &block.kind {
                BlockKind::Heading { .. } => BlockKind::Text,
                k => k.clone(),
            };
            let mut nb = Block::new(kind, RichText::default());
            nb.align = block.align;
            let nid = nb.id;
            self.insert_after(id, nb);
            self.sel = Selection::caret(Pos::new(nid, 0));
            return true;
        }
        if self.is_code(id) || line > 0 {
            let at = line_start;
            let marks = self.text_of(id).map(|t| t.marks_at(at)).unwrap_or_default();
            let Some(dst) = self.text_mut(id) else {
                return false;
            };
            dst.insert_plain(at, "\n", marks);
            self.sel = Selection::caret(Pos::new(id, at));
            return true;
        }
        let kind = match &block.kind {
            BlockKind::Heading { .. } => BlockKind::Text,
            k => k.clone(),
        };
        let mut nb = Block::new(kind, RichText::default());
        nb.align = block.align;
        let nid = nb.id;
        self.insert_before(id, nb);
        self.sel = Selection::caret(Pos::new(nid, 0));
        true
    }

    /// ⌘L in code mode: select the caret's line; pressed again extend the
    /// selection one line down, into the next text block at the block's end.
    pub fn select_line(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        if s.block != e.block {
            return false;
        }
        let id = s.block;
        if id == TITLE || self.is_in_table(id) {
            return false;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        let (first, first_start, _) = line_at(&text, s.offset);
        let (last, _, last_end) = line_at(&text, e.offset);
        let (group_start, _) = nth_line(&text, first);
        let (_, group_end) = nth_line(&text, last);
        let linewise = self.sel.anchor == Pos::new(id, group_start)
            && self.sel.head == Pos::new(id, group_end);
        if linewise {
            let next = if last + 1 < line_count(&text) {
                Some(Pos::new(id, nth_line(&text, last + 1).1))
            } else {
                let Some(i) = self.unit_index(&us, id) else {
                    return false;
                };
                us.get(i + 1)
                    .filter(|u| {
                        u.text && u.scope == us[i].scope && u.id != TITLE && !self.is_in_table(u.id)
                    })
                    .and_then(|u| {
                        let t = self.text_of(u.id)?;
                        let (_, _, end) = line_at(&t.text, 0);
                        Some(Pos::new(u.id, end))
                    })
            };
            let Some(next) = next else {
                return false;
            };
            if next == self.sel.head {
                return false;
            }
            self.sel.head = next;
            return true;
        }
        if self.sel.anchor == Pos::new(id, first_start) && self.sel.head == Pos::new(id, last_end) {
            return false;
        }
        self.sel = Selection {
            anchor: Pos::new(id, first_start),
            head: Pos::new(id, last_end),
        };
        true
    }

    /// ⌃J in code mode: join the selected lines (the caret's and the next one
    /// when collapsed) into one line, as one undo step. The seam takes a space
    /// only where [`seam_space`] says; the next line's indent is dropped. At a
    /// block's last line the next text block joins in.
    pub fn join_lines(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let Some((id, first, last, count)) = self.line_span() else {
            let us = self.units();
            let (s, _) = self.ordered_in(&us);
            if s.block == TITLE || self.is_in_table(s.block) {
                return false;
            }
            let Some(text) = self.text_of(s.block).map(|t| t.text.clone()) else {
                return false;
            };
            let (line, _, _) = line_at(&text, s.offset);
            return self.join_lines_at(s.block, line);
        };
        if id == TITLE || self.is_code(id) {
            return false;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        let last = last.min(count - 1);
        let joins_block = last + 1 == count && self.can_join_next_block(id);
        if first == last && last + 1 >= count && !joins_block {
            return false;
        }
        let caret = nth_line(&text, first).1;
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        // Last first: the joins below leave the earlier offsets valid.
        for line in (first..=last).rev() {
            if line + 1 < count {
                self.join_line_within(id, line);
            } else if joins_block {
                self.join_line_with_block(id);
            }
        }
        self.sel = Selection::caret(Pos::new(id, caret));
        true
    }

    /// One Ctrl+J: join the line at `line` with the line or block after it.
    fn join_lines_at(&mut self, id: BlockId, line: usize) -> bool {
        if id == TITLE || self.is_code(id) {
            return false;
        }
        let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
            return false;
        };
        let caret = nth_line(&text, line).1;
        let joins_block = line + 1 >= line_count(&text);
        if joins_block && !self.can_join_next_block(id) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if joins_block {
            self.join_line_with_block(id);
        } else {
            self.join_line_within(id, line);
        }
        self.sel = Selection::caret(Pos::new(id, caret));
        true
    }

    /// The next unit is a text block this block's last line may join into.
    fn can_join_next_block(&self, id: BlockId) -> bool {
        let us = self.units();
        let Some(i) = self.unit_index(&us, id) else {
            return false;
        };
        let Some(next) = us.get(i + 1) else {
            return false;
        };
        next.text
            && next.scope == us[i].scope
            && us[i].scope.is_none()
            && next.id != TITLE
            && !self.is_code(id)
            && !self.is_code(next.id)
            && !self.is_in_table(next.id)
            && !self.holds_out_of_fold(next.id)
    }

    /// Join a line of `id` with the next line, dropping the newline and the
    /// next line's indent; a space only where the characters need one.
    fn join_line_within(&mut self, id: BlockId, line: usize) -> bool {
        let Some(t) = self.text_of(id) else {
            return false;
        };
        let text = t.text.clone();
        let (_, line_end) = nth_line(&text, line);
        if line_end >= text.len() {
            return false;
        }
        let rest = &text[line_end + 1..];
        let indent = rest
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        let next = &rest[indent..];
        let space = match (text[..line_end].chars().next_back(), next.chars().next()) {
            (Some(before), Some(after)) => seam_space(before, after),
            _ => false,
        };
        let marks = t.marks_at(line_end);
        let mut ins = RichText::default();
        if space {
            ins.push(" ", marks);
        }
        let Some(dst) = self.text_mut(id) else {
            return false;
        };
        dst.replace(line_end..line_end + 1 + indent, &ins);
        true
    }

    /// Join the last line of `id` with the next text block's first line.
    fn join_line_with_block(&mut self, id: BlockId) -> bool {
        let Some(next) = self.next_text_block(id) else {
            return false;
        };
        let Some(nt) = self.text_of(next).map(|t| t.text.clone()) else {
            return false;
        };
        let first_end = nt.find('\n').unwrap_or(nt.len());
        let indent = nt[..first_end]
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        let Some(line) = self.text_of(next).map(|t| t.slice(indent..first_end)) else {
            return false;
        };
        let Some(cur) = self.text_of(id).cloned() else {
            return false;
        };
        let mut merged = cur;
        append_word_text(&mut merged, &line, Seam::InsertOne);
        let Some(dst) = self.text_mut(id) else {
            return false;
        };
        *dst = merged;
        if first_end < nt.len() {
            let Some(dst) = self.text_mut(next) else {
                return false;
            };
            dst.replace(0..first_end + 1, &RichText::default());
        } else {
            // Its only line: the block goes, its children follow this one.
            let kids = self
                .block_mut(next)
                .map(|b| std::mem::take(&mut b.children))
                .unwrap_or_default();
            self.remove_subtree(next);
            match self.block_mut(id) {
                Some(b) if b.kind.nests() => b.children.extend(kids),
                _ => self.insert_all_after(id, kids),
            }
            self.normalize();
        }
        true
    }

    /// The text block right after `id` that a join may reach, if any.
    fn next_text_block(&self, id: BlockId) -> Option<BlockId> {
        if !self.can_join_next_block(id) {
            return None;
        }
        let us = self.units();
        let i = self.unit_index(&us, id)?;
        Some(us[i + 1].id)
    }

    /// ⌘] in code mode: two spaces on every selected line of a multi-line
    /// block; one-line blocks keep the standard block indent (nesting).
    pub fn indent_lines(&mut self) -> bool {
        if self.cell_sel.is_some() || self.block_sel.is_some() {
            return false;
        }
        if let Some((id, first, last, count)) = self.line_span()
            && count > 1
        {
            let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
                return false;
            };
            let starts: Vec<usize> = (first..=last).map(|i| nth_line(&text, i).0).collect();
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
            for at in starts.iter().rev() {
                let marks = self
                    .text_of(id)
                    .map(|t| t.marks_at(*at))
                    .unwrap_or_default();
                if let Some(t) = self.text_mut(id) {
                    t.insert_plain(*at, "  ", marks);
                }
            }
            let map = |off: usize| off + 2 * starts.iter().filter(|s| **s <= off).count();
            self.sel = Selection {
                anchor: Pos::new(id, map(self.sel.anchor.offset)),
                head: Pos::new(id, map(self.sel.head.offset)),
            };
            return true;
        }
        self.indent();
        true
    }

    /// ⌘[ in code mode: drop up to two leading spaces from every selected
    /// line of a multi-line block; one-line blocks keep the standard outdent
    /// (lifting the block).
    pub fn outdent_lines(&mut self) -> bool {
        if self.cell_sel.is_some() || self.block_sel.is_some() {
            return false;
        }
        if let Some((id, first, last, count)) = self.line_span()
            && count > 1
        {
            let Some(text) = self.text_of(id).map(|t| t.text.clone()) else {
                return false;
            };
            let mut edits: Vec<(usize, usize)> = vec![];
            for i in first..=last {
                let (start, _) = nth_line(&text, i);
                let line = &text[start..];
                let n = if line.starts_with('\t') {
                    1
                } else {
                    line.bytes().take_while(|b| *b == b' ').count().min(2)
                };
                if n > 0 {
                    edits.push((start, n));
                }
            }
            if edits.is_empty() {
                return false;
            }
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
            for (start, n) in edits.iter().rev() {
                if let Some(t) = self.text_mut(id) {
                    t.replace(*start..*start + *n, &RichText::default());
                }
            }
            let map = |off: usize| {
                let mut out = off;
                for (start, n) in &edits {
                    if off >= start + n {
                        out -= n;
                    } else if off > *start {
                        out = *start;
                    }
                }
                out
            };
            self.sel = Selection {
                anchor: Pos::new(id, map(self.sel.anchor.offset)),
                head: Pos::new(id, map(self.sel.head.offset)),
            };
            return true;
        }
        self.outdent();
        true
    }

    /// ⌘⇧U in code mode: swap the case of every character in the text
    /// selection, keeping the selection over the transformed text.
    pub fn toggle_case(&mut self) -> bool {
        if self.block_sel.is_some() || self.cell_sel.is_some() {
            return false;
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        if s == e {
            return false;
        }
        let mut ranges: Vec<(BlockId, Range<usize>)> = vec![];
        if s.block == e.block {
            ranges.push((s.block, s.offset..e.offset));
        } else {
            let (Some(si), Some(ei)) =
                (self.unit_index(&us, s.block), self.unit_index(&us, e.block))
            else {
                return false;
            };
            for u in &us[si..=ei] {
                if let Some(r) = self.range_in(u.id, &us)
                    && r.start < r.end
                {
                    ranges.push((u.id, r));
                }
            }
        }
        let mut edits: Vec<(BlockId, Range<usize>, String)> = vec![];
        for (id, range) in ranges {
            let Some(t) = self.text_of(id) else {
                return false;
            };
            let Some(old) = t.text.get(range.clone()) else {
                return false;
            };
            let new = swap_case(old);
            if new != old {
                edits.push((id, range, new));
            }
        }
        if edits.is_empty() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        // In a block's reverse order, though one range per block is the norm.
        for (id, range, _) in edits.iter().rev() {
            self.remap_in_block_now(*id, range.clone(), |s, m| (swap_case(s), m.clone()));
        }
        let map = |p: Pos| {
            for (id, range, new) in &edits {
                if *id != p.block {
                    continue;
                }
                if p.offset >= range.end {
                    return Pos::new(*id, p.offset - range.len() + new.len());
                }
                if p.offset > range.start {
                    return Pos::new(*id, range.start + new.len());
                }
            }
            p
        };
        self.sel = Selection {
            anchor: map(self.sel.anchor),
            head: map(self.sel.head),
        };
        true
    }

    /// Move the selection's top-most blocks one place up or down among their
    /// siblings, one undo step.
    fn move_selected_blocks(&mut self, down: bool) -> bool {
        let ids = self.selected_blocks();
        let (Some(&first), Some(&last)) = (ids.first(), ids.last()) else {
            return false;
        };
        if ids.iter().any(|id| *id == TITLE || self.is_in_table(*id)) {
            return false;
        }
        if self.clash_maybe.get() {
            let spans = self.pair_spans();
            let touched: Vec<&PairSpan> = spans
                .iter()
                .filter(|sp| sp.blocks.iter().any(|b| ids.contains(b)))
                .collect();
            let whole = touched
                .iter()
                .all(|sp| sp.blocks.iter().all(|b| ids.contains(b)));
            if !touched.is_empty() && !whole {
                return false;
            }
        }
        let (Some(fp), Some(lp)) = (self.path(first), self.path(last)) else {
            return false;
        };
        if parent_path(&fp) != parent_path(&lp) {
            return false;
        }
        let Some(siblings) = self.siblings(first) else {
            return false;
        };
        let (Some(i), Some(j)) = (
            siblings.iter().position(|id| *id == first),
            siblings.iter().position(|id| *id == last),
        ) else {
            return false;
        };
        let target = if down {
            siblings.get(j + 1).copied()
        } else {
            i.checked_sub(1).map(|k| siblings[k])
        };
        let Some(target) = target else {
            return false;
        };
        self.move_blocks(
            &ids,
            target,
            if down {
                DropPlace::After
            } else {
                DropPlace::Before
            },
        )
    }

    /// The sibling ids of `id` (a table cell's own blocks included).
    fn siblings(&self, id: BlockId) -> Option<Vec<BlockId>> {
        let p = self.path(id)?;
        match parent_path(&p) {
            None => Some(self.doc.blocks.iter().map(|b| b.id).collect()),
            Some(pp) => {
                let parent = block_at(&self.doc.blocks, pp)?;
                match (&parent.kind, p.last()) {
                    (BlockKind::Table(t), Some(Seg::Cell(r, c, _))) => {
                        Some(t.rows[*r][*c].blocks.iter().map(|b| b.id).collect())
                    }
                    _ => Some(parent.children.iter().map(|b| b.id).collect()),
                }
            }
        }
    }

    /// Swap selected lines with the line before or after them in the same
    /// block; the selection follows the text.
    fn swap_lines_with(
        &mut self,
        id: BlockId,
        text: &str,
        first: usize,
        last: usize,
        down: bool,
    ) -> bool {
        let (group_start, _) = nth_line(text, first);
        let (_, group_end) = nth_line(text, last);
        let (ns, ne) = nth_line(text, if down { last + 1 } else { first - 1 });
        let Some(t) = self.text_of(id).cloned() else {
            return false;
        };
        let group = t.slice(group_start..group_end);
        let other = t.slice(ns..ne);
        let mut out = RichText::default();
        if down {
            out.append(&t.slice(0..group_start));
            out.append(&other);
            out.push("\n", t.marks_at(group_end));
            out.append(&group);
            out.append(&t.slice(ne..t.len()));
        } else {
            out.append(&t.slice(0..ns));
            out.append(&group);
            out.push("\n", t.marks_at(ne));
            out.append(&other);
            out.append(&t.slice(group_end..t.len()));
        }
        let shift = (ne - ns + 1) as isize;
        let out_len = out.len();
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(dst) = self.text_mut(id) else {
            return false;
        };
        *dst = out;
        let map = |off: usize| {
            let off = if down {
                off as isize + shift
            } else {
                off as isize - shift
            };
            off.clamp(0, out_len as isize) as usize
        };
        self.sel = Selection {
            anchor: Pos::new(id, map(self.sel.anchor.offset)),
            head: Pos::new(id, map(self.sel.head.offset)),
        };
        true
    }

    /// Move the selected edge lines of a multi-line block into the previous
    /// or next text block, as raw text would, one undo step. Refused for code
    /// and across a table or a different scope.
    fn move_lines_across(
        &mut self,
        id: BlockId,
        text: &str,
        first: usize,
        last: usize,
        down: bool,
    ) -> bool {
        if self.is_code(id) {
            return false;
        }
        let us = self.units();
        let Some(i) = self.unit_index(&us, id) else {
            return false;
        };
        let neighbour = if down {
            us.get(i + 1).map(|u| u.id)
        } else {
            i.checked_sub(1).map(|k| us[k].id)
        };
        let Some(neighbour) = neighbour else {
            return false;
        };
        let Some(other) = us.iter().find(|u| u.id == neighbour) else {
            return false;
        };
        if !other.text
            || other.scope != us[i].scope
            || other.id == TITLE
            || us[i].scope.is_some()
            || self.is_code(neighbour)
            || self.is_in_table(neighbour)
        {
            return false;
        }
        let (group_start, group_end, range) = if down {
            let start = nth_line(text, first).0;
            if start == 0 {
                return false;
            }
            (start, text.len(), start - 1..text.len())
        } else {
            let end = nth_line(text, last).1;
            if end >= text.len() {
                return false;
            }
            (0, end, 0..end + 1)
        };
        let Some(t) = self.text_of(id) else {
            return false;
        };
        let group = t.slice(group_start..group_end);
        let Some(dest) = self.text_of(neighbour).cloned() else {
            return false;
        };
        let mut merged = RichText::default();
        let at;
        if down {
            at = 0;
            merged.append(&group);
            if !dest.is_empty() {
                merged.push("\n", dest.marks_at(0));
                merged.append(&dest);
            }
        } else {
            let mut end = dest.len();
            merged.append(&dest);
            if !merged.is_empty() && !merged.text.ends_with('\n') {
                let marks = merged.marks_at(end);
                merged.push("\n", marks);
                end += 1;
            }
            merged.append(&group);
            at = end;
        }
        let glen = group.len();
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(dst) = self.text_mut(neighbour) else {
            return false;
        };
        *dst = merged;
        let Some(src) = self.text_mut(id) else {
            return false;
        };
        src.replace(range.clone(), &RichText::default());
        self.sel = Selection {
            anchor: Pos::new(neighbour, at),
            head: Pos::new(neighbour, at + glen),
        };
        true
    }

    /// Duplicate the selection's top-most blocks above or below themselves,
    /// with fresh ids and their children, one undo step.
    fn duplicate_selected_blocks(&mut self, down: bool) -> bool {
        let ids = self.selected_blocks();
        let (Some(&first), Some(&last)) = (ids.first(), ids.last()) else {
            return false;
        };
        if ids.iter().any(|id| *id == TITLE || self.is_in_table(*id)) {
            return false;
        }
        let (Some(fp), Some(lp)) = (self.path(first), self.path(last)) else {
            return false;
        };
        if parent_path(&fp) != parent_path(&lp) {
            return false;
        }
        let copies: Vec<Block> = ids
            .iter()
            .filter_map(|id| self.block(*id).map(Block::fresh_ids))
            .collect();
        if copies.len() != ids.len() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if down {
            self.insert_all_after(last, copies);
        } else {
            for b in copies.into_iter().rev() {
                self.insert_before(first, b);
            }
        }
        self.normalize();
        true
    }

    /// Remove the selection's top-most blocks, one undo step; the caret lands
    /// on the first block that followed them.
    fn remove_selected_blocks(&mut self) -> bool {
        let mut ids = self.selected_blocks();
        if self.clash_maybe.get() {
            for span in self.pair_spans() {
                if span.blocks.iter().any(|b| ids.contains(b)) {
                    for b in &span.blocks {
                        if !ids.contains(b) {
                            ids.push(*b);
                        }
                    }
                }
            }
        }
        if ids.is_empty() {
            return false;
        }
        if ids.iter().any(|id| *id == TITLE || self.is_in_table(*id)) {
            return false;
        }
        let us = self.units();
        let Some(i) = ids.first().and_then(|id| self.unit_index(&us, *id)) else {
            return false;
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        for id in ids.iter().rev() {
            self.remove_subtree(*id);
        }
        self.normalize();
        let us = self.units();
        let i = i.min(us.len().saturating_sub(1));
        if let Some(u) = us.get(i).or_else(|| us.last()) {
            self.sel = Selection::caret(Pos::new(u.id, 0));
        }
        true
    }

    /// `ordered_points` with the units already at hand: earlier and later end
    /// in document order.
    fn ordered_points(&self, a: Pos, b: Pos, us: &[Unit]) -> (Pos, Pos) {
        if a.block == b.block {
            return if a.offset <= b.offset { (a, b) } else { (b, a) };
        }
        let (ia, ib) = (
            self.unit_index(us, a.block).unwrap_or(0),
            self.unit_index(us, b.block).unwrap_or(0),
        );
        if ia <= ib { (a, b) } else { (b, a) }
    }

    /// Insert text at the selection. `\n` in a text block is a soft break.
    pub fn insert_text(&mut self, s: &str) {
        if !self.extras.is_empty() {
            if self.multi_edit_ready() {
                self.insert_text_at_selections(s);
                return;
            }
            self.extras.clear();
        }
        self.clamp_caret_out_of_tokens();
        if s.contains("<!--") {
            self.clash_maybe.set(true);
        }
        let neutral = neutralise_clash_tokens(s);
        let s = &neutral;
        // An IME committing the composition the document already holds is not an edit: typing
        // the same text over it would only open an undo step that undoes nothing (QA 59: the
        // first ⌘Z appeared to need a second tap).
        if let Some(caret) = self.typing_over_the_same_text(s) {
            self.sel = Selection::caret(caret);
            return;
        }
        self.checkpoint(EditKind::Typing);
        let mut p = self.delete_selection_inner();
        if self.text_of(p.block).is_none() {
            // Caret on an atomic block: typing goes into a new paragraph below.
            let b = Block::text("");
            let id = b.id;
            self.insert_after(p.block, b);
            p = Pos::new(id, 0);
        }
        let marks = match self.pending_marks.take() {
            Some(m) => m,
            None => self
                .text_of(p.block)
                .map(|t| t.marks_at(p.offset))
                .unwrap_or_default(),
        };
        let marks = if self.is_code(p.block) || p.block == TITLE {
            Marks::default()
        } else {
            marks
        };
        let pre_spans: Vec<Range<usize>> = if !self.clash_maybe.get() || self.is_code(p.block) {
            Vec::new()
        } else {
            self.text_of(p.block)
                .map(|t| {
                    inline_token_spans(&t.text)
                        .into_iter()
                        .map(|(r, _)| r)
                        .collect()
                })
                .unwrap_or_default()
        };
        if let Some(t) = self.text_mut(p.block) {
            t.insert_plain(p.offset, s, marks);
        }
        self.sel = Selection::caret(Pos::new(p.block, p.offset + s.len()));
        let delta = if self.clash_maybe.get() {
            self.neutralise_new_tokens(p.block, p.offset..p.offset + s.len(), &pre_spans)
        } else {
            0
        };
        if delta != 0 {
            let head = self.sel.head;
            self.sel.head = Pos::new(head.block, (head.offset as isize + delta).max(0) as usize);
        }
    }

    /// The caret typing `s` over the selection would leave, when the selection already reads `s`
    /// in one set of marks — the marks typing would give it. Then the "edit" changes nothing, and
    /// no undo step is opened for it. `None` when it is a real edit.
    fn typing_over_the_same_text(&self, s: &str) -> Option<Pos> {
        if s.is_empty() || self.sel.is_collapsed() || self.pending_marks.is_some() {
            return None;
        }
        let (a, h) = self.ordered();
        if a.block != h.block || a.block == TITLE || self.is_code(a.block) {
            return None;
        }
        let t = self.text_of(a.block)?;
        if t.text.get(a.offset..h.offset) != Some(s) {
            return None;
        }
        // A range whose runs differ in marks would lose those marks to the one set typing gives
        // it: that is a real edit, and not the IME commit this is for.
        let marks = t.marks_at(a.offset);
        t.slice(a.offset..h.offset)
            .runs
            .iter()
            .all(|r| r.marks == marks)
            .then_some(h)
    }

    /// Whether every selection is inside one text block, so an edit per
    /// caret is safe (a multi-block selection or the title means one caret).
    fn multi_edit_ready(&self) -> bool {
        !self.extras.is_empty()
            && std::iter::once(self.sel)
                .chain(self.extras.iter().copied())
                .all(|s| {
                    s.anchor.block == s.head.block
                        && s.anchor.block != TITLE
                        && self.text_of(s.anchor.block).is_some()
                })
    }

    /// The selections, latest in the document first: edits in that order leave
    /// the earlier offsets valid.
    fn selections_in_reverse(&self) -> Vec<Selection> {
        let us = self.units();
        let mut list: Vec<Selection> = self.selections().iter().collect();
        list.sort_by_key(|s| self.selection_order(*s, &us));
        list.reverse();
        list
    }

    /// Put the carets back after a multi-caret edit: the primary where its
    /// selection landed, the others in document order, duplicates merged.
    fn set_multi_carets(&mut self, primary: Selection, carets: &[(Selection, Pos)]) {
        let new_primary = carets
            .iter()
            .find(|(s, _)| *s == primary)
            .map(|(_, p)| *p)
            .unwrap_or(self.sel.head);
        self.sel = Selection::caret(new_primary);
        self.extras = carets
            .iter()
            .filter(|(s, p)| *s != primary && *p != new_primary)
            .map(|(_, p)| Selection::caret(*p))
            .collect();
        self.sort_extras();
        self.extras.dedup();
    }

    /// The collapsed or ranged byte range of one selection, both ends in its
    /// block (the caller checked [`Self::multi_edit_ready`]).
    fn single_block_range(sel: Selection) -> (BlockId, usize, usize) {
        let (lo, hi) = if sel.anchor.offset <= sel.head.offset {
            (sel.anchor.offset, sel.head.offset)
        } else {
            (sel.head.offset, sel.anchor.offset)
        };
        (sel.anchor.block, lo, hi)
    }

    /// Type `s` at every selection, as one undo step.
    fn insert_text_at_selections(&mut self, s: &str) {
        let primary = self.sel;
        let list = self.selections_in_reverse();
        if s.contains("<!--") {
            self.clash_maybe.set(true);
        }
        let neutral = neutralise_clash_tokens(s);
        let s = &neutral;
        self.checkpoint(EditKind::Typing);
        let marks = self.pending_marks.take();
        let mut carets: Vec<(Selection, Pos)> = Vec::with_capacity(list.len());
        for sel in list {
            let (id, lo, hi) = Self::single_block_range(sel);
            if self.in_clash_pair_block(id)
                && (self.inline_pair_ranges(id).is_empty()
                    || self.inline_pair_ranges(id).iter().any(|pr| {
                        if lo < hi {
                            pr.start < hi && lo < pr.end
                        } else {
                            pr.start < lo && lo < pr.end
                        }
                    }))
            {
                carets.push((sel, Pos::new(id, lo)));
                continue;
            }
            let mut m = marks
                .clone()
                .or_else(|| self.text_of(id).map(|t| t.marks_at(lo)))
                .unwrap_or_default();
            if self.is_code(id) {
                m = Marks::default();
            }
            let mut ins = RichText::default();
            if !s.is_empty() {
                ins.push(s, m);
            }
            let Some(t) = self.text_mut(id) else {
                continue;
            };
            t.replace(lo..hi, &ins);
            let delta = s.len() as isize - (hi - lo) as isize;
            for (_, p) in carets.iter_mut() {
                if p.block == id && p.offset >= hi {
                    p.offset = (p.offset as isize + delta).clamp(0, t.len() as isize) as usize;
                }
            }
            carets.push((sel, Pos::new(id, lo + s.len())));
        }
        self.set_multi_carets(primary, &carets);
    }

    /// Delete the selected runs at every selection, as one undo step.
    fn delete_at_selections(&mut self) {
        let primary = self.sel;
        let list = self.selections_in_reverse();
        if list.iter().all(|s| s.is_collapsed()) {
            return;
        }
        self.checkpoint(EditKind::Other);
        let mut carets: Vec<(Selection, Pos)> = Vec::with_capacity(list.len());
        for sel in list {
            let (id, lo, hi) = Self::single_block_range(sel);
            if self.in_clash_pair_block(id) && self.inline_pair_ranges(id).is_empty() {
                carets.push((sel, Pos::new(id, lo)));
                continue;
            }
            let expanded = self.expand_over_inline_tokens(id, lo..hi);
            let (lo, hi) = (expanded.start, expanded.end);
            if lo == hi {
                carets.push((sel, Pos::new(id, lo)));
                continue;
            }
            let Some(t) = self.text_mut(id) else {
                continue;
            };
            t.replace(lo..hi, &RichText::default());
            for (_, p) in carets.iter_mut() {
                if p.block == id && p.offset >= hi {
                    p.offset -= hi - lo;
                }
            }
            carets.push((sel, Pos::new(id, lo)));
        }
        self.set_multi_carets(primary, &carets);
    }

    /// Backspace at every selection, as one undo step. At a block's start the
    /// caret does nothing: joining blocks is a single-caret command.
    fn backspace_at_selections(&mut self) {
        let primary = self.sel;
        let list = self.selections_in_reverse();
        let mut any = false;
        for sel in &list {
            let (id, lo, hi) = Self::single_block_range(*sel);
            any |= lo < hi || lo > 0 && self.text_of(id).is_some();
        }
        if !any {
            return;
        }
        self.checkpoint(EditKind::Delete);
        let mut carets: Vec<(Selection, Pos)> = Vec::with_capacity(list.len());
        for sel in list {
            let (id, lo, hi) = Self::single_block_range(sel);
            if self.in_clash_pair_block(id) && self.inline_pair_ranges(id).is_empty() {
                carets.push((sel, Pos::new(id, lo)));
                continue;
            }
            // Borrowed, not cloned: one copy of a long block per caret
            // made many-caret edits slow (C07-07).
            let Some(prev) = self.text_of(id).map(|t| prev_grapheme(&t.text, lo)) else {
                continue;
            };
            let (start, end) = if lo < hi {
                (lo, hi)
            } else if lo > 0 {
                (prev, lo)
            } else {
                carets.push((sel, Pos::new(id, 0)));
                continue;
            };
            let expanded = self.expand_over_inline_tokens(id, start..end);
            let (start, end) = (expanded.start, expanded.end);
            let Some(t) = self.text_mut(id) else {
                continue;
            };
            t.replace(start..end, &RichText::default());
            for (_, p) in carets.iter_mut() {
                if p.block == id && p.offset >= end {
                    p.offset -= end - start;
                }
            }
            carets.push((sel, Pos::new(id, start)));
        }
        self.set_multi_carets(primary, &carets);
    }

    /// Forward delete at every selection, as one undo step. At a block's end
    /// the caret does nothing: joining blocks is a single-caret command.
    fn delete_forward_at_selections(&mut self) {
        let primary = self.sel;
        let list = self.selections_in_reverse();
        let mut any = false;
        for sel in &list {
            let (id, lo, hi) = Self::single_block_range(*sel);
            if let Some(t) = self.text_of(id) {
                any |= hi > lo || hi < t.len();
            }
        }
        if !any {
            return;
        }
        self.checkpoint(EditKind::Delete);
        let mut carets: Vec<(Selection, Pos)> = Vec::with_capacity(list.len());
        for sel in list {
            let (id, lo, hi) = Self::single_block_range(sel);
            if self.in_clash_pair_block(id) && self.inline_pair_ranges(id).is_empty() {
                carets.push((sel, Pos::new(id, hi)));
                continue;
            }
            let Some((len, next)) = self
                .text_of(id)
                .map(|t| (t.len(), next_grapheme(&t.text, hi)))
            else {
                continue;
            };
            let (start, end) = if hi > lo {
                (lo, hi)
            } else if hi < len {
                (hi, next)
            } else {
                carets.push((sel, Pos::new(id, hi)));
                continue;
            };
            let expanded = self.expand_over_inline_tokens(id, start..end);
            let (start, end) = (expanded.start, expanded.end);
            let Some(t) = self.text_mut(id) else {
                continue;
            };
            t.replace(start..end, &RichText::default());
            for (_, p) in carets.iter_mut() {
                if p.block == id && p.offset >= end {
                    p.offset -= end - start;
                }
            }
            carets.push((sel, Pos::new(id, start)));
        }
        self.set_multi_carets(primary, &carets);
    }

    /// Replace `range` in the caret block (IME / input handler path).
    pub fn replace_in_block(&mut self, id: BlockId, range: Range<usize>, s: &str) {
        self.checkpoint(EditKind::Typing);
        self.replace_in_block_now(id, range, s);
    }

    /// Rewrite `range` of block `id` run by run, after the caller took the
    /// undo snapshot: `f` maps each run's text and marks, so marks inside the
    /// range survive (toggle case, Vim `~` and `r`). Inline objects pass
    /// through `f` like any run. Returns the rewritten range's new length.
    pub(crate) fn remap_in_block_now(
        &mut self,
        id: BlockId,
        range: Range<usize>,
        f: impl FnMut(&str, &Marks) -> (String, Marks),
    ) -> usize {
        if self.clash_maybe.get()
            && (self.in_clash_pair_block(id)
                || self
                    .inline_pair_ranges(id)
                    .iter()
                    .any(|pr| pr.start < range.end && range.start < pr.end))
        {
            self.notice = Some("Clash pair is locked until it is resolved");
            return 0;
        }
        let Some(t) = self.text_mut(id) else {
            return 0;
        };
        let e = t.text.floor_char_boundary(range.end);
        let range = t.text.floor_char_boundary(range.start).min(e)..e;
        let new = remap_runs(t, &range, f);
        let len = new.len();
        t.replace(range, &new);
        len
    }

    /// [`Self::replace_in_block`] after its caller took the undo snapshot: the edit lands in
    /// the step just opened rather than starting one of its own (a link's text
    /// change, A03-15).
    pub fn replace_in_block_now(&mut self, id: BlockId, range: Range<usize>, s: &str) {
        if s.contains("<!--") {
            self.clash_maybe.set(true);
        }
        let neutral = neutralise_clash_tokens(s);
        let s = &neutral;
        let range = if self.clash_maybe.get() {
            if self.in_clash_pair_block(id) && self.inline_pair_ranges(id).is_empty() {
                self.notice = Some("Clash pair is locked until it is resolved");
                return;
            }
            self.expand_over_inline_tokens(id, range)
        } else {
            range
        };
        let marks = self
            .text_of(id)
            .map(|t| t.marks_at(range.start))
            .unwrap_or_default();
        let marks = self.pending_marks.take().unwrap_or(marks);
        let marks = if self.is_code(id) || id == TITLE {
            Marks::default()
        } else {
            marks
        };
        if let Some(t) = self.text_mut(id) {
            let mut ins = RichText::default();
            ins.push(s, marks);
            t.replace(range.start..range.end.min(t.len()), &ins);
        }
        self.sel = Selection::caret(Pos::new(id, range.start + s.len()));
    }

    /// Insert an equation at the caret; returns its position.
    pub fn insert_equation(&mut self, src: &str) -> Option<Pos> {
        self.insert_object(InlineKind::Equation(src.to_string()))
    }

    /// The selected text as LaTeX source, if it can become an equation (#192):
    /// within one text block (not the title or a code block), not blank, and
    /// free of inline objects. Inline code and links are dropped.
    pub fn selection_equation_source(&self) -> Option<String> {
        let (s, e) = self.ordered();
        if s.block != e.block || s.offset >= e.offset || s.block == TITLE || self.is_code(s.block) {
            return None;
        }
        let part = self.text_of(s.block)?.slice(s.offset..e.offset);
        let src = part.plain_text();
        (!src.trim().is_empty() && part.runs.iter().all(|r| r.marks.inline.is_none()))
            .then_some(src)
    }

    /// Turn the selected text into an inline equation with it as the source
    /// (one undo step); returns the equation's position. Only a selection that
    /// reads as a formula converts: a sentence stays the writer's prose, so a
    /// stray click on the toolbar's 转为公式 cannot turn it into math whose
    /// spaces and hyphens then read as a formula (QA 56 P2).
    pub fn selection_to_equation(&mut self) -> Option<Pos> {
        let src = self.selection_equation_source()?;
        if !looks_like_math(&src) {
            return None;
        }
        let (s, e) = self.ordered();
        let mut marks = self
            .text_of(s.block)?
            .slice(s.offset..e.offset)
            .runs
            .first()?
            .marks
            .clone();
        marks.code = false;
        marks.link = None;
        marks.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src)));
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        self.text_mut(s.block)?.replace(s.offset..e.offset, &ins);
        self.sel = Selection::caret(Pos::new(s.block, s.offset + EQUATION.len()));
        Some(s)
    }

    /// Insert a 按钮 at the caret; returns its position.
    pub fn insert_button(&mut self, b: &InlineButton) -> Option<Pos> {
        self.insert_object(InlineKind::Button(b.clone()))
    }

    /// Insert a 日期提醒 at the caret; returns its position.
    pub fn insert_reminder(&mut self, r: &InlineReminder) -> Option<Pos> {
        self.insert_object(InlineKind::Reminder(*r))
    }

    /// @文档: an inline link to a local document.
    pub fn insert_doc_link(&mut self, l: &InlineDocLink) -> Option<Pos> {
        self.insert_object(InlineKind::DocLink(l.clone()))
    }

    /// Replace `range` in `id` with `label` carrying a `[[target]]` link (one
    /// undo step). A target that differs from the label writes `[[target|label]]`.
    pub fn insert_wikilink(
        &mut self,
        id: BlockId,
        range: Range<usize>,
        target: &str,
        label: &str,
    ) -> Option<Pos> {
        let marks = self.text_of(id)?.marks_at(range.start);
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let mut marks = marks;
        marks.link = Some(if target == label {
            format!("delu-wiki:{target}")
        } else {
            format!("delu-wiki:{target}|{label}")
        });
        let mut ins = RichText::default();
        ins.push(label, marks);
        let t = self.text_mut(id)?;
        t.replace(range.start..range.end.min(t.len()), &ins);
        let p = Pos::new(id, range.start + label.len());
        self.sel = Selection::caret(p);
        Some(p)
    }

    fn insert_object(&mut self, kind: InlineKind) -> Option<Pos> {
        // Refused before the selection is taken out for it.
        let start = self.ordered().0.block;
        if self.is_code(start) || start == TITLE {
            return None;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let p = self.delete_selection_inner();
        if self.is_code(p.block) || p.block == TITLE {
            return None;
        }
        let mut marks = self.text_of(p.block)?.marks_at(p.offset);
        marks.inline = Some(crate::docxml::to_inline(kind));
        let t = self.text_mut(p.block)?;
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        t.replace(p.offset..p.offset, &ins);
        self.sel = Selection::caret(Pos::new(p.block, p.offset + EQUATION.len()));
        Some(p)
    }

    /// The inline object at `p`.
    pub fn object_at(&self, p: Pos) -> Option<&Inline> {
        let t = self.text_of(p.block)?;
        let (_, m) = t
            .spans()
            .find(|(r, _)| r.start <= p.offset && p.offset < r.end)?;
        m.inline.as_ref()
    }

    /// Replace the object at `p` with one of `kind` (one undo step, except
    /// that an equation's live edits coalesce).
    fn set_object(&mut self, p: Pos, kind: InlineKind) {
        let obj = crate::docxml::to_inline(kind);
        if self.object_at(p).is_none_or(|old| old.kind == obj.kind) {
            return;
        }
        let keep = self.sel;
        self.sel = Selection::caret(p);
        if matches!(obj.kind, InlineKind::Equation(_)) {
            self.checkpoint(EditKind::Equation);
        } else {
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
        }
        self.sel = keep;
        if let Some(t) = self.text_mut(p.block) {
            t.update_marks(p.offset..p.offset + EQUATION.len(), |m| {
                m.inline = Some(obj.clone())
            });
        }
    }

    pub fn footnote_at(&self, p: Pos) -> Option<String> {
        self.object_at(p)?.footnote().map(str::to_string)
    }

    /// The line defining footnote `id` (`[^id]: …`), the first in reading order.
    pub fn footnote_def(&self, id: &str) -> Option<BlockId> {
        // Folded sections too (`units` skips them): the jump unfolds them.
        fn find(list: &[Block], id: &str) -> Option<BlockId> {
            list.iter().find_map(|b| {
                if crate::paste::footnote_def(&b.text.text) == Some(id) {
                    Some(b.id)
                } else {
                    find(&b.children, id)
                }
            })
        }
        find(&self.doc.blocks, id)
    }

    pub fn doc_link_at(&self, p: Pos) -> Option<InlineDocLink> {
        self.object_at(p)?.doc_link().cloned()
    }

    /// The LaTeX source of the equation at `p`.
    pub fn equation_source(&self, p: Pos) -> Option<String> {
        self.object_at(p)?.equation().map(str::to_string)
    }

    /// Replace the source of the equation at `p` (its editor's live updates
    /// coalesce into one undo step).
    pub fn set_equation_source(&mut self, p: Pos, src: &str) {
        if self.equation_source(p).is_some() {
            self.set_object(p, InlineKind::Equation(src.to_string()));
        }
    }

    /// The 按钮 at `p`.
    pub fn button_at(&self, p: Pos) -> Option<InlineButton> {
        self.object_at(p)?.button().cloned()
    }

    /// Replace the 按钮 at `p` (one undo step).
    pub fn set_button(&mut self, p: Pos, b: &InlineButton) {
        if self.button_at(p).is_some() {
            self.set_object(p, InlineKind::Button(b.clone()));
        }
    }

    /// The 日期提醒 at `p`.
    pub fn reminder_at(&self, p: Pos) -> Option<InlineReminder> {
        self.object_at(p)?.reminder().copied()
    }

    /// Replace the 日期提醒 at `p` (one undo step).
    pub fn set_reminder(&mut self, p: Pos, r: &InlineReminder) {
        if self.reminder_at(p).is_some() {
            self.set_object(p, InlineKind::Reminder(*r));
        }
    }

    /// The inline attachment (文本视图) at `p`.
    pub fn file_at(&self, p: Pos) -> Option<FileBlock> {
        self.object_at(p)?.file().cloned()
    }

    /// 卡片视图 / 预览视图 of an attachment block.
    pub fn set_file_view(&mut self, id: BlockId, view: crate::model::FileView) {
        if !matches!(self.kind_of(id), Some(BlockKind::File(f)) if f.view != view) {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if let Some(BlockKind::File(f)) = self.block_mut(id).map(|b| &mut b.kind) {
            f.view = view;
        }
    }

    /// 文本视图: the block becomes a paragraph holding the attachment
    /// inline (same alignment); the caret lands after it.
    pub fn file_to_inline(&mut self, id: BlockId) {
        let Some(BlockKind::File(f)) = self.kind_of(id).cloned() else {
            return;
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(b) = self.block_mut(id) else { return };
        let mut marks = crate::model::Marks::default();
        marks.inline = Some(crate::docxml::to_inline(InlineKind::File(f)));
        let mut t = RichText::default();
        t.push(EQUATION, marks);
        b.kind = BlockKind::Text;
        b.text = t;
        self.block_sel = None;
        self.sel = Selection::caret(Pos::new(id, EQUATION.len()));
    }

    /// 卡片视图 / 预览视图 of an inline attachment: it moves out of its
    /// paragraph into a block right after it (taking the paragraph's place
    /// when nothing else is left in it).
    pub fn inline_to_file(&mut self, p: Pos, view: crate::model::FileView) -> Option<BlockId> {
        let mut f = self.file_at(p)?;
        f.view = view;
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let t = self.text_mut(p.block)?;
        t.replace(p.offset..p.offset + EQUATION.len(), &RichText::default());
        let b = self.block(p.block)?;
        let empty = matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty();
        let id = if empty {
            let b = self.block_mut(p.block)?;
            b.kind = BlockKind::File(f);
            b.id
        } else {
            let nb = Block::new(BlockKind::File(f), RichText::default());
            let id = nb.id;
            self.insert_after(p.block, nb);
            id
        };
        self.block_sel = None;
        self.sel = Selection::caret(Pos::new(id, 0));
        Some(id)
    }

    /// Insert `blocks` in a row like `insert_block` (one undo step); the
    /// last one's id.
    pub fn insert_blocks(&mut self, blocks: Vec<Block>) -> Option<BlockId> {
        let mut it = blocks.into_iter();
        let mut last = self.insert_block(it.next()?);
        for b in it {
            let id = b.id;
            self.insert_after(last, b);
            last = id;
        }
        Some(last)
    }

    pub fn is_code(&self, id: BlockId) -> bool {
        self.block(id)
            .is_some_and(|b| matches!(b.kind, BlockKind::Code { .. }))
    }

    pub fn kind_of(&self, id: BlockId) -> Option<&BlockKind> {
        self.block(id).map(|b| &b.kind)
    }

    /// The note's first block is a paragraph with nothing in or under it.
    fn starts_with_empty_paragraph(&self) -> bool {
        self.doc.blocks.first().is_some_and(|b| {
            matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
        })
    }

    /// Where writing starts under the title: the first block's text, or the text inside it for
    /// a quote or another container. None when the note starts with a picture, a table or a
    /// divider, or has no block at all.
    pub fn writing_under_title(&self) -> Option<BlockId> {
        let first = self.doc.blocks.first()?;
        if !first.kind.has_text() && !first.kind.is_container() {
            return None;
        }
        self.units().get(1).map(|u| u.id)
    }

    /// Enter.
    pub fn enter(&mut self) {
        // Return at the end of the title with writing below only moves there: the note is not
        // changed, so no undo step, nothing to save and nothing for a reader to look at.
        let at = self.sel.head;
        if at.block == TITLE
            && self.sel.is_collapsed()
            && self.block_sel.is_none()
            && self
                .doc
                .title
                .text
                .get(at.offset..)
                .is_none_or(|rest| rest.trim().is_empty())
            && !self.starts_with_empty_paragraph()
            && let Some(id) = self.writing_under_title()
        {
            self.break_coalescing();
            self.sel = Selection::caret(Pos::new(id, 0));
            return;
        }
        self.split_line(false);
    }

    /// A new empty line under the title, whatever is there already, with the caret on it.
    pub fn open_line_under_title(&mut self) {
        self.sel = Selection::caret(Pos::new(TITLE, self.len_of(TITLE)));
        self.split_line(true);
    }

    /// Enter's edit. `opening`: a new line was asked for (Vim's `o`), so the end of the title
    /// gets one even with writing below.
    pub(super) fn split_line(&mut self, opening: bool) {
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let p = self.delete_selection_inner();
        if p.block == TITLE {
            // Enter in the title moves into the body, splitting the title text.
            // The seam spaces stay with neither half (see the block split);
            // merging the halves back restores them exactly.
            let (tail, tail_spaces) = take_leading_spaces(self.doc.title.split_off(p.offset));
            let head_spaces = trim_trailing_spaces(&mut self.doc.title);
            let head = self.doc.title.text.clone();
            let first = self.doc.blocks.first().map(|b| b.id);
            let first_empty = self.starts_with_empty_paragraph();
            let second = if tail.is_empty()
                && first_empty
                && let Some(first) = first
            {
                self.sel = Selection::caret(Pos::new(first, 0));
                first
            } else if tail.is_empty()
                && !opening
                && let Some(id) = self.writing_under_title()
            {
                // a selection at the title's end went; there is nothing to move down
                self.sel = Selection::caret(Pos::new(id, 0));
                return;
            } else {
                let tail_text = tail.text.clone();
                let b = Block::new(BlockKind::Text, tail);
                let id = b.id;
                self.doc.blocks.insert(0, b);
                self.sel = Selection::caret(Pos::new(id, 0));
                self.split_seam = Some(SplitSeam {
                    first: TITLE,
                    second: id,
                    head,
                    tail: tail_text,
                    caret: head_spaces.len(),
                    spaces: format!("{head_spaces}{tail_spaces}"),
                });
                return;
            };
            self.split_seam = Some(SplitSeam {
                first: TITLE,
                second,
                head,
                tail: String::new(),
                caret: head_spaces.len(),
                spaces: format!("{head_spaces}{tail_spaces}"),
            });
            return;
        }
        let Some(block) = self.block(p.block).cloned() else {
            // Atomic: add a paragraph after it.
            let b = Block::text("");
            let id = b.id;
            self.insert_after(p.block, b);
            self.sel = Selection::caret(Pos::new(id, 0));
            return;
        };
        if !block.kind.has_text() {
            let b = Block::text("");
            let id = b.id;
            self.insert_after(p.block, b);
            self.sel = Selection::caret(Pos::new(id, 0));
            return;
        }
        if let BlockKind::Code { .. } = block.kind {
            // The new line keeps the current line's indentation.
            let before = &block.text.text[..p.offset];
            let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
            let indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let ins = format!("\n{indent}");
            if let Some(t) = self.text_mut(p.block) {
                t.insert_plain(p.offset, &ins, Marks::default());
            }
            self.sel = Selection::caret(Pos::new(p.block, p.offset + ins.len()));
            return;
        }
        let empty = block.text.is_empty();
        // What Enter adds to a folded toggle's title goes around the toggle, never into it.
        let toggle = self.folded_toggle_titled(p.block);
        // Empty list item / todo: outdent if nested, otherwise turn into text.
        if empty && block.kind.is_list() {
            if self.parent_is_text_block(p.block) {
                self.outdent_one(p.block);
            } else {
                if let Some(v) = self.block_mut(p.block) {
                    v.kind = BlockKind::Text;
                }
            }
            self.sel = Selection::caret(Pos::new(p.block, 0));
            return;
        }
        // Empty last paragraph inside a quote/callout exits the container.
        if empty && matches!(block.kind, BlockKind::Text) && block.children.is_empty() {
            if let Some(parent) = self.parent_of(p.block).cloned()
                && matches!(parent.kind, BlockKind::Quote | BlockKind::Callout { .. })
                && parent.children.last().map(|c| c.id) == Some(p.block)
            {
                if parent.children.len() > 1 {
                    let Some(b) = self.remove_subtree(p.block) else {
                        return;
                    };
                    self.insert_after(parent.id, b);
                    self.sel = Selection::caret(Pos::new(p.block, 0));
                } else {
                    // Its only child is empty: keep the quote / callout (its
                    // colours and glyph are the file's) and start a paragraph
                    // below it.
                    let b = Block::text("");
                    let id = b.id;
                    self.insert_after(parent.id, b);
                    self.sel = Selection::caret(Pos::new(id, 0));
                }
                return;
            }
            if self.parent_is_text_block(p.block) {
                self.outdent_one(p.block);
                self.sel = Selection::caret(Pos::new(p.block, 0));
                return;
            }
        }
        let new_kind = match &block.kind {
            // Below a folded heading's section a paragraph would still be in
            // it, hidden; a heading of the same level ends the section.
            BlockKind::Heading { level, .. } if block.folded => BlockKind::Heading {
                level: *level,
                seq_auto: false,
            },
            BlockKind::Heading { .. } => BlockKind::Text,
            BlockKind::Ordered { .. } => BlockKind::Ordered { seq: None },
            BlockKind::Todo { .. } => BlockKind::Todo { done: false },
            k => k.clone(),
        };
        if p.offset == 0 && !empty {
            // Caret at start: push an empty block of the same kind above.
            let kind = match &block.kind {
                BlockKind::Heading { .. } => match self.fold_ended_by(p.block) {
                    // A paragraph above would be in the folded section: a heading ends it.
                    Some(level) => BlockKind::Heading {
                        level,
                        seq_auto: false,
                    },
                    None => BlockKind::Text,
                },
                _ => new_kind,
            };
            let mut nb = Block::new(kind, RichText::default());
            nb.align = block.align;
            self.insert_before(toggle.unwrap_or(p.block), nb);
            self.sel = Selection::caret(Pos::new(p.block, 0));
            return;
        }
        let Some(tail) = self.text_mut(p.block).map(|v| v.split_off(p.offset)) else {
            return;
        };
        // The seam spaces stay with neither half: a paragraph never opens or
        // ends with the space the caret split at (beta.2 QA 12; a space kept
        // at the first half's end exports as an entity and breaks anchors).
        // They are recorded: merging these exact halves back restores them.
        let (tail, tail_spaces) = take_leading_spaces(tail);
        let head_spaces = self
            .text_mut(p.block)
            .map_or_else(String::new, trim_trailing_spaces);
        let mut nb = Block::new(
            if tail.is_empty() {
                new_kind
            } else {
                block.kind.clone().reset_for_split()
            },
            tail,
        );
        nb.align = block.align;
        if !nb.text.is_empty() {
            nb.bg = block.bg.clone();
        }
        let nid = nb.id;
        let has_kids = !block.children.is_empty() && !block.folded && toggle.is_none();
        if has_kids {
            // New item becomes the first child, like an outliner.
            if let Some(v) = self.block_mut(p.block) {
                v.children.insert(0, nb);
            }
        } else {
            // A fold keeps what it hides: the new block goes below all of it.
            let after = toggle.unwrap_or_else(|| self.fold_end(p.block));
            self.insert_after(after, nb);
        }
        self.sel = Selection::caret(Pos::new(nid, 0));
        self.split_seam = Some(SplitSeam {
            first: p.block,
            second: nid,
            head: self
                .text_of(p.block)
                .map_or_else(String::new, |t| t.text.clone()),
            tail: self
                .text_of(nid)
                .map_or_else(String::new, |t| t.text.clone()),
            caret: head_spaces.len(),
            spaces: format!("{head_spaces}{tail_spaces}"),
        });
    }

    fn parent_is_text_block(&self, id: BlockId) -> bool {
        self.parent_of(id).is_some_and(|p| p.kind.has_text())
    }

    /// Backspace.
    pub fn backspace(&mut self) {
        if !self.extras.is_empty() {
            if self.multi_edit_ready() {
                self.backspace_at_selections();
                return;
            }
            self.extras.clear();
        }
        if !self.sel.is_collapsed() {
            self.checkpoint(EditKind::Delete);
            self.delete_selection_inner();
            return;
        }
        let p = self.sel.head;
        // Caret on (or in) a clash pair: Backspace deletes the whole pair
        // atomically, never a single token or version (round-2 owner decision).
        if self.clash_maybe.get()
            && let Some(span) = self
                .pair_spans()
                .into_iter()
                .find(|s| s.blocks.contains(&p.block))
        {
            self.checkpoint(EditKind::Delete);
            self.sel = Selection {
                anchor: span.start,
                head: span.end,
            };
            self.delete_selection_inner();
            return;
        }
        if p.offset > 0 {
            // A grapheme deletion reaching into a clash pair goes through
            // the atomic whole-pair deletion instead.
            let start = self
                .text_of(p.block)
                .map(|t| prev_grapheme(&t.text, p.offset));
            if let Some(start) = start
                && self.range_touches_pair(Pos::new(p.block, start), p)
            {
                self.checkpoint(EditKind::Delete);
                self.sel = Selection {
                    anchor: Pos::new(p.block, start),
                    head: p,
                };
                self.delete_selection_inner();
                return;
            }
            self.checkpoint(EditKind::Delete);
            let Some(t) = self.text_mut(p.block) else {
                return;
            };
            let start = prev_grapheme(&t.text, p.offset);
            t.replace(start..p.offset, &RichText::default());
            self.sel = Selection::caret(Pos::new(p.block, start));
            return;
        }
        // Backspace at a block start whose previous block is in a clash pair:
        // delete the whole pair instead of joining across it.
        if self.clash_maybe.get() && p.offset == 0 && p.block != TITLE {
            let us = self.units();
            if let Some(i) = self.unit_index(&us, p.block)
                && i > 0
                && let Some(span) = self
                    .pair_spans()
                    .into_iter()
                    .find(|s| s.blocks.contains(&us[i - 1].id) || s.blocks.contains(&p.block))
            {
                self.checkpoint(EditKind::Delete);
                self.sel = Selection {
                    anchor: span.start,
                    head: span.end,
                };
                self.delete_selection_inner();
                return;
            }
        }
        if p.block == TITLE {
            return;
        }
        let Some(block) = self.block(p.block).cloned() else {
            self.checkpoint(EditKind::Other);
            self.delete_atomic(p.block);
            return;
        };
        if !block.kind.has_text() {
            self.checkpoint(EditKind::Other);
            self.delete_atomic(p.block);
            return;
        }
        // Unless 退格键回到标题 is on, a plain paragraph opening the body never
        // merges into the title and the caret stays in the body (an empty one
        // goes when text follows).
        if !self.backspace_to_title
            && matches!(block.kind, BlockKind::Text)
            && !self.parent_is_text_block(p.block)
            && !self.first_in_quote(p.block)
        {
            let us = self.units();
            if let Some(i) = self.unit_index(&us, p.block)
                && i > 0
                && us[i - 1].id == TITLE
                && us[i].scope.is_none()
            {
                if block.text.is_empty()
                    && block.children.is_empty()
                    && let Some(next) = us
                        .get(i + 1)
                        .filter(|u| u.text && u.scope == us[i].scope && u.id != TITLE)
                {
                    let next = next.id;
                    self.checkpoint(EditKind::Other);
                    self.break_coalescing();
                    self.remove_subtree(p.block);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(next, 0));
                }
                return;
            }
        }
        // A heading that ends a folded section stays: without its `#`s it would be folded in.
        // The caret goes to the fold's title, and an empty one with nothing under it goes too.
        if self.fold_ended_by(p.block).is_some() {
            let us = self.units();
            let Some(title) = self
                .unit_index(&us, p.block)
                .and_then(|i| us.get(i.checked_sub(1)?))
                .map(|u| u.id)
            else {
                return;
            };
            if block.text.is_empty() && !self.holds_out_of_fold(p.block) {
                self.checkpoint(EditKind::Other);
                self.break_coalescing();
                self.remove_subtree(p.block);
                self.normalize();
            }
            self.sel = Selection::caret(Pos::new(title, self.len_of(title)));
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        match block.kind {
            BlockKind::Text => {}
            BlockKind::Code { .. } => {
                if block.text.is_empty()
                    && let Some(v) = self.block_mut(p.block)
                {
                    v.kind = BlockKind::Text;
                }
                return;
            }
            _ => {
                // Non-text block at offset 0 first degrades to a paragraph.
                let Some(b) = self.block_mut(p.block) else {
                    return;
                };
                b.kind = BlockKind::Text;
                return;
            }
        }
        // Indented paragraph: outdent.
        if self.parent_is_text_block(p.block) {
            self.outdent_one(p.block);
            return;
        }
        // First paragraph in a quote/callout: lift it out.
        if self.first_in_quote(p.block) {
            let Some(parent) = self.parent_of(p.block).map(|v| v.id) else {
                return;
            };
            let Some(b) = self.remove_subtree(p.block) else {
                return;
            };
            self.insert_before(parent, b);
            self.normalize();
            return;
        }
        self.merge_into_previous(p.block);
    }

    fn first_in_quote(&self, id: BlockId) -> bool {
        self.parent_of(id).is_some_and(|q| {
            matches!(q.kind, BlockKind::Quote | BlockKind::Callout { .. })
                && q.children.first().map(|c| c.id) == Some(id)
        })
    }

    /// Carries an Enter seam record across a Core replacement (the Editor
    /// swaps Cores on peer sync, external adoption and history picks).
    /// A valid incoming seam wins; otherwise the outgoing seam is inherited
    /// when both halves still exist adjacently with exactly the recorded
    /// texts. Fresh parses have new block ids, so there the pair is matched
    /// by exact full-block texts and accepted only when that adjacent pair
    /// occurs exactly once; ambiguity or any mismatch drops the record
    /// rather than risk restoring spaces under the wrong blocks.
    pub fn carry_split_seam_from(&mut self, old: &Core) {
        if self.split_seam.is_none() && old.split_seam.is_none() {
            return;
        }
        let halves_match = |core: &Core, first: BlockId, second: BlockId, seam: &SplitSeam| {
            core.units()
                .windows(2)
                .any(|w| matches!(w, [a, b] if a.id == first && b.id == second))
                && core.text_of(first).is_some_and(|t| t.text == seam.head)
                && core.text_of(second).is_some_and(|t| t.text == seam.tail)
        };
        if let Some(seam) = &self.split_seam {
            if halves_match(self, seam.first, seam.second, seam) {
                return;
            }
            self.split_seam = None;
        }
        let Some(seam) = old.split_seam.clone() else {
            return;
        };
        if self.text_of(seam.first).is_some() || self.text_of(seam.second).is_some() {
            // The original pair (or one half of it) survived the swap: accept
            // only the intact pair here, never search elsewhere.
            if halves_match(self, seam.first, seam.second, &seam) {
                self.split_seam = Some(seam);
            }
            return;
        }
        let units = self.units();
        let mut found: Option<(BlockId, BlockId)> = None;
        let mut count = 0usize;
        for w in units.windows(2) {
            let [a, b] = w else { continue };
            if self.text_of(a.id).is_some_and(|t| t.text == seam.head)
                && self.text_of(b.id).is_some_and(|t| t.text == seam.tail)
            {
                count += 1;
                found = Some((a.id, b.id));
            }
        }
        if count == 1
            && let Some((first, second)) = found
        {
            self.split_seam = Some(SplitSeam {
                first,
                second,
                ..seam
            });
        }
    }

    fn merge_into_previous(&mut self, id: BlockId) {
        let us = self.units();
        let Some(i) = self.unit_index(&us, id) else {
            return;
        };
        if i == 0 {
            return;
        }
        let cur = us[i];
        let prev = us[i - 1];
        // Backspace never leaves a cell. An empty first line goes
        // when a paragraph follows it in the cell, which takes the caret.
        // Once the cell is empty the table gets selected, so holding
        // Backspace inside it ends up removing the table.
        if let Some(mut p) = self.path(id)
            && let Some(&Seg::Cell(r, c, 0)) = p.last()
        {
            if self.len_of(id) == 0
                && self
                    .block(id)
                    .is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
            {
                let table = self.table_scope_at(&p);
                if let Some(seg) = p.last_mut() {
                    *seg = Seg::Cell(r, c, 1);
                }
                match block_at(&self.doc.blocks, &p).map(|b| (b.id, b.kind.has_text())) {
                    Some((next, true)) => {
                        self.remove_subtree(id);
                        self.normalize();
                        self.sel = Selection::caret(Pos::new(next, 0));
                    }
                    Some(_) => {}
                    None => {
                        if let Some(t) = table {
                            self.select_block(t);
                        }
                    }
                }
            }
            return;
        }
        if prev.scope != cur.scope {
            // Previous unit is a cell of a table right before this block:
            // an empty paragraph disappears, then the table gets selected so
            // the next Backspace removes it.
            if let Some(t) = self.enclosing_table_in(prev.id, cur.scope) {
                if self.len_of(id) == 0
                    && self
                        .block(id)
                        .is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
                {
                    self.remove_subtree(id);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(prev.id, self.len_of(prev.id)));
                } else {
                    self.sel = Selection::caret(Pos::new(id, 0));
                }
                self.select_block(t);
            }
            return;
        }
        if !prev.text {
            // Previous is atomic (divider, image...): an empty paragraph just
            // disappears, otherwise the atomic block is removed.
            if self.len_of(id) == 0 && self.block(id).is_some_and(|b| b.children.is_empty()) {
                self.remove_subtree(id);
                self.normalize();
                self.sel = Selection::caret(Pos::new(prev.id, 0));
            } else {
                self.remove_subtree(prev.id);
                self.normalize();
                self.sel = Selection::caret(Pos::new(id, 0));
            }
            return;
        }
        let text = self.text_of(id).cloned().unwrap_or_default();
        // Text never joins code, nor the title when something would be lost: the caret moves.
        if self.is_code(prev.id) || !self.joins_whole(prev.id, Pos::new(id, 0), &text) {
            self.sel = Selection::caret(Pos::new(prev.id, self.len_of(prev.id)));
            return;
        }
        // Into the title (backspace_to_title) only plain text on one line goes (C07-08).
        let text = if prev.id == TITLE {
            title_text(&text)
        } else {
            text
        };
        // Verbatim join, except the `enter` seam record: merging the exact
        // halves a split left restores the spaces it trimmed, and the caret
        // lands where it was before the split (after the restored head
        // spaces). Anything else (an authored paragraph, a code block's
        // indent) joins as written.
        let seam_applied = match &self.split_seam {
            Some(s)
                if s.first == prev.id
                    && s.second == id
                    && self.text_of(prev.id).is_some_and(|t| t.text == s.head)
                    && self.text_of(id).is_some_and(|t| t.text == s.tail) =>
            {
                Some((s.spaces.clone(), s.caret))
            }
            _ => None,
        };
        if seam_applied.is_some() {
            self.split_seam = None;
        }
        // Joined into a fold's title, its children stay in sight, below the fold.
        let toggle = self.folded_toggle_titled(prev.id);
        let kids = self
            .block_mut(id)
            .map(|b| std::mem::take(&mut b.children))
            .unwrap_or_default();
        let Some(pt) = self.text_mut(prev.id) else {
            return;
        };
        let at = pt.len() + seam_applied.as_ref().map_or(0, |(_, caret)| *caret);
        if let Some((spaces, _)) = &seam_applied
            && !spaces.is_empty()
        {
            let sp = RichText::plain(spaces);
            pt.append(&sp);
        }
        pt.append(&text);
        self.remove_subtree(id);
        let below = toggle.unwrap_or_else(|| self.fold_end(prev.id));
        match self.block_mut(prev.id) {
            Some(pb) if pb.kind.nests() && !pb.folded && toggle.is_none() => {
                pb.children.extend(kids)
            }
            _ => self.insert_all_after(below, kids),
        }
        self.normalize();
        self.sel = Selection::caret(Pos::new(prev.id, at));
    }

    /// Forward delete.
    pub fn delete_forward(&mut self) {
        if !self.extras.is_empty() {
            if self.multi_edit_ready() {
                self.delete_forward_at_selections();
                return;
            }
            self.extras.clear();
        }
        if !self.sel.is_collapsed() {
            self.checkpoint(EditKind::Delete);
            self.delete_selection_inner();
            return;
        }
        let p = self.sel.head;
        if self.clash_maybe.get()
            && let Some(span) = self
                .pair_spans()
                .into_iter()
                .find(|s| s.blocks.contains(&p.block))
        {
            self.checkpoint(EditKind::Delete);
            self.sel = Selection {
                anchor: span.start,
                head: span.end,
            };
            self.delete_selection_inner();
            return;
        }
        let Some(len) = self.text_of(p.block).map(|t| t.len()) else {
            self.checkpoint(EditKind::Other);
            self.delete_atomic(p.block);
            return;
        };
        if p.offset < len {
            let end = self
                .text_of(p.block)
                .map(|t| next_grapheme(&t.text, p.offset));
            if let Some(end) = end
                && self.range_touches_pair(p, Pos::new(p.block, end))
            {
                self.checkpoint(EditKind::Delete);
                self.sel = Selection {
                    anchor: p,
                    head: Pos::new(p.block, end),
                };
                self.delete_selection_inner();
                return;
            }
            self.checkpoint(EditKind::Delete);
            let Some(t) = self.text_mut(p.block) else {
                return;
            };
            let end = next_grapheme(&t.text, p.offset);
            t.replace(p.offset..end, &RichText::default());
            return;
        }
        // Delete at a block end whose next block is in a clash pair: delete
        // the whole pair instead of joining across it.
        if self.clash_maybe.get() {
            let us = self.units();
            if let Some(i) = self.unit_index(&us, p.block)
                && let Some(next) = us.get(i + 1).copied()
                && let Some(span) = self
                    .pair_spans()
                    .into_iter()
                    .find(|s| s.blocks.contains(&next.id) || s.blocks.contains(&p.block))
            {
                self.checkpoint(EditKind::Delete);
                self.sel = Selection {
                    anchor: span.start,
                    head: span.end,
                };
                self.delete_selection_inner();
                return;
            }
        }
        let us = self.units();
        let Some(i) = self.unit_index(&us, p.block) else {
            return;
        };
        let Some(next) = us.get(i + 1).copied() else {
            return;
        };
        if next.scope != us[i].scope {
            // A table follows: select it, so the next Delete removes it.
            if let Some(t) = self.enclosing_table_in(next.id, us[i].scope) {
                self.checkpoint(EditKind::Other);
                if p.block != TITLE
                    && len == 0
                    && self
                        .block(p.block)
                        .is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
                {
                    self.remove_subtree(p.block);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(next.id, 0));
                }
                self.select_block(t);
            }
            return;
        }
        // Nor does Delete pull the next cell in.
        if self
            .path(next.id)
            .is_some_and(|q| matches!(q.last(), Some(Seg::Cell(_, _, 0))))
        {
            return;
        }
        if next.text
            && (self.is_code(next.id)
                || self.is_code(p.block)
                || self.holds_out_of_fold(next.id)
                || self
                    .text_of(next.id)
                    .is_some_and(|t| !self.joins_whole(p.block, Pos::new(next.id, 0), t)))
        {
            return;
        }
        self.checkpoint(EditKind::Other);
        if !next.text {
            self.remove_subtree(next.id);
            self.normalize();
            self.sel = Selection::caret(p);
            return;
        }
        self.merge_into_previous(next.id);
        self.sel = Selection::caret(p);
    }

    /// Delete to start of the visual line is GUI-dependent; this deletes to block start.
    pub fn delete_to_start(&mut self) {
        let p = self.sel.head;
        if self.sel.is_collapsed() && p.offset > 0 {
            self.sel.anchor = Pos::new(p.block, 0);
        }
        self.backspace();
    }

    pub fn delete_word_back(&mut self) {
        let p = self.sel.head;
        if self.sel.is_collapsed() && p.offset > 0 {
            let Some(t) = self.text_of(p.block).map(|v| &v.text) else {
                return;
            };
            self.sel.anchor = Pos::new(p.block, prev_word(t, p.offset));
        }
        self.backspace();
    }

    // ---- indentation

    /// Blocks touched by the selection that are "top-most" (no ancestor also selected).
    pub fn selected_blocks(&self) -> Vec<BlockId> {
        self.selected_blocks_in(self.sel, &self.units())
    }

    /// [`Self::selected_blocks`] for a selection other than the primary one
    /// (the move preview reads the source it was handed, not the caret's).
    fn selected_blocks_in(&self, sel: Selection, us: &[Unit]) -> Vec<BlockId> {
        if self.block_sel.is_some() {
            return self.block_sel_ids();
        }
        if self.cell_sel.is_some() {
            return self.cell_blocks();
        }
        let (s, e) = self.ordered_points(sel.anchor, sel.head, us);
        let si = self.unit_index(us, s.block).unwrap_or(0);
        let ei = self.unit_index(us, e.block).unwrap_or(0);
        let ids: Vec<BlockId> = us[si..=ei]
            .iter()
            .map(|u| u.id)
            .filter(|id| *id != TITLE)
            .collect();
        self.topmost_in(&ids, &path_index(&self.doc.blocks))
    }

    pub fn indent(&mut self) {
        let ids = self.selected_blocks();
        // A press that moves nothing opens no undo step and leaves the note
        // clean (C07-03). Indenting one block never makes a later one
        // indentable that was not, so checking the current tree is enough.
        if !ids.iter().any(|id| self.can_indent(*id)) {
            return;
        }
        self.checkpoint(EditKind::Other);
        for id in ids {
            self.indent_one(id);
        }
    }

    /// Whether Tab would nest `id` under its previous sibling.
    pub fn can_indent(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(&last) = p.last() else {
            return false;
        };
        let i = seg_index(last);
        if i == 0 {
            return false;
        }
        let mut prev_path = p.clone();
        if let Some(seg) = prev_path.last_mut() {
            *seg = with_index(last, i - 1);
        }
        let Some(prev) = block_at(&self.doc.blocks, &prev_path) else {
            return false;
        };
        let can_parent = prev.kind.nests();
        let Some(me) = block_at(&self.doc.blocks, &p) else {
            return false;
        };
        can_parent
            && !matches!(me.kind, BlockKind::Column { .. })
            && nest_depth(&p) < MAX_NEST_DEPTH
    }

    /// Whether Shift+Tab would lift `id` out of its parent.
    pub fn can_outdent(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(pp) = parent_path(&p) else {
            return false;
        };
        let Some(parent) = block_at(&self.doc.blocks, pp) else {
            return false;
        };
        parent.kind.has_text() && !matches!(p.last(), Some(Seg::Cell(..)))
    }

    fn indent_one(&mut self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(&last) = p.last() else {
            return false;
        };
        let i = seg_index(last);
        if i == 0 {
            return false;
        }
        let mut prev_path = p.clone();
        if let Some(seg) = prev_path.last_mut() {
            *seg = with_index(last, i - 1);
        }
        let Some(prev) = block_at(&self.doc.blocks, &prev_path) else {
            return false;
        };
        // Nestable parents: text, headings and the list kinds.
        let can_parent = matches!(
            prev.kind,
            BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
        );
        let Some(me) = block_at(&self.doc.blocks, &p) else {
            return false;
        };
        if !can_parent
            || matches!(me.kind, BlockKind::Column { .. })
            || nest_depth(&p) >= MAX_NEST_DEPTH
        {
            return false;
        }
        let Some(b) = self.remove_subtree(id) else {
            return false;
        };
        let Some(prev) = block_at_mut(&mut self.doc.blocks, &prev_path) else {
            return false;
        };
        prev.children.push(b);
        true
    }

    pub fn outdent(&mut self) {
        let ids = self.selected_blocks();
        // As in indent: nothing to lift, no undo step (C07-03).
        if !ids.iter().any(|id| self.can_outdent(*id)) {
            return;
        }
        self.checkpoint(EditKind::Other);
        for id in ids.into_iter().rev() {
            self.outdent_one(id);
        }
    }

    /// Move a nested block after its parent; following siblings become its children.
    fn outdent_one(&mut self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(pp) = parent_path(&p) else {
            return false;
        };
        let Some(parent) = block_at(&self.doc.blocks, pp) else {
            return false;
        };
        if !parent.kind.has_text() || matches!(p.last(), Some(Seg::Cell(..))) {
            return false;
        }
        let parent_id = parent.id;
        let Some(&last) = p.last() else {
            return false;
        };
        let i = seg_index(last);
        let Some(pb) = block_at_mut(&mut self.doc.blocks, pp) else {
            return false;
        };
        let mut b = pb.children.remove(i);
        let following: Vec<Block> = pb.children.drain(i..).collect();
        // They stay below it: as its children, or after it when it can't hold any (code) or
        // is folded over its own.
        let id = b.id;
        if b.kind.nests() && !b.folded {
            b.children.extend(following);
            self.insert_after(parent_id, b);
        } else {
            self.insert_after(parent_id, b);
            self.insert_all_after(id, following);
        }
        true
    }

    /// Numbering is scoped to siblings, including lists inside cells and containers.
    pub fn ordered_number_options(&self, id: BlockId) -> Option<(u32, Option<u32>)> {
        let path = self.path(id)?;
        let (list, i) = siblings_at(&self.doc.blocks, &path)?;
        if !matches!(list[i].kind, BlockKind::Ordered { .. }) {
            return None;
        }
        let previous = (0..i)
            .rev()
            .find(|j| matches!(list[*j].kind, BlockKind::Ordered { .. }));
        Some((
            ordered_number(list, i),
            previous.map(|j| ordered_number(list, j).saturating_add(1)),
        ))
    }

    pub fn set_ordered_number(&mut self, id: BlockId, value: u32, continue_previous: bool) {
        if value == 0 || self.ordered_number_options(id).is_none() {
            return;
        }
        let seq = if continue_previous {
            let Some(path) = self.path(id) else { return };
            let Some((list, i)) = siblings_at(&self.doc.blocks, &path) else {
                return;
            };
            if i > 0 && matches!(list[i - 1].kind, BlockKind::Ordered { .. }) {
                None
            } else {
                Some(value)
            }
        } else {
            Some(value)
        };
        self.checkpoint(EditKind::Other);
        if let Some(b) = self.block_mut(id) {
            b.kind = BlockKind::Ordered { seq };
        }
        self.break_coalescing();
    }

    // ---- block kind changes

    pub fn turn_into(&mut self, ids: &[BlockId], kind: BlockKind) {
        let ids: Vec<BlockId> = ids.iter().copied().filter(|id| *id != TITLE).collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if matches!(kind, BlockKind::Quote | BlockKind::Callout { .. }) {
            self.wrap_blocks(&ids, kind);
        } else {
            for id in &ids {
                self.turn_one(*id, kind.clone());
            }
        }
        self.normalize();
        self.fix_selection();
    }

    /// Keyboard turn-into toggles: when every target already has the kind,
    /// it goes back to plain text (or leaves the quote).
    pub fn toggle_turn_into(&mut self, ids: &[BlockId], kind: BlockKind) {
        let same = |k: &BlockKind| match (k, &kind) {
            (BlockKind::Heading { level: a, .. }, BlockKind::Heading { level: b, .. }) => a == b,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        };
        let already = !ids.is_empty()
            && ids.iter().all(|id| match kind {
                BlockKind::Quote => self
                    .parent_of(*id)
                    .is_some_and(|p| matches!(p.kind, BlockKind::Quote)),
                _ => self.kind_of(*id).is_some_and(same),
            });
        if !already {
            self.turn_into(ids, kind);
        } else if matches!(kind, BlockKind::Quote) {
            self.checkpoint(EditKind::Other);
            for id in ids {
                self.lift_out_of_container(*id);
            }
            self.normalize();
            self.fix_selection();
        } else {
            self.turn_into(ids, BlockKind::Text);
        }
    }

    /// Move a container's children out in place of it.
    pub fn unwrap_container(&mut self, children: &[BlockId]) {
        self.checkpoint(EditKind::Other);
        for c in children {
            self.lift_out_of_container(*c);
        }
        self.normalize();
        self.fix_selection();
    }

    /// Wrap runs of adjacent sibling blocks into one quote / callout each.
    fn wrap_blocks(&mut self, ids: &[BlockId], kind: BlockKind) {
        let disc = std::mem::discriminant(&kind);
        // Blocks already inside the same kind of container stay put.
        let ids: Vec<BlockId> = ids
            .iter()
            .copied()
            .filter(|id| {
                !self
                    .parent_of(*id)
                    .is_some_and(|p| std::mem::discriminant(&p.kind) == disc)
            })
            .filter(|id| {
                !(disc == std::mem::discriminant(&BlockKind::Quote)
                    && self
                        .kind_of(*id)
                        .is_some_and(|k| matches!(k, BlockKind::Quote | BlockKind::Table(_))))
            })
            .collect();
        let mut groups: Vec<Vec<BlockId>> = vec![];
        let mut last: Option<Path> = None;
        for id in ids {
            let Some(p) = self.path(id) else { continue };
            let adjacent = last.as_ref().is_some_and(|l| {
                l.len() == p.len()
                    && l[..l.len() - 1] == p[..p.len() - 1]
                    // (the next in the same list: a table's next cell is another)
                    && matches!((l.last(), p.last()), (Some(&a), Some(&b)) if with_index(a, seg_index(a) + 1) == b)
            });
            match groups.last_mut() {
                Some(g) if adjacent => g.push(id),
                _ => groups.push(vec![id]),
            }
            last = Some(p);
        }
        for g in groups {
            let Some(p) = self.path(g[0]) else {
                return;
            };
            let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) else {
                return;
            };
            let inner: Vec<Block> = list.drain(i..i + g.len()).collect();
            list.insert(
                i,
                Block::new(kind.clone(), RichText::default())
                    .with_children(inner)
                    .shown_open(),
            );
        }
    }

    /// Move a block out of its quote / callout, splitting the container when
    /// the block sits in the middle.
    fn lift_out_of_container(&mut self, id: BlockId) {
        let Some(parent) = self.parent_of(id).cloned() else {
            return;
        };
        if !matches!(parent.kind, BlockKind::Quote | BlockKind::Callout { .. }) {
            return;
        }
        let Some(i) = parent.children.iter().position(|c| c.id == id) else {
            return;
        };
        let Some(pp) = self.path(parent.id) else {
            return;
        };
        let Some((list, k)) = container_mut(&mut self.doc.blocks, &pp) else {
            return;
        };
        let mut before = list.remove(k);
        let kind = before.kind.clone();
        let mut after_kids = before.children.split_off(i);
        let me = after_kids.remove(0);
        let mut at = k;
        if !before.children.is_empty() {
            list.insert(at, before);
            at += 1;
        }
        list.insert(at, me);
        if !after_kids.is_empty() {
            let mut rest = Block::new(kind, RichText::default());
            rest.children = after_kids;
            list.insert(at + 1, rest);
        }
    }

    fn turn_one(&mut self, id: BlockId, kind: BlockKind) {
        if id == TITLE {
            return;
        }
        match kind {
            BlockKind::Quote | BlockKind::Callout { .. } => {
                // Already inside such a container? Then nothing to do.
                if self.parent_of(id).is_some_and(|p| {
                    std::mem::discriminant(&p.kind) == std::mem::discriminant(&kind)
                }) {
                    return;
                }
                let Some(p) = self.path(id) else { return };
                let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) else {
                    return;
                };
                let inner = list.remove(i);
                let wrapper = Block::new(kind, RichText::default()).with_children(vec![inner]);
                list.insert(i, wrapper);
            }
            k => {
                if matches!(k, BlockKind::Code { .. }) {
                    self.words_only(id);
                }
                // Turning a block inside a quote/callout into plain text keeps it there.
                let Some(b) = self.block_mut(id) else { return };
                if !b.kind.has_text() {
                    return;
                }
                // A folded heading hides its section, a code block its code, any other fold just the
                // children: drop the fold rather than hide or reveal something else.
                if b.is_toggle()
                    || matches!(k, BlockKind::Callout { .. })
                    || matches!(b.kind, BlockKind::Heading { .. })
                        != matches!(k, BlockKind::Heading { .. })
                    || matches!(b.kind, BlockKind::Code { .. })
                        != matches!(k, BlockKind::Code { .. })
                {
                    b.folded = false;
                }
                // Headings, lists and text can all hold children, so the
                // subtree stays attached; a code block can't, its children follow it instead.
                b.kind = k;
                if !b.kind.nests() {
                    let kids = std::mem::take(&mut b.children);
                    self.insert_all_after(id, kids);
                }
            }
        }
    }

    /// `t` as a code block holds it: words only, with what each chip and link says written
    /// out ([`crate::markdown::plain_words`]).
    fn code_words(&self, t: &RichText) -> String {
        let mut address = |k: &InlineKind| self.address(k);
        crate::markdown::plain_words(t, crate::markdown::Spelled::Held(&mut address))
    }

    fn address(&self, k: &InlineKind) -> Option<String> {
        self.address_of
            .as_ref()
            .and_then(|f| f(k))
            .or_else(|| match k {
                InlineKind::File(f) if !f.src.is_empty() => Some(f.src.replace(' ', "%20")),
                _ => None,
            })
    }

    /// The words of block `id` become those a code block holds, the caret staying by its word.
    fn words_only(&mut self, id: BlockId) {
        let Some(t) = self.text_of(id).filter(|_| !self.is_code(id)) else {
            return;
        };
        let words = self.code_words(t);
        let at = |p: Pos| {
            if p.block != id {
                return p;
            }
            let head = t.slice(0..t.text.floor_char_boundary(p.offset));
            let offset = words.floor_char_boundary(self.code_words(&head).len());
            Pos::new(id, offset)
        };
        let sel = Selection {
            anchor: at(self.sel.anchor),
            head: at(self.sel.head),
        };
        if let Some(b) = self.block_mut(id).filter(|b| b.kind.has_text()) {
            b.text = RichText::plain(words);
            self.sel = sel;
        }
    }

    /// `blocks` pasted into code: their words as lines, two spaces per nesting level, a
    /// picture, file or divider as its Markdown line. Also returns the blocks Markdown has no
    /// line for (a countdown and the like), which stay blocks.
    pub(crate) fn code_lines_of(&self, blocks: &[Block]) -> (String, Vec<Block>) {
        fn flat(
            core: &Core,
            blocks: &[Block],
            depth: usize,
            out: &mut Vec<String>,
            kept: &mut Vec<Block>,
        ) {
            let link = |label: &str, src: &str| {
                let file = InlineKind::File(crate::model::FileBlock {
                    src_kind: "path".into(),
                    src: src.into(),
                    name: label.into(),
                    view: crate::model::FileView::Card,
                });
                match core.address(&file) {
                    Some(to) => format!("[{label}]({to})"),
                    None => label.to_owned(),
                }
            };
            for b in blocks {
                let words = match &b.kind {
                    k if k.has_text() => Some(core.code_words(&b.text)),
                    BlockKind::Image { src, caption, .. } => Some(format!(
                        "!{}",
                        link(caption.as_deref().unwrap_or_default(), src)
                    )),
                    BlockKind::File(f) => Some(link(&f.name, &f.src)),
                    BlockKind::Divider => Some("---".into()),
                    BlockKind::Table(t) => {
                        for (_, _, c) in t.cells() {
                            flat(core, &c.blocks, depth, out, kept);
                        }
                        None
                    }
                    k if k.is_container() => None,
                    _ => {
                        kept.push(Block {
                            children: vec![],
                            ..b.clone()
                        });
                        None
                    }
                };
                for line in words.iter().flat_map(|w| w.split('\n')) {
                    out.push(format!("{}{line}", "  ".repeat(depth)));
                }
                let nested = b.kind.has_text() && !b.kind.is_container();
                flat(core, &b.children, depth + nested as usize, out, kept);
            }
        }
        let (mut lines, mut kept) = (vec![], vec![]);
        flat(self, blocks, 0, &mut lines, &mut kept);
        (lines.join("\n"), kept)
    }

    pub fn set_align(&mut self, ids: &[BlockId], align: Align) {
        self.checkpoint(EditKind::Other);
        for id in ids {
            if let Some(b) = self.block_mut(*id) {
                b.align = align;
            }
        }
    }

    pub fn set_block_bg(&mut self, ids: &[BlockId], bg: Option<ColorName>) {
        self.checkpoint(EditKind::Other);
        for id in ids {
            if let Some(b) = self.block_mut(*id)
                && b.kind.takes_bg()
            {
                b.bg = bg.clone();
            }
        }
    }

    pub fn toggle_todo(&mut self, id: BlockId) {
        self.checkpoint(EditKind::Other);
        if let Some(b) = self.block_mut(id)
            && let BlockKind::Todo { done } = &mut b.kind
        {
            *done = !*done;
        }
    }

    /// What folds: headings always; paragraphs with children; list
    /// and todo items with children (or still marked folded). Never inside a
    /// table or a callout.
    pub fn can_fold(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        if p.iter().any(|s| matches!(s, Seg::Cell(..)))
            || (1..p.len()).any(|k| {
                block_at(&self.doc.blocks, &p[..k])
                    .is_some_and(|a| matches!(a.kind, BlockKind::Callout { .. }))
            })
        {
            return false;
        }
        let Some(b) = block_at(&self.doc.blocks, &p) else {
            return false;
        };
        match b.kind {
            BlockKind::Heading { .. } => true,
            BlockKind::Text => !b.children.is_empty(),
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                !b.children.is_empty() || b.folded
            }
            _ => false,
        }
    }

    /// Whether folding `id` would put anything out of sight: what is nested under it, or, for a
    /// heading, the lines after it up to the next heading of its level or higher.
    pub fn hides_lines(&self, id: BlockId) -> bool {
        if !self.can_fold(id) {
            return false;
        }
        let Some(path) = self.path(id) else {
            return false;
        };
        let Some((list, i)) = siblings_at(&self.doc.blocks, &path) else {
            return false;
        };
        let Some(b) = list.get(i) else {
            return false;
        };
        let BlockKind::Heading { level, .. } = b.kind else {
            return !b.children.is_empty();
        };
        !b.children.is_empty()
            || list.get(i + 1).is_some_and(
                |n| !matches!(n.kind, BlockKind::Heading { level: l, .. } if l <= level),
            )
    }

    /// Whether [`Core::undo`] has a step to take back.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// `folded` is part of the document (a single transaction).
    pub fn toggle_fold(&mut self, id: BlockId) {
        let reach = self.selection_reach();
        self.generation += 1;
        self.dirty = true;
        if let Some(b) = self.block_mut(id) {
            b.folded = !b.folded;
        }
        self.leave_folds(&reach);
    }

    /// Folds or opens a code block (saved like any fold, outside the edit
    /// history). A caret inside the code it hides leaves for the line above.
    /// Returns whether anything changed.
    pub fn set_code_folded(&mut self, id: BlockId, folded: bool) -> bool {
        if !self
            .block(id)
            .is_some_and(|b| matches!(b.kind, BlockKind::Code { .. }) && b.folded != folded)
        {
            return false;
        }
        let reach = self.selection_reach();
        let Some(b) = self.block_mut(id) else {
            return false;
        };
        b.folded = folded;
        self.generation += 1;
        self.dirty = true;
        self.leave_folds(&reach);
        true
    }

    /// Folds or opens a toggle: the view only, the file keeps its sign. A caret inside what
    /// folds leaves for the toggle's title line. Returns whether `id` is a toggle.
    pub fn toggle_callout(&mut self, id: BlockId) -> bool {
        if !self.block(id).is_some_and(Block::is_toggle) {
            return false;
        }
        let reach = self.selection_reach();
        let Some(b) = self.block_mut(id) else {
            return false;
        };
        b.folded = !b.folded;
        self.leave_folds(&reach);
        true
    }

    /// Opens the folded toggles that hide `id`: the caret or a jump went in. A toggle's title
    /// line is in sight folded, so it opens nothing. The view only. Returns whether one opened.
    pub fn open_toggles_around(&mut self, id: BlockId) -> bool {
        self.open_toggles(id, false)
    }

    /// [`Self::open_toggles_around`]; `under`: a selection goes on past `id`, so it also takes in
    /// what a toggle titled by it has folded away.
    fn open_toggles(&mut self, id: BlockId, under: bool) -> bool {
        let Some(p) = self.path(id) else { return false };
        let mut opened = false;
        for n in 1..p.len() {
            if let Some(a) = block_at_mut(&mut self.doc.blocks, &p[..n])
                && a.is_toggle()
                && a.is_folded()
                && (under || !on_title_line(a, &p, n))
            {
                a.folded = !a.folded;
                opened = true;
            }
        }
        if opened {
            self.generation += 1;
        }
        opened
    }

    /// [`Self::open_toggles_around`] for the caret, or for every line a text selection covers,
    /// so nothing is copied, typed over or cut while folded away. A block selection takes its
    /// blocks whole and opens nothing.
    pub fn open_toggles_at_selection(&mut self) -> bool {
        if self.block_sel.is_some() {
            return false;
        }
        if self.sel.is_collapsed() {
            return self.open_toggles_around(self.sel.head.block);
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        let at = |id| us.iter().position(|u| u.id == id);
        let ids: Vec<BlockId> = match (at(s.block), at(e.block)) {
            (Some(a), Some(b)) if a <= b => us[a..=b].iter().map(|u| u.id).collect(),
            _ => vec![self.sel.anchor.block, self.sel.head.block],
        };
        let last = ids.len() - 1;
        ids.into_iter().enumerate().fold(false, |opened, (i, id)| {
            self.open_toggles(id, i < last) | opened
        })
    }

    /// The blocks in sight that keep the caret out: the hidden ones and code folded away.
    fn caret_shown(&self) -> HashSet<BlockId> {
        let mut shown: HashSet<BlockId> = self.block_order(true).into_iter().collect();
        shown.retain(|&id| {
            !self
                .block(id)
                .is_some_and(|b| b.folded && matches!(b.kind, BlockKind::Code { .. }))
        });
        shown
    }

    /// What a text selection takes in from its start to its end, in sight now: what
    /// [`Self::leave_folds`] watches while folds change under it. Empty for a caret, and for a
    /// block selection, which takes its blocks whole.
    pub fn selection_reach(&self) -> Vec<BlockId> {
        let (a, b) = (self.sel.anchor.block, self.sel.head.block);
        if self.block_sel.is_some() || a == b {
            return vec![];
        }
        let order = self.block_order(false);
        let at = |id: BlockId| {
            if id == TITLE {
                Some(0)
            } else {
                order.iter().position(|&x| x == id)
            }
        };
        let (Some(a), Some(b)) = (at(a), at(b)) else {
            return vec![];
        };
        let shown = self.caret_shown();
        order[a.min(b)..=a.max(b)]
            .iter()
            .copied()
            .filter(|id| shown.contains(id))
            .collect()
    }

    /// The caret is never in a hidden block. For after folds changed under the selection (a
    /// fold here or in another window, undo, another document): an end that is hidden now, or
    /// any of `reach` ([`Self::selection_reach`], taken before), makes it a caret at the end of
    /// the line in sight above, which is the fold's title. Returns whether it moved.
    pub fn leave_folds(&mut self, reach: &[BlockId]) -> bool {
        let shown = self.caret_shown();
        let there = |id: BlockId| id != TITLE && self.block(id).is_some();
        let hidden = |id: BlockId| there(id) && !shown.contains(&id);
        let extras: Vec<Selection> = self
            .extras
            .iter()
            .filter(|s| !hidden(s.anchor.block) && !hidden(s.head.block))
            .copied()
            .collect();
        let mut lost: Vec<BlockId> = [self.sel.anchor.block, self.sel.head.block]
            .into_iter()
            .chain(reach.iter().copied())
            .filter(|&id| hidden(id))
            .collect();
        // A block selection takes a folded code block whole: only an end off the page counts.
        let mut off_page = vec![];
        if let Some(bs) = self.block_sel {
            let page = self.block_order(true);
            off_page.extend(
                [bs.anchor, bs.head]
                    .into_iter()
                    .filter(|&id| there(id) && !page.contains(&id)),
            );
        }
        if !off_page.is_empty() {
            self.block_sel = None;
            lost.extend(off_page);
        }
        if lost.is_empty() {
            self.extras = extras;
            return false;
        }
        let order = self.block_order(false);
        // The first of them in the note: its title is above everything it hides.
        let first = order.iter().position(|id| lost.contains(id)).unwrap_or(0);
        let title = order[..first]
            .iter()
            .rev()
            .copied()
            .find(|&id| shown.contains(&id) && self.text_of(id).is_some())
            .unwrap_or(TITLE);
        self.sel = Selection::caret(Pos::new(title, self.len_of(title)));
        self.cell_sel = None;
        self.extras.clear();
        self.expansions.clear();
        self.selection_history.clear();
        self.pending_marks = None;
        self.break_coalescing();
        true
    }

    /// The folded toggle whose title line `id` is.
    fn folded_toggle_titled(&self, id: BlockId) -> Option<BlockId> {
        self.parent_of(id)
            .filter(|t| {
                t.is_toggle() && t.is_folded() && t.children.first().is_some_and(|f| f.id == id)
            })
            .map(|t| t.id)
    }

    /// For a heading that ends a folded heading's section, the level that ends it: by its own
    /// `#`s alone is it in sight.
    fn fold_ended_by(&self, id: BlockId) -> Option<u8> {
        let p = self.path(id)?;
        let (list, i) = siblings_at(&self.doc.blocks, &p)?;
        if !matches!(list[i].kind, BlockKind::Heading { .. }) {
            return None;
        }
        let (mut stop, mut ended) = (u8::MAX, None);
        for b in list[..i].iter().rev() {
            if let BlockKind::Heading { level, .. } = b.kind
                && level < stop
            {
                if b.folded {
                    ended = Some(level);
                }
                stop = level;
            }
        }
        ended
    }

    /// Whether taking the heading `id` away would fold in what follows or hangs under it.
    fn holds_out_of_fold(&self, id: BlockId) -> bool {
        let Some(level) = self.fold_ended_by(id) else {
            return false;
        };
        let Some(p) = self.path(id) else { return false };
        let Some((list, i)) = siblings_at(&self.doc.blocks, &p) else {
            return false;
        };
        !list[i].children.is_empty()
            || list.get(i + 1).is_some_and(
                |n| !matches!(n.kind, BlockKind::Heading { level: l, .. } if l <= level),
            )
    }

    /// The last block a folded heading hides (itself when nothing is hidden),
    /// so content added "after" it lands below the folded section.
    pub fn fold_end(&self, id: BlockId) -> BlockId {
        let Some(b) = self.block(id) else { return id };
        let BlockKind::Heading { level, .. } = b.kind else {
            return id;
        };
        if !b.folded {
            return id;
        }
        let Some(p) = self.path(id) else { return id };
        let Some((list, i)) = siblings_at(&self.doc.blocks, &p) else {
            return id;
        };
        list[i + 1..]
            .iter()
            .take_while(|s| !matches!(s.kind, BlockKind::Heading { level: l, .. } if l <= level))
            .last()
            .map(|s| s.id)
            .unwrap_or(id)
    }

    /// Unfolds whatever hides `id`: folded ancestors, and folded headings
    /// above it in the same list.
    pub fn unfold_to(&mut self, id: BlockId) {
        self.generation += 1;
        // Fold state is saved with the document, so opening one is an edit.
        fn go(list: &mut [Block], id: BlockId, changed: &mut bool) {
            let Some(i) = list
                .iter()
                .position(|b| find_path(std::slice::from_ref(b), id).is_some())
            else {
                return;
            };
            loop {
                let mut hider: Option<(u8, usize)> = None;
                for (j, b) in list[..i].iter().enumerate() {
                    if let BlockKind::Heading { level, .. } = b.kind {
                        if hider.is_some_and(|(l, _)| level <= l) {
                            hider = None;
                        }
                        if hider.is_none() && b.folded {
                            hider = Some((level, j));
                        }
                    }
                }
                if let (Some((l, _)), BlockKind::Heading { level, .. }) = (hider, &list[i].kind)
                    && *level <= l
                {
                    hider = None;
                }
                match hider {
                    Some((_, j)) => {
                        list[j].folded = false;
                        *changed = true;
                    }
                    None => break,
                }
            }
            if list[i].id != id {
                let b = &mut list[i];
                if b.is_toggle() {
                    // the view only: nothing to save
                    if b.is_folded() {
                        b.folded = !b.folded;
                    }
                } else {
                    *changed |= b.folded;
                    b.folded = false;
                }
                go(&mut b.children, id, changed);
                if let BlockKind::Table(t) = &mut b.kind {
                    t.rows
                        .iter_mut()
                        .flatten()
                        .for_each(|cell| go(&mut cell.blocks, id, changed));
                }
            }
        }
        let mut changed = false;
        go(&mut self.doc.blocks, id, &mut changed);
        self.dirty |= changed;
    }

    /// Whether folding hides `id` (block_order's rule, without walking the
    /// whole document): a folded ancestor, or a folded heading above it or
    /// above an ancestor with no heading at its level or higher in between.
    pub fn is_hidden(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        for n in 1..=p.len() {
            let Some((list, i)) = siblings_at(&self.doc.blocks, &p[..n]) else {
                return false;
            };
            if n < p.len() {
                let a = &list[i];
                if a.is_toggle() {
                    if a.is_folded() && !on_title_line(a, &p, n) {
                        return true;
                    }
                } else if a.folded {
                    return true;
                }
            }
            let mut stop = match list[i].kind {
                BlockKind::Heading { level, .. } => level,
                _ => u8::MAX,
            };
            for b in list[..i].iter().rev() {
                if let BlockKind::Heading { level, .. } = b.kind
                    && level < stop
                {
                    if b.folded {
                        return true;
                    }
                    stop = level;
                }
            }
        }
        false
    }

    /// Unfolds whatever hides either end of the (block) selection, so no
    /// command leaves it out of sight (indenting under a folded section,
    /// lifting a folded heading out of its parent, ...).
    pub fn reveal_caret(&mut self) {
        let ends = match self.block_sel {
            Some(bs) => [bs.anchor, bs.head],
            None => [self.sel.anchor.block, self.sel.head.block],
        };
        for id in ends {
            if id != TITLE && self.is_hidden(id) {
                self.unfold_to(id);
            }
        }
    }

    /// Insert a new block after the caret block (or replace it when it's an
    /// empty paragraph), returning its id.
    pub fn insert_block(&mut self, b: Block) -> BlockId {
        self.checkpoint(EditKind::Other);
        let id = b.id;
        let at = self.sel.head.block;
        let replace = at != TITLE
            && self.block(at).is_some_and(|x| {
                matches!(x.kind, BlockKind::Text) && x.text.is_empty() && x.children.is_empty()
            });
        let slot = if replace { self.path(at) } else { None };
        match slot
            .as_ref()
            .and_then(|p| container_mut(&mut self.doc.blocks, p))
            .and_then(|(list, i)| list.get_mut(i))
        {
            Some(old) => *old = b,
            None => self.insert_after(at, b),
        }
        id
    }

    /// Make sure something editable follows `id` (used after inserting atomic blocks).
    pub fn ensure_paragraph_after(&mut self, id: BlockId) -> BlockId {
        let us = self.units();
        let i = self.unit_index(&us, id);
        if let Some(i) = i
            && let Some(n) = us.get(i + 1)
            && n.text
            && n.scope == us[i].scope
        {
            return n.id;
        }
        // For tables the next unit is a cell; check the block after the table instead.
        let b = Block::text("");
        let nid = b.id;
        self.insert_after(id, b);
        nid
    }

    /// A new empty paragraph right after `id` (undoable), returning its id.
    pub fn insert_paragraph_after(&mut self, id: BlockId) -> BlockId {
        self.checkpoint(EditKind::Other);
        let b = Block::text("");
        let nid = b.id;
        self.insert_after(id, b);
        nid
    }

    pub fn delete_block(&mut self, id: BlockId) {
        self.checkpoint(EditKind::Other);
        let us = self.units();
        let i = self.unit_index(&us, id).unwrap_or(0);
        self.remove_subtree(id);
        self.normalize();
        let us2 = self.units();
        let target = us2
            .get(i.min(us2.len() - 1).max(1))
            .or(us2.last())
            .map(|u| u.id)
            .unwrap_or(TITLE);
        self.sel = Selection::caret(Pos::new(target, 0));
    }

    /// Move block `id` before/after `target` (drag and drop).
    pub fn move_block(&mut self, id: BlockId, target: BlockId, after: bool) {
        if id == target {
            return;
        }
        // Can't drop a block inside itself.
        if let (Some(p), Some(t)) = (self.path(id), self.path(target))
            && t.starts_with(&p)
        {
            return;
        }
        self.checkpoint(EditKind::Other);
        let Some(b) = self.remove_subtree(id) else {
            return;
        };
        if after {
            self.insert_after(target, b)
        } else {
            self.insert_before(target, b)
        }
        self.normalize();
        self.fix_selection();
    }

    /// Drag and drop: move `ids` (top-most blocks, document order) next to
    /// `target` or in as its first children. False when nothing would change.
    pub fn move_blocks(&mut self, ids: &[BlockId], target: BlockId, place: DropPlace) -> bool {
        let Some(tp) = self.path(target) else {
            return false;
        };
        if ids
            .iter()
            .any(|id| self.path(*id).is_none_or(|p| tp.starts_with(&p)))
        {
            return false;
        }
        if place == DropPlace::FirstChild && !self.holds_dropped(target) {
            return false;
        }
        let before = self.doc.blocks.clone();
        let blocks: Vec<Block> = ids
            .iter()
            .filter_map(|id| self.remove_subtree(*id))
            .collect();
        let first = blocks.first().map(|b| b.id);
        match place {
            DropPlace::Before => blocks
                .into_iter()
                .for_each(|b| self.insert_before(target, b)),
            DropPlace::After => self.insert_all_after(target, blocks),
            DropPlace::FirstChild => {
                if let Some(t) = self.block_mut(target) {
                    t.children.splice(0..0, blocks);
                }
            }
        }
        if self.doc.blocks == before || first.is_none() {
            self.doc.blocks = before;
            return false;
        }
        let after = std::mem::replace(&mut self.doc.blocks, before);
        self.checkpoint(EditKind::Other);
        self.doc.blocks = after;
        self.normalize();
        self.fix_selection();
        // A selection reaching into the moved blocks may now cross into or out of a table.
        let us = self.units();
        let scope = |id| us.iter().find(|u| u.id == id).map(|u| u.scope);
        if scope(self.sel.anchor.block) != scope(self.sel.head.block) {
            self.sel = Selection::caret(self.sel.head);
        }
        true
    }

    /// Only text blocks and the containers a drop can open hold children.
    fn holds_dropped(&self, id: BlockId) -> bool {
        self.kind_of(id).is_some_and(|k| {
            k.nests()
                || matches!(
                    k,
                    BlockKind::Quote | BlockKind::Callout { .. } | BlockKind::Column { .. }
                )
        })
    }

    /// Side drops accept a single image and a root image or an existing grid column.
    pub fn can_move_image_beside(&self, image: BlockId, target: BlockId) -> bool {
        if image == target
            || !matches!(self.kind_of(image), Some(BlockKind::Image { .. }))
            || !matches!(self.kind_of(target), Some(BlockKind::Image { .. }))
        {
            return false;
        }
        match self.parent_of(target) {
            None => true,
            Some(col) if matches!(col.kind, BlockKind::Column { .. }) => {
                self.parent_of(col.id).is_some_and(|grid| {
                    matches!(grid.kind, BlockKind::Grid) && grid.children.len() < MAX_COLUMNS
                })
            }
            _ => false,
        }
    }

    /// Move an image to a neighbouring column, creating a grid when needed.
    /// The image id, dimensions and caption survive, and the entire move undoes once.
    pub fn move_image_beside(&mut self, image: BlockId, target: BlockId, before: bool) -> bool {
        if !self.can_move_image_beside(image, target) {
            return false;
        }
        let column = self.parent_of(target).map(|b| b.id);
        let grid = column.and_then(|col| self.parent_of(col).map(|b| b.id));
        self.checkpoint(EditKind::Other);
        let Some(moved) = self.remove_subtree(image) else {
            return false;
        };
        let new_column = Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default())
            .with_children(vec![moved]);
        if let (Some(grid), Some(column)) = (grid, column) {
            let Some(g) = self.block_mut(grid) else {
                return false;
            };
            let Some(at) = g
                .children
                .iter()
                .position(|c| c.id == column)
                .map(|v| v + usize::from(!before))
            else {
                return false;
            };
            let ratio = 1. / (g.children.len() as f32 + 1.);
            for col in &mut g.children {
                if let BlockKind::Column { ratio: r } = &mut col.kind {
                    *r *= 1. - ratio;
                }
            }
            let mut new_column = new_column;
            new_column.kind = BlockKind::Column { ratio };
            g.children.insert(at, new_column);
        } else {
            let grid = Block::new(BlockKind::Grid, RichText::default());
            let Some(slot) = self.block_mut(target) else {
                return false;
            };
            let original = std::mem::replace(slot, grid);
            let old_column = Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default())
                .with_children(vec![original]);
            slot.children = if before {
                vec![new_column, old_column]
            } else {
                vec![old_column, new_column]
            };
        }
        self.normalize();
        self.clear_block_sel();
        self.cell_sel = None;
        self.sel = Selection::caret(Pos::new(image, 0));
        self.fix_selection();
        true
    }

    /// New blocks (dropped files) placed relative to `target`, as one edit; into one
    /// that holds no children (a picture, code), after it.
    pub fn insert_blocks_at(&mut self, blocks: Vec<Block>, target: BlockId, place: DropPlace) {
        if blocks.is_empty() || self.path(target).is_none() {
            return;
        }
        let place = if place == DropPlace::FirstChild && !self.holds_dropped(target) {
            DropPlace::After
        } else {
            place
        };
        self.checkpoint(EditKind::Other);
        match place {
            DropPlace::Before => blocks
                .into_iter()
                .for_each(|b| self.insert_before(target, b)),
            DropPlace::After => self.insert_all_after(target, blocks),
            DropPlace::FirstChild => {
                if let Some(t) = self.block_mut(target) {
                    t.children.splice(0..0, blocks);
                }
            }
        }
        self.normalize();
    }

    pub fn column_ratios(&self, grid: BlockId) -> Vec<f32> {
        self.block(grid)
            .map(|g| {
                g.children
                    .iter()
                    .map(|c| {
                        if let BlockKind::Column { ratio } = c.kind {
                            ratio
                        } else {
                            0.
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The new column takes 1/(n+1), paid for by the
    /// columns that stay wider than 1/24 afterwards.
    pub fn add_column(&mut self, grid: BlockId, at: usize) -> Option<BlockId> {
        let n = self.block(grid)?.children.len();
        if n >= MAX_COLUMNS {
            return None;
        }
        self.checkpoint(EditKind::Other);
        let g = self.block_mut(grid)?;
        for c in g.children.iter_mut().filter(|c| c.children.is_empty()) {
            c.children.push(Block::text(""));
        }
        let m = 1. / (n as f32 + 1.);
        let ratio = |b: &Block| {
            if let BlockKind::Column { ratio } = b.kind {
                ratio
            } else {
                0.
            }
        };
        let eligible = |r: f32| r * (1. - m) > MIN_COLUMN_RATIO;
        let o: f32 = g.children.iter().map(ratio).filter(|&r| eligible(r)).sum();
        let i = if m < o { m / o } else { 0. };
        for c in g.children.iter_mut() {
            if let BlockKind::Column { ratio } = &mut c.kind
                && eligible(*ratio)
            {
                *ratio *= 1. - i;
            }
        }
        let text = Block::text("");
        let tid = text.id;
        let col = Block::new(BlockKind::Column { ratio: m }, RichText::default())
            .with_children(vec![text]);
        g.children.insert(at.min(n), col);
        self.sel = Selection::caret(Pos::new(tid, 0));
        Some(tid)
    }

    /// Commit a column resize as one undo step.
    pub fn set_column_ratios(&mut self, grid: BlockId, ratios: &[f32]) {
        if self.column_ratios(grid) == ratios {
            return;
        }
        self.checkpoint(EditKind::Other);
        if let Some(g) = self.block_mut(grid) {
            for (c, &r) in g.children.iter_mut().zip(ratios) {
                if let BlockKind::Column { ratio } = &mut c.kind {
                    *ratio = r;
                }
            }
        }
    }

    /// Clicking below a column's content lands in its trailing empty
    /// paragraph, creating one if needed.
    pub fn focus_column_end(&mut self, col: BlockId) {
        let Some(c) = self.block(col) else { return };
        let reuse = c
            .children
            .last()
            .filter(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty())
            .map(|b| b.id);
        let id = match reuse {
            Some(id) => id,
            None => {
                self.checkpoint(EditKind::Other);
                let b = Block::text("");
                let id = b.id;
                if let Some(c) = self.block_mut(col) {
                    c.children.push(b);
                }
                id
            }
        };
        self.sel = Selection::caret(Pos::new(id, 0));
    }

    // ---- marks

    pub fn toggle_mark(&mut self, get: fn(&Marks) -> bool, set: fn(&mut Marks, bool)) {
        if self.sel.is_collapsed() {
            let p = self.sel.head;
            let mut m = self.pending_marks.clone().unwrap_or_else(|| {
                self.text_of(p.block)
                    .map(|t| t.marks_at(p.offset))
                    .unwrap_or_default()
            });
            let v = get(&m);
            set(&mut m, !v);
            self.pending_marks = Some(m);
            return;
        }
        let us = self.units();
        let targets: Vec<(BlockId, Range<usize>)> = us
            .iter()
            .filter(|u| u.text && u.id != TITLE && !self.is_code(u.id))
            .filter_map(|u| self.range_in(u.id, &us).map(|r| (u.id, r)))
            .filter(|(_, r)| !r.is_empty())
            .collect();
        if targets.is_empty() {
            return;
        }
        let all = targets.iter().all(|(id, r)| {
            self.text_of(*id)
                .is_some_and(|t| t.all_marks(r.clone(), get))
        });
        self.checkpoint(EditKind::Other);
        for (id, r) in targets {
            if let Some(v) = self.text_mut(id) {
                v.update_marks(r, |m| set(m, !all));
            }
        }
    }

    /// Apply a mark mutation to the selection (colors, links).
    pub fn apply_marks(&mut self, f: impl Fn(&mut Marks) + Copy) {
        let us = self.units();
        let targets: Vec<(BlockId, Range<usize>)> = us
            .iter()
            .filter(|u| u.text && u.id != TITLE && !self.is_code(u.id))
            .filter_map(|u| self.range_in(u.id, &us).map(|r| (u.id, r)))
            .filter(|(_, r)| !r.is_empty())
            .collect();
        if targets.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        for (id, r) in targets {
            if let Some(v) = self.text_mut(id) {
                v.update_marks(r, f);
            }
        }
    }

    /// Apply to whole blocks (block menu → 颜色). Code keeps no marks, as with a text selection.
    pub fn apply_marks_to_blocks(&mut self, ids: &[BlockId], f: impl Fn(&mut Marks) + Copy) {
        self.checkpoint(EditKind::Other);
        for &id in ids {
            if !self.is_code(id)
                && let Some(t) = self.text_mut(id)
            {
                let len = t.len();
                t.update_marks(0..len, f);
            }
        }
    }

    // ---- block selection (behavior-spec §4.4, §4.6, §5.4)

    pub fn in_block_mode(&self) -> bool {
        self.block_sel.is_some()
    }

    pub fn clear_block_sel(&mut self) {
        self.block_sel = None;
    }

    /// Enter block-selection mode on a single block (Esc, handle click).
    pub fn select_block(&mut self, id: BlockId) {
        self.extras.clear();
        self.expansions.clear();
        if id == TITLE || self.block(id).is_none() {
            return;
        }
        self.block_sel = Some(BlockSel {
            anchor: id,
            head: id,
        });
        self.cell_sel = None;
    }

    /// Turns a text selection that runs over several blocks, `id` among them, into a selection of
    /// those blocks: what the handle of `id` drags and its menu acts on.
    pub fn select_text_blocks(&mut self, id: BlockId) {
        let (from, to) = self.ordered();
        if self.block_sel.is_some() || from.block == to.block {
            return;
        }
        // An end at the very start of a block has none of it selected.
        let order = self.block_order(true);
        let last = match order.iter().position(|b| *b == to.block) {
            Some(i) if i > 0 && to.offset == 0 => order[i - 1],
            _ => to.block,
        };
        self.select_blocks(from.block, last);
        if !self.block_sel_ids().contains(&id) {
            self.block_sel = None;
        }
    }

    /// The blocks the handle menu of `id` acts on: the block selection (or the blocks a text
    /// selection runs over) when `id` is in it or under one of it, else `id` alone. They become
    /// the block selection.
    pub fn select_for_menu(&mut self, id: BlockId) -> Vec<BlockId> {
        self.select_text_blocks(id);
        let selected = self.block_sel_ids();
        let mut up = std::iter::successors(Some(id), |i| self.parent_of(*i).map(|b| b.id));
        if up.any(|i| selected.contains(&i)) {
            return selected;
        }
        self.select_block(id);
        self.block_sel_ids()
    }

    /// Block selection from `anchor` to `head` in the visible order (a marquee dragged from the
    /// page's margin, Feishu's 框选); either one missing or the title leaves things as they are.
    pub fn select_blocks(&mut self, anchor: BlockId, head: BlockId) {
        if [anchor, head]
            .iter()
            .any(|&id| id == TITLE || self.block(id).is_none())
        {
            return;
        }
        self.select_range(anchor, head);
    }

    fn select_range(&mut self, anchor: BlockId, head: BlockId) {
        self.extras.clear();
        self.expansions.clear();
        self.block_sel = Some(BlockSel { anchor, head });
        self.cell_sel = None;
    }

    /// Blocks in document order. With `visible`, content hidden by folded
    /// headings is skipped. Grid columns are layout only and never listed.
    pub fn block_order(&self, visible: bool) -> Vec<BlockId> {
        fn walk(blocks: &[Block], visible: bool, out: &mut Vec<BlockId>) {
            let mut hide_below: Option<u8> = None;
            for b in blocks {
                if visible && let Some(level) = hide_below {
                    match b.kind {
                        BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                        _ => continue,
                    }
                }
                if !matches!(b.kind, BlockKind::Column { .. }) {
                    out.push(b.id);
                }
                if let BlockKind::Heading { level, .. } = b.kind
                    && b.folded
                {
                    hide_below = Some(level);
                }
                match folded_first_line(b).filter(|_| visible) {
                    Some(first) if first.kind.has_text() => out.push(first.id),
                    Some(first) => walk(std::slice::from_ref(first), visible, out),
                    None if visible && b.folded && !b.is_toggle() => {}
                    None => walk(&b.children, visible, out),
                }
                if let BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            walk(&cell.blocks, visible, out);
                        }
                    }
                }
            }
        }
        let mut out = vec![];
        walk(&self.doc.blocks, visible, &mut out);
        out
    }

    /// Nearest enclosing table, if any (block navigation stays inside it).
    /// Tab / Shift+Tab inside a table: caret to the end of the next / previous
    /// cell; Tab in the last cell appends a row. False outside tables.
    /// ↑/↓ out of a 表格 cell: the stop in the cell above / below, same
    /// column, or the first stop past the table. `None` when `us[i]` is in no
    /// table or the step stays inside its cell; `Some(None)` when nothing
    /// follows the table.
    pub fn cell_vertical(&self, us: &[Unit], i: usize, down: bool) -> Option<Option<usize>> {
        let p = self.path(us[i].id)?;
        let ci = p.iter().rposition(|s| matches!(s, Seg::Cell(..)))?;
        let Seg::Cell(r, c, _) = p[ci] else {
            return None;
        };
        let BlockKind::Table(t) = &block_at(&self.doc.blocks, &p[..ci])?.kind else {
            return None;
        };
        // In this table, and in cell `rc` when one is given.
        let inside = |id: BlockId, rc: Option<(usize, usize)>| {
            self.path(id).is_some_and(|q| {
                q.len() > ci
                    && q[..ci] == p[..ci]
                    && matches!(q[ci], Seg::Cell(qr, qc, _) if rc.is_none_or(|x| x == (qr, qc)))
            })
        };
        let next = if down { Some(i + 1) } else { i.checked_sub(1) };
        if next
            .and_then(|n| us.get(n))
            .is_some_and(|u| inside(u.id, Some((r, c))))
        {
            return None;
        }
        let tr = if down {
            Some(r + (t.rows[r][c].rowspan as usize).max(1)).filter(|&x| x < t.rows.len())
        } else {
            r.checked_sub(1)
        };
        let mut order: Box<dyn Iterator<Item = usize>> = if down {
            Box::new(i + 1..us.len())
        } else {
            Box::new((0..i).rev())
        };
        Some(match tr {
            Some(tr) => {
                let to = t.origin(tr, c);
                order.find(|&k| inside(us[k].id, Some(to)))
            }
            None => order.find(|&k| !inside(us[k].id, None)),
        })
    }

    pub fn cell_step(&mut self, forward: bool) -> bool {
        let h = self.sel.head;
        let Some(p) = self.path(h.block) else {
            return false;
        };
        let Some(i) = p.iter().rposition(|s| matches!(s, Seg::Cell(..))) else {
            return false;
        };
        let Seg::Cell(r, c, _) = p[i] else {
            return false;
        };
        let tpath = p[..i].to_vec();
        let Some(BlockKind::Table(t)) = block_at(&self.doc.blocks, &tpath).map(|b| &b.kind) else {
            return false;
        };
        let cells: Vec<(usize, usize)> = t.cells().map(|(ri, ci, _)| (ri, ci)).collect();
        let Some(k) = cells.iter().position(|x| *x == (r, c)) else {
            return false;
        };
        let target = if forward {
            cells.get(k + 1).copied()
        } else {
            k.checked_sub(1).map(|j| cells[j])
        };
        let (tr, tc) = match target {
            Some(x) => x,
            None if forward => {
                self.checkpoint(EditKind::Other);
                let Some(Block {
                    kind: BlockKind::Table(t),
                    ..
                }) = block_at_mut(&mut self.doc.blocks, &tpath)
                else {
                    return false;
                };
                let n = t.rows.len();
                t.insert_row(n);
                (n, 0)
            }
            None => return true,
        };
        let Some(BlockKind::Table(t)) = block_at(&self.doc.blocks, &tpath).map(|b| &b.kind) else {
            return false;
        };
        // The cell's last stop: its last block may be a container or hidden under a fold.
        let ids: Vec<BlockId> = t.rows[tr][tc].blocks.iter().map(|b| b.id).collect();
        let inside = inside_of(path_index(&self.doc.blocks), &ids);
        let Some(last) = units(&self.doc)
            .into_iter()
            .rev()
            .find(|u| inside(u.id))
            .map(|u| u.id)
        else {
            return true;
        };
        self.break_coalescing();
        self.sel = Selection::caret(Pos::new(last, self.len_of(last)));
        true
    }

    fn table_scope(&self, id: BlockId) -> Option<BlockId> {
        self.table_scope_at(&self.path(id)?)
    }

    fn table_scope_at(&self, p: &[Seg]) -> Option<BlockId> {
        let i = p.iter().rposition(|s| matches!(s, Seg::Cell(..)))?;
        block_at(&self.doc.blocks, &p[..i]).map(|b| b.id)
    }

    /// The table that holds `id` in its cells and itself sits in `scope`
    /// (the editing scope of a neighbouring block).
    fn enclosing_table_in(&self, id: BlockId, scope: Option<BlockId>) -> Option<BlockId> {
        let mut t = self.table_scope(id);
        while let Some(tid) = t {
            let outer = self.table_scope(tid);
            if outer == scope {
                return Some(tid);
            }
            t = outer;
        }
        None
    }

    /// `ids` without the blocks nested inside another of them.
    fn topmost_in(&self, ids: &[BlockId], paths: &HashMap<BlockId, Path>) -> Vec<BlockId> {
        let set: HashSet<&[Seg]> = ids
            .iter()
            .filter_map(|id| paths.get(id))
            .map(|p| p.as_slice())
            .collect();
        ids.iter()
            .filter(|id| {
                paths
                    .get(id)
                    .is_some_and(|p| !(1..p.len()).any(|n| set.contains(&p[..n])))
            })
            .copied()
            .collect()
    }

    /// The selected blocks in document order, top-most only. Passing over a
    /// folded heading also takes the blocks it hides.
    pub fn block_sel_ids(&self) -> Vec<BlockId> {
        let Some(bs) = self.block_sel else {
            return vec![];
        };
        let vis = self.block_order(true);
        let (Some(a), Some(h)) = (
            vis.iter().position(|x| *x == bs.anchor),
            vis.iter().position(|x| *x == bs.head),
        ) else {
            return vec![];
        };
        let (s, e) = if a <= h { (a, h) } else { (h, a) };
        let all = self.block_order(false);
        let Some(first) = all.iter().position(|x| *x == vis[s]) else {
            return Vec::new();
        };
        // Extend the end over anything hidden behind the last visible block.
        let next_vis = vis
            .get(e + 1)
            .and_then(|n| all.iter().position(|x| x == n))
            .unwrap_or(all.len());
        let paths = path_index(&self.doc.blocks);
        let last_path = &paths[&vis[e]];
        let Some(mut end) = all.iter().position(|x| *x == vis[e]) else {
            return Vec::new();
        };
        while end + 1 < next_vis {
            // Only absorb hidden blocks; stop at anything outside the last
            // block's container (e.g. leaving a table cell).
            if !covers(&last_path[..last_path.len() - 1], &paths[&all[end + 1]]) {
                break;
            }
            end += 1;
        }
        self.topmost_in(&all[first..=end], &paths)
    }

    /// ↑ / ↓ (and ⌃P / ⌃N) in block mode. `extend` is Shift.
    /// ↓ past the last block focuses the trailing empty line, adding one if
    /// needed (the only way out of a final code block or table).
    pub fn trailing_line(&mut self) -> BlockId {
        if let Some(last) = self.doc.blocks.last()
            && matches!(last.kind, BlockKind::Text)
            && last.text.is_empty()
            && last.children.is_empty()
        {
            return last.id;
        }
        self.checkpoint(EditKind::Other);
        let b = Block::text("");
        let id = b.id;
        self.doc.blocks.push(b);
        id
    }

    pub fn block_sel_move(&mut self, down: bool, extend: bool) {
        let Some(bs) = self.block_sel else { return };
        let scope = self.table_scope(bs.head);
        let paths = path_index(&self.doc.blocks);
        let vis: Vec<BlockId> = self
            .block_order(true)
            .into_iter()
            .filter(|id| paths.get(id).and_then(|p| self.table_scope_at(p)) == scope)
            .collect();
        let Some(i) = vis.iter().position(|x| *x == bs.head) else {
            return;
        };
        // Moving collapses onto the edge of the current range first.
        let ids = self.block_sel_ids();
        let next = if down {
            // Skip descendants of the selection when stepping down.
            let last = if extend {
                bs.head
            } else {
                *ids.last().unwrap_or(&bs.head)
            };
            let lp = paths.get(&last).cloned().unwrap_or_default();
            let li = vis.iter().position(|x| *x == last).unwrap_or(i);
            vis[li + 1..]
                .iter()
                .copied()
                .find(|id| paths.get(id).is_some_and(|p| extend || !covers(&lp, p)))
        } else {
            let first = if extend {
                bs.head
            } else {
                *ids.first().unwrap_or(&bs.head)
            };
            let fi = vis.iter().position(|x| *x == first).unwrap_or(i);
            fi.checked_sub(1).map(|k| vis[k])
        };
        match next {
            Some(n) if extend => self.select_range(bs.anchor, n),
            Some(n) => self.select_block(n),
            None if down && !extend && scope.is_none() => {
                let id = self.trailing_line();
                self.block_sel = None;
                self.sel = Selection::caret(Pos::new(id, 0));
            }
            None => {}
        }
    }

    /// ← selects the parent (or folds); → selects the first child (or unfolds).
    pub fn block_sel_horizontal(&mut self, right: bool) {
        let Some(bs) = self.block_sel else { return };
        let id = bs.head;
        let Some(b) = self.block(id) else { return };
        if b.is_toggle() && right == b.is_folded() {
            self.toggle_callout(id);
            return;
        }
        let foldable = self.can_fold(id);
        if right {
            if b.is_folded() {
                self.toggle_fold(id);
            } else if let Some(c) = b
                .children
                .iter()
                .find(|c| !matches!(c.kind, BlockKind::Column { .. }))
                .or_else(|| b.children.first().and_then(|col| col.children.first()))
            {
                let c = c.id;
                self.select_block(c);
            }
        } else if foldable && !b.folded && b.kind.has_text() {
            self.toggle_fold(id);
            self.select_block(id);
        } else {
            let mut p = self
                .parent_of(id)
                .map(|p| (p.id, matches!(p.kind, BlockKind::Column { .. })));
            // Columns aren't selectable; go to the grid.
            if let Some((pid, true)) = p {
                p = self.parent_of(pid).map(|g| (g.id, false));
            }
            if let Some((pid, _)) = p {
                self.select_block(pid);
            }
        }
    }

    /// ⌘⇧↑ / ⌘⇧↓: select from the current top-level block (within the
    /// enclosing cell, callout, column or quote) to the start / end.
    pub fn block_sel_to_edge(&mut self, down: bool) {
        let cur = self
            .block_sel
            .map(|b| b.head)
            .unwrap_or(self.sel.head.block);
        if cur == TITLE {
            let first = self.doc.blocks.first().map(|b| b.id);
            let last = self.doc.blocks.last().map(|b| b.id);
            if let (Some(f), Some(l)) = (first, last) {
                self.select_range(f, l);
            }
            return;
        }
        let Some(p) = self.path(cur) else { return };
        // Container boundary: the deepest cell / callout / column / quote ancestor.
        let mut base = 0;
        for n in (1..p.len()).rev() {
            if matches!(p[n], Seg::Cell(..)) {
                base = n;
                break;
            }
            let Some(anc) = block_at(&self.doc.blocks, &p[..n]) else {
                return;
            };
            if matches!(
                anc.kind,
                BlockKind::Callout { .. } | BlockKind::Column { .. } | BlockKind::Quote
            ) {
                base = n;
                break;
            }
        }
        let Some(top) = block_at(&self.doc.blocks, &p[..=base]).map(|v| v.id) else {
            return;
        };
        let siblings: Vec<BlockId> = match parent_path(&p[..=base]) {
            None => self.doc.blocks.iter().map(|b| b.id).collect(),
            Some(pp) => {
                let Some(parent) = block_at(&self.doc.blocks, pp) else {
                    return;
                };
                match (p[base], &parent.kind) {
                    (Seg::Cell(r, c, _), BlockKind::Table(t)) => {
                        t.rows[r][c].blocks.iter().map(|b| b.id).collect()
                    }
                    _ => parent.children.iter().map(|b| b.id).collect(),
                }
            }
        };
        let edge = if down {
            siblings.last().copied()
        } else {
            siblings.first().copied()
        };
        let Some(edge) = edge else {
            return;
        };
        self.select_range(top, edge);
    }

    /// Shift+↑ at the start of a block / Shift+↓ at its end: switch from a
    /// text selection to selecting blocks.
    pub fn extend_into_blocks(&mut self, down: bool) {
        let id = self.sel.head.block;
        if id == TITLE {
            return;
        }
        self.select_block(id);
        self.block_sel_move(down, true);
    }

    /// Backspace / Delete in block mode.
    pub fn delete_selected_blocks(&mut self) {
        let mut ids = self.block_sel_ids();
        if self.clash_maybe.get() {
            for span in self.pair_spans() {
                if span.blocks.iter().any(|b| ids.contains(b)) {
                    for b in &span.blocks {
                        if !ids.contains(b) {
                            ids.push(*b);
                        }
                    }
                }
            }
        }
        if ids.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let us = self.units();
        let inside = inside_of(path_index(&self.doc.blocks), &ids);
        let first_unit = us.iter().position(|u| inside(u.id));
        let prev = first_unit.and_then(|i| {
            us[..i]
                .iter()
                .rev()
                .find(|u| u.id == TITLE || !inside(u.id))
        });
        for id in ids.iter().rev() {
            self.remove_subtree(*id);
        }
        self.normalize();
        self.block_sel = None;
        match prev.copied() {
            Some(u) if u.id == TITLE => {
                let first = self.doc.blocks[0].id;
                self.caret_to_start(first);
            }
            Some(u) if u.text => self.sel = Selection::caret(Pos::new(u.id, self.len_of(u.id))),
            Some(u) => {
                self.sel = Selection::caret(Pos::new(u.id, 0));
                self.select_block(u.id);
            }
            None => {
                let first = self.doc.blocks[0].id;
                self.caret_to_start(first);
            }
        }
        self.fix_selection();
    }

    fn caret_to_start(&mut self, id: BlockId) {
        let us = self.units();
        let inside = inside_of(path_index(&self.doc.blocks), &[id]);
        let target = us.iter().find(|u| inside(u.id)).map(|u| u.id).unwrap_or(id);
        self.sel = Selection::caret(Pos::new(target, 0));
    }

    /// Enter in block mode: caret to the end of the last selected text block,
    /// or a new paragraph after the selection.
    pub fn enter_from_block_sel(&mut self) {
        let ids = self.block_sel_ids();
        let Some(last) = ids.last().copied() else {
            return;
        };
        self.block_sel = None;
        let us = self.units();
        let inside = inside_of(path_index(&self.doc.blocks), &ids);
        let target = us.iter().rev().find(|u| u.text && inside(u.id));
        if let Some(u) = target {
            self.sel = Selection::caret(Pos::new(u.id, self.len_of(u.id)));
        } else {
            self.checkpoint(EditKind::Other);
            let b = Block::text("");
            let id = b.id;
            self.insert_after(last, b);
            self.sel = Selection::caret(Pos::new(id, 0));
        }
    }

    /// ⌘A: block text → enclosing cell / table / callout → whole document.
    pub fn select_all(&mut self) {
        self.extras.clear();
        self.expansions.clear();
        if self.block_sel.is_none() {
            let (s, e) = self.ordered();
            if s.block == e.block && self.text_of(s.block).is_some() {
                let len = self.len_of(s.block);
                if len > 0 && !(s.offset == 0 && e.offset == len) {
                    self.sel = Selection {
                        anchor: Pos::new(s.block, 0),
                        head: Pos::new(s.block, len),
                    };
                    return;
                }
            }
        }
        let current: Vec<BlockId> = if self.block_sel.is_some() {
            self.block_sel_ids()
        } else {
            let (s, e) = self.ordered();
            if s.block == TITLE {
                vec![]
            } else if s.block == e.block {
                vec![s.block]
            } else {
                self.selected_blocks()
            }
        };
        let paths = path_index(&self.doc.blocks);
        let chains: Vec<Vec<Stop>> = current
            .iter()
            .filter_map(|id| paths.get(id))
            .map(|p| self.stop_chain(p))
            .collect();
        let candidates: Vec<Stop> = match chains.first() {
            Some(c) => c
                .iter()
                .filter(|s| chains.iter().all(|o| o.contains(s)))
                .cloned()
                .collect(),
            None => vec![Stop::Root],
        };
        for stop in candidates {
            let content = self.stop_content(&stop);
            if content != current && !content.is_empty() {
                // Ending on the last visible block still takes in what a
                // folded heading hides after it (block_sel_ids).
                let vis: HashSet<BlockId> = self.block_order(true).into_iter().collect();
                let mut shown = content.iter().filter(|id| vis.contains(id));
                if let Some(&first) = shown.next() {
                    self.select_range(first, shown.next_back().copied().unwrap_or(first));
                    return;
                }
            }
        }
    }

    /// Select-all stops from the block at `path` outward: tables, callouts,
    /// table cells, then the document root. Grids, columns and quotes are
    /// passed through.
    fn stop_chain(&self, path: &[Seg]) -> Vec<Stop> {
        let mut out = vec![];
        for n in (1..=path.len()).rev() {
            let Some(b) = block_at(&self.doc.blocks, &path[..n]) else {
                return Vec::new();
            };
            if matches!(b.kind, BlockKind::Table(_) | BlockKind::Callout { .. }) {
                out.push(Stop::Block(b.id));
            }
            if n >= 2
                && let Seg::Cell(r, c, _) = path[n - 1]
            {
                let Some(t) = block_at(&self.doc.blocks, &path[..n - 1]).map(|v| v.id) else {
                    return Vec::new();
                };
                out.push(Stop::Cell(t, r, c));
            }
        }
        out.push(Stop::Root);
        out
    }

    fn stop_content(&self, s: &Stop) -> Vec<BlockId> {
        match *s {
            Stop::Root => self.doc.blocks.iter().map(|b| b.id).collect(),
            Stop::Block(id) => vec![id],
            Stop::Cell(t, r, c) => match self.block(t).map(|b| &b.kind) {
                Some(BlockKind::Table(tb)) => tb.rows[r][c].blocks.iter().map(|b| b.id).collect(),
                _ => vec![],
            },
        }
    }

    // ---- Markdown-style shortcuts (behavior-spec §2)

    /// Blocks in which live Markdown conversion runs: text, headings, lists
    /// and todos (paragraphs inside quotes are plain text blocks).
    fn markdown_enabled(&self, id: BlockId) -> bool {
        id != TITLE
            && self.kind_of(id).is_some_and(|k| {
                matches!(
                    k,
                    BlockKind::Text
                        | BlockKind::Heading { .. }
                        | BlockKind::Bullet
                        | BlockKind::Ordered { .. }
                        | BlockKind::Todo { .. }
                )
            })
    }

    fn parent_kind_is(&self, id: BlockId, f: fn(&BlockKind) -> bool) -> bool {
        self.parent_of(id).is_some_and(|p| f(&p.kind))
    }

    /// Line-start trigger for `prefix` (text before the caret, trigger
    /// character included). `enter` is true when the trigger is Enter.
    fn block_trigger(&self, id: BlockId, prefix: &str, enter: bool) -> Option<BlockKind> {
        let prefix = &ascii_marker(prefix);
        let cur = self.kind_of(id)?;
        let in_cell = self.is_in_table(id);
        let in_quote = self.parent_kind_is(id, |k| matches!(k, BlockKind::Quote));
        let in_callout = self.parent_kind_is(id, |k| matches!(k, BlockKind::Callout { .. }));
        let code = |lang: &str| -> Option<BlockKind> {
            (!lang.contains(char::is_whitespace) && !in_callout).then(|| BlockKind::Code {
                lang: crate::lang::resolve(lang).into(),
                caption: None,
                wrap: false,
                show_code: false,
            })
        };
        if enter {
            if in_quote
                && !in_cell
                && let Some(kind) = self.typed_callout(id, prefix)
            {
                return Some(kind);
            }
            return prefix.strip_prefix("```").and_then(code);
        }
        let body = prefix.strip_suffix(' ')?;
        if in_quote
            && !in_cell
            && let Some(kind) = self.typed_callout(id, body)
        {
            return Some(kind);
        }
        match body {
            "-" | "*" | "+" => return Some(BlockKind::Bullet),
            "[]" | "[ ]" | "【】" => return Some(BlockKind::Todo { done: false }),
            ">" | "|" | "》" if !in_cell && !in_quote => return Some(BlockKind::Quote),
            _ => {}
        }
        if !body.is_empty() && body.len() <= 9 && body.bytes().all(|c| c == b'#') {
            let level = body.len() as u8;
            if matches!(cur, BlockKind::Heading { level: l, .. } if *l == level) {
                return None;
            }
            return Some(BlockKind::Heading {
                level,
                seq_auto: false,
            });
        }
        if let Some(num) = body.strip_suffix('.').or_else(|| body.strip_suffix('。'))
            && !num.is_empty()
            && num.bytes().all(|c| c.is_ascii_digit())
        {
            let n: u32 = num.parse().ok()?;
            // On a heading, "1. " switches on heading auto-numbering instead.
            if let BlockKind::Heading { level, .. } = cur {
                return (!self.markdown_file).then_some(BlockKind::Heading {
                    level: *level,
                    seq_auto: true,
                });
            }
            return Some(BlockKind::Ordered {
                seq: (n != 1).then_some(n),
            });
        }
        if let Some(lang) = body.strip_prefix("```") {
            return code(lang);
        }
        None
    }

    /// `> [!note]` typed at the start of a quote's first line: the marker
    /// as a callout kind (the shared file-parse form), or `None`. Only the
    /// quote's first child converts, as a file's first line does.
    fn typed_callout(&self, id: BlockId, body: &str) -> Option<BlockKind> {
        let parent = self.parent_of(id)?;
        if !matches!(parent.kind, BlockKind::Quote)
            || !parent.children.first().is_some_and(|c| c.id == id)
        {
            return None;
        }
        crate::paste::typed_callout_kind(body)
    }

    /// Called right after a space was typed.
    pub fn markdown_block_shortcut(&mut self) -> bool {
        self.markdown_block_trigger(false)
    }

    /// Called on Enter before splitting ("```lang" + Enter makes a code block).
    pub fn markdown_enter_shortcut(&mut self) -> bool {
        self.markdown_divider() || self.markdown_block_trigger(true)
    }

    fn markdown_block_trigger(&mut self, enter: bool) -> bool {
        let p = self.sel.head;
        if !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let Some(prefix) = self
            .text_of(p.block)
            .and_then(|t| t.text.get(..p.offset))
            .map(str::to_string)
        else {
            return false;
        };
        let Some(kind) = self.block_trigger(p.block, &prefix, enter) else {
            return false;
        };
        // The trigger character was its own undo step; the conversion is
        // another, so the first ⌘Z restores the literal prefix.
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(t) = self.text_mut(p.block) else {
            return false;
        };
        t.replace(0..p.offset, &RichText::default());
        if matches!(kind, BlockKind::Quote) {
            self.wrap_blocks(&[p.block], kind);
        } else if matches!(kind, BlockKind::Callout { .. }) {
            // The quote becomes the callout in place; its children stay.
            let Some(pid) = self.parent_of(p.block).map(|b| b.id) else {
                return false;
            };
            let Some(pb) = self.block_mut(pid) else {
                return false;
            };
            pb.kind = kind;
        } else {
            self.turn_one(p.block, kind);
        }
        self.normalize();
        self.sel = Selection::caret(Pos::new(p.block, 0));
        true
    }

    /// `---` (on the third dash) and `***` (on space or Enter) at the start of
    /// a line become a divider; text after the caret moves below it.
    pub fn markdown_divider(&mut self) -> bool {
        let p = self.sel.head;
        if !self.sel.is_collapsed() || !self.markdown_enabled(p.block) || self.is_in_table(p.block)
        {
            return false;
        }
        let in_callout = self.parent_kind_is(p.block, |k| matches!(k, BlockKind::Callout { .. }));
        let Some(text) = self.text_of(p.block).map(|v| &v.text) else {
            return false;
        };
        let head = text[..p.offset].trim_end_matches(' ');
        if in_callout || !matches!(head, "---" | "***") {
            return false;
        }
        // The snapshot comes before the cut, so one undo brings the tail back (C07-04).
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(tail) = self.text_mut(p.block).map(|t| t.split_off(p.offset)) else {
            return false;
        };
        let id = p.block;
        let Some(path) = self.path(id) else {
            return false;
        };
        let Some((list, i)) = container_mut(&mut self.doc.blocks, &path) else {
            return false;
        };
        let old = std::mem::replace(
            &mut list[i],
            Block::new(BlockKind::Divider, RichText::default()),
        );
        let mut nb = Block::new(BlockKind::Text, tail);
        nb.children = old.children;
        let nid = nb.id;
        list.insert(i + 1, nb);
        self.sel = Selection::caret(Pos::new(nid, 0));
        true
    }

    /// `---`, `key: value` lines and `---` typed at the top of the page: taken out of it as the
    /// note's front matter, with one Undo step that brings them back. To be asked just after
    /// `markdown_divider` made the closing one, and only for a note with no front matter yet.
    pub fn take_front_matter(&mut self) -> bool {
        let Some((end, now)) = self.typed_front_matter() else {
            return false;
        };
        let was = self.doc.front.take().map_or_else(String::new, |f| f.was);
        // Every step before this one holds the lines in the page: none in the file.
        let undone = TypedFront {
            was: now.clone(),
            now: String::new(),
        };
        for step in &mut self.undo {
            std::sync::Arc::make_mut(step).doc.front = Some(undone.clone());
        }
        self.doc.front = Some(undone);
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.doc.blocks.drain(..=end);
        self.doc.front = Some(TypedFront { was, now });
        self.sel = Selection::caret(Pos::new(self.doc.blocks[0].id, 0));
        true
    }

    /// The index of the divider the caret sits under and the front matter the page opens with,
    /// when every line between the first block's divider and that one reads as YAML.
    fn typed_front_matter(&self) -> Option<(usize, String)> {
        // One front matter to a note.
        if self.doc.front.as_ref().is_some_and(|f| !f.now.is_empty()) {
            return None;
        }
        let blocks = &self.doc.blocks;
        let caret = blocks.iter().position(|b| b.id == self.sel.head.block)?;
        let end = caret.checked_sub(1)?;
        let divider = |b: &Block| b.kind == BlockKind::Divider && b.children.is_empty();
        if end < 2 || !divider(&blocks[0]) || !divider(&blocks[end]) {
            return None;
        }
        // Words as typed: no styles, no objects, no links but an address shown as itself.
        let plain = |b: &Block| {
            b.children.is_empty()
                && b.text.spans().all(|(r, m)| {
                    m.link.as_deref().is_none_or(|l| l == &b.text.text[r])
                        && Marks {
                            link: None,
                            ..m.clone()
                        } == Marks::default()
                })
        };
        let key_line = |line: &str| {
            let (key, value) = line.split_once(':')?;
            // (a key starts with a small letter: `Note: this matters` is a sentence)
            let key_ok = key.starts_with(|c: char| c.is_ascii_lowercase())
                && key
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
            (key_ok && (value.is_empty() || value.starts_with(' ')))
                .then(|| value.trim().is_empty())
        };
        let mut lines = vec![];
        // Whether a list item may come next: under a key with no value of its own.
        let mut open = false;
        for b in &blocks[1..end] {
            match &b.kind {
                BlockKind::Text if b.text.is_empty() && b.children.is_empty() => {}
                BlockKind::Text if plain(b) => {
                    for line in b.text.text.split('\n') {
                        let line = line.trim_end();
                        open = key_line(line)?;
                        lines.push(line.to_string());
                    }
                }
                BlockKind::Bullet if open && plain(b) && !b.text.text.contains('\n') => {
                    lines.push(format!("  - {}", b.text.text.trim()));
                }
                _ => return None,
            }
        }
        (!lines.is_empty()).then(|| (end, format!("---\n{}\n---\n", lines.join("\n"))))
    }

    /// A URL followed by a typed space becomes a link (`http(s)://…`, `www.…`).
    pub fn autolink(&mut self) -> bool {
        let p = self.sel.head;
        if !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let Some(t) = self.text_of(p.block) else {
            return false;
        };
        let Some(before) = t.text[..p.offset].strip_suffix(' ') else {
            return false;
        };
        // Past the whole space character: a non-breaking or full-width one is longer than a byte.
        let start = before
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let word = before[start..]
            .trim_end_matches(|c: char| ".,;:!?)]}'\"。，；：！？）】、".contains(c));
        let lower = word.to_ascii_lowercase();
        let rest = ["https://", "http://", "www."]
            .iter()
            .find_map(|s| lower.strip_prefix(s));
        if !rest.is_some_and(|r| r.len() > 1 && r.contains(|c: char| c.is_alphanumeric())) {
            return false;
        }
        let range = start..start + word.len();
        if t.slice(range.clone())
            .runs
            .iter()
            .any(|r| r.marks.link.is_some() || r.marks.code || r.marks.inline.is_some())
        {
            return false;
        }
        let href = if lower.starts_with("www.") {
            format!("https://{word}")
        } else {
            word.to_string()
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if let Some(t) = self.text_mut(p.block) {
            t.update_marks(range, |m| m.link = Some(href.clone()));
        }
        true
    }

    /// 中英文之间自动加空格 while typing: the `n` bytes just typed before the
    /// caret get a space between them and the character before them, and
    /// among themselves, where `spacing::text_gaps` puts one; not in code.
    /// Coalesces with the typing, so one 撤销 takes both.
    pub fn space_typed(&mut self, n: usize) -> bool {
        let p = self.sel.head;
        if !self.sel.is_collapsed() || self.is_code(p.block) {
            return false;
        }
        let Some(start) = p.offset.checked_sub(n) else {
            return false;
        };
        let Some(t) = self.text_of(p.block) else {
            return false;
        };
        let gaps: Vec<usize> = crate::spacing::text_gaps(t)
            .into_iter()
            .filter(|g| (start..p.offset).contains(g))
            .collect();
        if gaps.is_empty() {
            return false;
        }
        self.checkpoint(EditKind::Typing);
        if let Some(t) = self.text_mut(p.block) {
            crate::spacing::insert_spaces(t, &gaps);
        }
        self.sel = Selection::caret(Pos::new(p.block, p.offset + gaps.len()));
        true
    }

    /// 整理本文空格: the spaces `space_typed` adds, everywhere in the document
    /// (title, folded and table text too; not code), as one undo step.
    /// Returns how many were added.
    pub fn space_document(&mut self) -> usize {
        let mut plan = vec![];
        let title = crate::spacing::text_gaps(&self.doc.title);
        if !title.is_empty() {
            plan.push((TITLE, title));
        }
        self.doc.for_each_block(|b| {
            if b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }) {
                let g = crate::spacing::text_gaps(&b.text);
                if !g.is_empty() {
                    plan.push((b.id, g));
                }
            }
        });
        if plan.is_empty() {
            return 0;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        for (id, gaps) in &plan {
            if let Some(t) = self.text_mut(*id) {
                crate::spacing::insert_spaces(t, gaps);
            }
            // The selection stays on the characters it was on.
            for p in [&mut self.sel.anchor, &mut self.sel.head] {
                if p.block == *id {
                    p.offset += gaps.iter().filter(|g| **g < p.offset).count();
                }
            }
        }
        plan.iter().map(|(_, g)| g.len()).sum()
    }

    /// Inline Markdown, run after each typed character: the closing delimiter
    /// turns `**x**`, `__x__`, `*x*`, `_x_`, `***x***`, `~~x~~`, `~x~`
    /// (underline) and `` `x` `` into marks, in a fixed priority order.
    pub fn markdown_inline_shortcut(&mut self) -> bool {
        let p = self.sel.head;
        if !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let Some(t) = self.text_of(p.block) else {
            return false;
        };
        let before = &t.text[..p.offset];
        let after = &t.text[p.offset..];
        type Setter = fn(&mut Marks);
        // (delimiter, mark, needs whitespace/line boundary on both sides)
        let rules: [(&str, Setter, bool); 9] = [
            (
                "***",
                |m| {
                    m.bold = true;
                    m.italic = true
                },
                false,
            ),
            (
                "___",
                |m| {
                    m.bold = true;
                    m.italic = true
                },
                true,
            ),
            ("**", |m| m.bold = true, false),
            ("__", |m| m.bold = true, true),
            ("*", |m| m.italic = true, false),
            ("_", |m| m.italic = true, true),
            ("~~", |m| m.strike = true, false),
            ("~", |m| m.underline = true, true),
            ("`", |m| m.code = true, false),
        ];
        // `$x$` and `$$x$$` become an inline equation.
        for delim in ["$$", "$"] {
            if !before.ends_with(delim)
                || t.slice(0..p.offset)
                    .runs
                    .last()
                    .is_some_and(|r| r.marks.code)
            {
                continue;
            }
            let inner_end = before.len() - delim.len();
            let Some(open) = before[..inner_end].rfind(delim) else {
                continue;
            };
            let Some(src) = equation_between(t, open, inner_end, delim) else {
                continue;
            };
            self.make_equation(p.block, open..p.offset, open + delim.len(), src);
            self.sel = Selection::caret(Pos::new(p.block, open + EQUATION.len()));
            return true;
        }
        for (delim, set, bounded) in rules {
            if !before.ends_with(delim) {
                continue;
            }
            let inner_end = before.len() - delim.len();
            let Some(open) = before[..inner_end].rfind(delim) else {
                continue;
            };
            let inner = &before[open + delim.len()..inner_end];
            let Some(dc) = delim.chars().next() else {
                return false;
            };
            if inner.is_empty()
                || inner.starts_with(char::is_whitespace)
                || inner.starts_with(dc)
                || inner.ends_with(dc)
            {
                continue;
            }
            // The delimiter run must be exactly this long on both ends.
            if before[..open].ends_with(dc) {
                continue;
            }
            if bounded
                && !(md_boundary(before[..open].chars().next_back())
                    && md_boundary(after.chars().next()))
            {
                continue;
            }
            if dc != '`' && t.slice(open..inner_end).runs.iter().any(|r| r.marks.code) {
                continue;
            }
            let mut core_inner = t.slice(open + delim.len()..inner_end);
            if core_inner.runs.iter().all(|r| {
                let mut m = r.marks.clone();
                set(&mut m);
                m == r.marks
            }) {
                // Already formatted this way: leave the text alone.
                continue;
            }
            let len = core_inner.len();
            core_inner.update_marks(0..len, set);
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
            let Some(t) = self.text_mut(p.block) else {
                return false;
            };
            t.replace(open..p.offset, &core_inner);
            let end = open + len;
            self.sel = Selection::caret(Pos::new(p.block, end));
            // Typing after the converted span continues unformatted.
            let Some(mut m) = self.text_of(p.block).map(|v| v.marks_at(end)) else {
                return false;
            };
            m.bold = false;
            m.italic = false;
            m.underline = false;
            m.strike = false;
            m.code = false;
            self.pending_marks = Some(m);
            return true;
        }
        if equation_around(t, p.offset).is_some() {
            self.typed_in_equation = Some(p);
        }
        false
    }

    /// Smart punctuation, run after each typed character: `--` becomes an em
    /// dash, `...` an ellipsis, and quotes curl (`"` → “ or ”, `'` → ‘ or ’).
    /// Never in code, never on a line that is still a Markdown divider (`---`
    /// and its children keep their dashes). Returns what the last glyph
    /// replaced, for the editor's brief hint; the substitution itself is plain
    /// text and undoable like any typing.
    pub fn typographic_shortcut(&mut self) -> Option<Typographic> {
        if !self.sel.is_collapsed() || self.block_sel.is_some() || self.cell_sel.is_some() {
            return None;
        }
        let p = self.sel.head;
        if self.is_code(p.block) {
            return None;
        }
        let t = self.text_of(p.block)?;
        let before = &t.text[..p.offset];
        let last = before.chars().next_back()?;
        let (range, glyph, kind) = match last {
            '-' if before.ends_with("--") => {
                let start = p.offset - 2;
                let line_start = before[..start].rfind('\n').map_or(0, |i| i + 1);
                let line = before[line_start..start].trim();
                // A line of dashes is a divider in the making (`---`), and an
                // escaped pair is literal.
                if line.is_empty() || line.chars().all(|c| c == '-') || line.ends_with('\\') {
                    return None;
                }
                (start..p.offset, "\u{2014}", Typographic::EmDash)
            }
            '.' if before.ends_with("...") => {
                (p.offset - 3..p.offset, "\u{2026}", Typographic::Ellipsis)
            }
            '"' => {
                let prev = before[..p.offset - 1].chars().next_back();
                if opens_quote(prev) {
                    (
                        p.offset - 1..p.offset,
                        "\u{201c}",
                        Typographic::OpenDoubleQuote,
                    )
                } else {
                    (
                        p.offset - 1..p.offset,
                        "\u{201d}",
                        Typographic::CloseDoubleQuote,
                    )
                }
            }
            '\'' => {
                let prev = before[..p.offset - 1].chars().next_back();
                if opens_quote(prev) {
                    (
                        p.offset - 1..p.offset,
                        "\u{2018}",
                        Typographic::OpenSingleQuote,
                    )
                } else {
                    (p.offset - 1..p.offset, "\u{2019}", Typographic::Apostrophe)
                }
            }
            _ => return None,
        };
        // Code keeps its characters, and so does an inline object (the caret
        // never sits inside one, but a pair can end beside it).
        if t.marks_at(range.start).code
            || t.slice(range.clone())
                .runs
                .iter()
                .any(|r| r.marks.code || r.marks.inline.is_some())
        {
            return None;
        }
        // The substitution is its own undo step (W5, as macOS and Word do): the first ⌘Z
        // gives back the characters typed (-- for —), the next undoes the typing that led
        // there. Without it the substitution would coalesce with the run and one ⌘Z take all.
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.replace_in_block_now(p.block, range, glyph);
        Some(kind)
    }

    /// `$x$` / `$$x$$` typed delimiters first (#69): the caret typed between
    /// the pair and has now left it, so it becomes an equation by the rules of
    /// a typed closing `$`. While the caret stays inside, nothing happens.
    pub fn equation_on_leave(&mut self) -> bool {
        let Some(Pos { block, offset }) = self.typed_in_equation.take() else {
            return false;
        };
        if !self.markdown_enabled(block) {
            return false;
        }
        let Some(t) = self.text_of(block) else {
            return false;
        };
        let at = offset.min(t.len());
        if !t.text.is_char_boundary(at) {
            return false;
        }
        let Some((range, inner, src)) = equation_around(t, at) else {
            return false;
        };
        let head = self.sel.head;
        if self.sel.is_collapsed()
            && self.block_sel.is_none()
            && self.cell_sel.is_none()
            && head.block == block
            && equation_around(t, head.offset).is_some_and(|(r, ..)| r.start == range.start)
        {
            self.typed_in_equation = Some(head);
            return false;
        }
        let shrink = range.len() - EQUATION.len();
        self.make_equation(block, range.clone(), inner, src);
        // The selection stays on the characters it was on.
        for p in [&mut self.sel.anchor, &mut self.sel.head] {
            if p.block == block && p.offset >= range.end {
                p.offset -= shrink;
            } else if p.block == block && p.offset > range.start {
                p.offset = range.start + EQUATION.len();
            }
        }
        true
    }

    /// `range` of `block` (a `$` pair and what is between, which starts at
    /// `inner`) becomes an equation of `src`, as one undo step.
    fn make_equation(&mut self, block: BlockId, range: Range<usize>, inner: usize, src: String) {
        let Some(t) = self.text_of(block) else {
            return;
        };
        let mut marks = t.marks_at(inner);
        marks.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src)));
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        if let Some(v) = self.text_mut(block) {
            v.replace(range, &ins);
        }
    }

    // ---- paste

    /// Paste blocks at the caret. The first pasted paragraph joins the text
    /// before the caret and the text after the caret joins the last one.
    pub fn paste_blocks(&mut self, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        // One table pasted into a table fills its cells.
        if self.paste_table_matrix(&blocks) {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let _ = self.paste_blocks_now(blocks);
    }

    /// [`Self::paste_blocks`] after its caller took the undo snapshot: inserts
    /// at the caret and returns the inserted range's first and last positions.
    /// The first is the caret itself for text that joins the block's head, or
    /// the first inserted block when the run starts with a block.
    fn paste_blocks_now(&mut self, blocks: Vec<Block>) -> Option<(Pos, Pos)> {
        if blocks.is_empty() {
            return None;
        }
        let p = self.delete_selection_inner();
        let mut blocks: Vec<Block> = blocks.iter().map(|b| b.fresh_ids()).collect();
        for b in &mut blocks {
            neutralise_block_tokens(b);
        }
        let is_plain = |b: &Block| matches!(b.kind, BlockKind::Text) && b.children.is_empty();
        if p.block == TITLE {
            // The title takes the first line's words. A link among them is let go: a headline
            // copied from the web is one, and what was copied still has it. A line with a date, a
            // file or a formula, and every line under or after the first, starts the body.
            let first_id = blocks.first().map(|b| b.id)?;
            let takes = blocks.first().is_some_and(|b| {
                b.kind.has_text() && b.text.runs.iter().all(|r| r.marks.inline.is_none())
            });
            let mut start = p;
            if takes {
                let mut first = blocks.remove(0);
                let text = title_text(&first.text).text;
                if let Some(t) = self.text_mut(TITLE) {
                    t.insert_plain(p.offset, &text, Marks::default());
                }
                self.sel = Selection::caret(Pos::new(TITLE, p.offset + text.len()));
                blocks.splice(0..0, std::mem::take(&mut first.children));
            } else {
                start = Pos::new(first_id, 0);
            }
            let mut prev = TITLE;
            for b in blocks {
                let id = b.id;
                self.insert_after(prev, b);
                prev = id;
            }
            if prev != TITLE {
                self.normalize();
                self.caret_to_end_of(prev);
            }
            return Some(self.inserted_selection(start, self.sel.head));
        }
        if self.is_code(p.block) {
            let (text, kept) = self.code_lines_of(&blocks);
            let t = self.text_mut(p.block)?;
            t.insert_plain(p.offset, &text, Marks::default());
            self.sel = Selection::caret(Pos::new(p.block, p.offset + text.len()));
            let mut prev = p.block;
            for b in kept {
                let id = b.id;
                self.insert_after(prev, b);
                prev = id;
            }
            if prev != p.block {
                self.normalize();
            }
            return Some((p, self.sel.head));
        }
        if self.is_in_table(p.block) {
            let n = blocks.len();
            blocks.retain(|b| !matches!(b.kind, BlockKind::Table(_)));
            if blocks.len() < n {
                self.notice = Some(crate::model::tr(
                    "当前位置不支持粘贴表格",
                    "Tables can't be pasted here",
                ));
            }
            if blocks.is_empty() {
                return None;
            }
        }
        let Some(cur) = self.block(p.block).cloned().filter(|b| b.kind.has_text()) else {
            // Caret on an atomic block: insert after it.
            let first = blocks.first().map(|b| b.id)?;
            let mut prev = p.block;
            let last = blocks.last().map(|v| v.id)?;
            for b in blocks {
                let id = b.id;
                self.insert_after(prev, b);
                prev = id;
            }
            self.normalize();
            self.caret_to_end_of(last);
            let (start, end) = self.inserted_selection(Pos::new(first, 0), self.sel.head);
            return Some((start, end));
        };
        let tail = self.text_mut(p.block).map(|v| v.split_off(p.offset))?;
        // First block merges into the head.
        let plain_head = is_plain(&blocks[0]);
        let block_start = (!plain_head).then(|| Pos::new(blocks[0].id, 0));
        let mut caret = Pos::new(p.block, p.offset);
        if plain_head {
            let first = blocks.remove(0);
            let t = self.text_mut(p.block)?;
            t.append(&first.text);
            caret = Pos::new(p.block, t.len());
        }
        let start = block_start.unwrap_or(p);
        let mut prev = p.block;
        let mut last_inserted = None;
        let head_empty = self.len_of(p.block) == 0;
        for b in blocks {
            let id = b.id;
            self.insert_after(prev, b);
            prev = id;
            last_inserted = Some(id);
        }
        if let Some(last) = last_inserted {
            let last_is_text = self
                .block(last)
                .is_some_and(|b| b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }));
            if last_is_text {
                let len = self.len_of(last);
                if let Some(v) = self.text_mut(last) {
                    v.append(&tail);
                }
                caret = Pos::new(last, len);
                // Pasting a non-text first block into an empty paragraph replaces it.
                if head_empty && matches!(cur.kind, BlockKind::Text) && cur.children.is_empty() {
                    self.remove_subtree(p.block);
                }
            } else {
                if !tail.is_empty() {
                    let nb = Block::new(cur.kind.clone().reset_for_split(), tail);
                    self.insert_after(last, nb);
                }
                if head_empty && matches!(cur.kind, BlockKind::Text) && cur.children.is_empty() {
                    self.remove_subtree(p.block);
                }
                self.normalize();
                self.caret_to_end_of(last);
                let (start, end) = self.inserted_selection(start, self.sel.head);
                return Some((start, end));
            }
        } else {
            if let Some(v) = self.text_mut(p.block) {
                v.append(&tail);
            }
        }
        self.normalize();
        self.sel = Selection::caret(caret);
        let (start, end) = self.inserted_selection(start, self.sel.head);
        Some((start, end))
    }

    /// Put the caret at the end of the last text unit inside block `id`
    /// (or on it when atomic). Found in the tree, folds or not: blocks pasted
    /// after a folded heading get their caret all the same (`reveal_caret` opens it).
    pub fn caret_to_end_of(&mut self, id: BlockId) {
        fn last(b: &Block) -> Option<BlockId> {
            let inner = match &b.kind {
                BlockKind::Table(t) => t
                    .rows
                    .iter()
                    .flatten()
                    .rev()
                    .find_map(|c| c.blocks.iter().rev().find_map(last)),
                _ => b.children.iter().rev().find_map(last),
            };
            inner.or_else(|| {
                (!b.kind.is_container() && !matches!(b.kind, BlockKind::Table(_))).then_some(b.id)
            })
        }
        let target = self.block(id).and_then(last).unwrap_or(id);
        let len = self.len_of(target);
        self.sel = Selection::caret(Pos::new(target, len));
    }

    /// The first or last visible caret unit inside `id` (itself included),
    /// by its subtree: containers, folded children and atomic blocks are
    /// skipped exactly as [`Self::units`] skips them.
    fn unit_inside(&self, id: BlockId, first: bool) -> Option<BlockId> {
        let path = self.path(id)?;
        let us = self.units();
        let mut found = None;
        for u in us {
            if let Some(p) = self.path(u.id)
                && p.starts_with(&path)
            {
                if first {
                    return Some(u.id);
                }
                found = Some(u.id);
            }
        }
        found
    }

    /// A selection over inserted content may name a container at either end;
    /// move it to the first/last paragraph inside so the selection is a valid
    /// caret range and the fuzz/model invariant holds.
    fn inserted_selection(&self, start: Pos, end: Pos) -> (Pos, Pos) {
        let us = self.units();
        let has = |id| us.iter().any(|u| u.id == id);
        let start = if has(start.block) {
            start
        } else {
            self.unit_inside(start.block, true)
                .map(|id| Pos::new(id, 0))
                .unwrap_or(start)
        };
        let end = if has(end.block) {
            end
        } else {
            self.unit_inside(end.block, false)
                .map(|id| Pos::new(id, self.len_of(id)))
                .unwrap_or(end)
        };
        (start, end)
    }

    /// Paste plain text: newlines create paragraphs (or stay literal in code).
    pub fn paste_text(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        if s.contains("<!--") {
            self.clash_maybe.set(true);
        }
        let s = neutralise_clash_tokens(&s);
        if !s.contains('\n') || self.is_code(self.sel.head.block) {
            self.break_coalescing();
            self.insert_text(&s);
            self.break_coalescing();
            return;
        }
        let blocks: Vec<Block> = s.split('\n').map(Block::text).collect();
        self.paste_blocks(blocks);
    }

    /// Paste plain text as Markdown (behavior-spec §2.5): nothing is parsed
    /// in code or the title (but a whole copied note gives an empty title its
    /// heading), a non-empty target only gets the inline rules
    /// (one paragraph per line), and the target disables the rules for its
    /// own kind.
    pub fn paste_markdown(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        if s.contains("<!--") {
            self.clash_maybe.set(true);
        }
        let s = neutralise_clash_tokens(&s);
        let id = self.sel.head.block;
        // A whole copied note pasted into a new note's title: its heading is the title, the
        // rest the body.
        if id == TITLE && self.len_of(TITLE) == 0 && s.starts_with("# ") {
            let blocks = crate::paste::markdown_to_blocks(&s, crate::paste::Off::default());
            if matches!(
                blocks.first().map(|b| &b.kind),
                Some(BlockKind::Heading { level: 1, .. })
            ) {
                return self.paste_blocks(blocks);
            }
        }
        if id == TITLE || self.is_code(id) {
            return self.paste_text(&s);
        }
        let empty_target =
            self.sel.is_collapsed() && self.block_sel.is_none() && self.len_of(id) == 0;
        if !empty_target {
            return self.paste_blocks(crate::paste::markdown_inline_lines(&s));
        }
        let kind = self.kind_of(id).cloned();
        let off = crate::paste::Off {
            bullet: matches!(kind, Some(BlockKind::Bullet)),
            ordered: matches!(kind, Some(BlockKind::Ordered { .. })),
            todo: matches!(kind, Some(BlockKind::Todo { .. })),
            quote: self.parent_kind_is(id, |k| matches!(k, BlockKind::Quote)),
            code_divider: self.parent_kind_is(id, |k| matches!(k, BlockKind::Callout { .. })),
            file: false,
            alt: false,
            setext: false,
        };
        let blocks = crate::paste::markdown_to_blocks(&s, off);
        if blocks.is_empty() {
            return self.paste_text(&s);
        }
        self.paste_blocks(blocks);
    }

    /// Selected content as blocks (for internal copy).
    pub fn selected_blocks_content(&self) -> Vec<Block> {
        self.selected_blocks_content_of(self.sel)
    }

    /// [`Self::selected_blocks_content`] for a selection other than the
    /// primary one: the move preview extracts the source selection it was
    /// handed without touching the caret.
    fn selected_blocks_content_of(&self, sel: Selection) -> Vec<Block> {
        let index = block_index(&self.doc);
        if self.block_sel.is_some() {
            return self
                .block_sel_ids()
                .iter()
                .filter_map(|id| index.get(id).map(|b| (*b).clone()))
                .collect();
        }
        let us = self.units();
        let pos = unit_positions(&us);
        let (s, e) = self.ordered_points(sel.anchor, sel.head, &us);
        let mut out = vec![];
        if s.block == e.block {
            if let Some(t) = self.text_of(s.block) {
                out.push(Block::new(BlockKind::Text, t.slice(s.offset..e.offset)));
            } else if let Some(b) = self.block(s.block) {
                out.push(b.clone());
            }
            return out;
        }
        // The title is no block: what is taken of it into the text is the first line.
        if s.block == TITLE {
            let words = self.doc.title.slice(s.offset..self.doc.title.len());
            if !words.is_empty() {
                out.push(Block::new(BlockKind::Text, words));
            }
        }
        let (si, ei) = (
            pos.get(&s.block).copied().unwrap_or(0),
            pos.get(&e.block).copied().unwrap_or(0),
        );
        // Selected part of a block's own text (cf. `range_in`).
        let range = |id: BlockId, len: usize| {
            let i = *pos.get(&id)?;
            (si..=ei).contains(&i).then_some(
                (if i == si { s.offset } else { 0 })..(if i == ei { e.offset } else { len }),
            )
        };
        // What a fold hides goes with its title when the title is taken whole. A title taken
        // in part keeps its lines, so the copy goes without them: a cut removes what it copied.
        let mut in_part = Vec::new();
        if s.offset > 0 {
            in_part.push(s.block);
        }
        if !self.takes_to_its_end(e) {
            in_part.push(e.block);
        }
        let mut taken: HashMap<BlockId, Vec<BlockId>> = HashMap::default();
        let mut left = HashSet::default();
        for (title, line) in hidden_lines(&self.doc.blocks, &pos) {
            let selected = pos.get(&title).is_some_and(|i| (si..=ei).contains(i));
            if selected && !in_part.contains(&title) {
                taken.entry(title).or_default().push(line);
            } else {
                left.insert(line);
            }
        }
        let ids = if self.cell_sel.is_some() {
            self.cell_blocks()
        } else {
            let mut ids = Vec::new();
            for u in us.get(si..=ei).unwrap_or_default() {
                if u.id != TITLE {
                    ids.push(u.id);
                }
                ids.extend(taken.remove(&u.id).unwrap_or_default());
            }
            self.topmost_in(&ids, &path_index(&self.doc.blocks))
        };
        for id in ids {
            let Some(b) = index.get(&id) else { continue };
            let mut b = (*b).clone();
            if let Some(r) = range(id, b.text.len()) {
                b.text = b.text.slice(r);
            }
            // Trim children that fall after the selection end.
            prune_after(&mut b, e, &pos);
            leave_out(&mut b, &left, &in_part);
            out.push(b);
        }
        out
    }
}

/// The full-width spellings a Chinese input method types for a line-start
/// marker (`＃＃ `, `－ `, `—— `, `1． `, `＞ `, `···lang`), as the ASCII
/// `block_trigger` matches. Only the comparison sees it: the prefix is
/// removed either way, so ⌘Z still brings back what was typed.
/// Where inline Markdown may open or close: a line edge, whitespace or CJK
/// punctuation.
fn md_boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || "，。；：！？、）】》”’".contains(c))
}

/// Whether a quote typed after `c` opens rather than closes: at the start, after
/// a space or an opening mark, and after a dash. A letter or a closing mark
/// closes it.
fn opens_quote(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || "([{<\u{2018}\u{201c}\u{2014}\u{2013}".contains(c))
}

/// Chinese and Japanese do not put spaces between words, so Han and kana take
/// none where two lines of text meet, even though Unicode calls them
/// alphanumeric. Korean writes spaces.
fn is_cjk(c: char) -> bool {
    crate::spacing::is_han(c) || matches!(c as u32, 0x3040..=0x30FF | 0xFF66..=0xFF9F)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seam {
    NoChange,
    InsertOne,
    RestoreOne,
}

/// The number of lines in `text` (`\n` soft breaks).
/// The byte offset of character `column` in `line`, or its end when the
/// line is shorter.
fn char_column_offset(line: &str, column: usize) -> usize {
    line.char_indices()
        .nth(column)
        .map_or(line.len(), |(i, _)| i)
}

fn line_count(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count() + 1
}

/// The index of the line containing `offset`.
fn line_index(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
}

/// The byte range of line `index` in `text`, without its `\n`.
fn nth_line(text: &str, index: usize) -> (usize, usize) {
    let mut start = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i == index {
            return (start, start + line.len());
        }
        start += line.len() + 1;
    }
    (text.len(), text.len())
}

/// The byte range of the line containing `offset`.
pub(crate) fn line_bounds(text: &str, offset: usize) -> (usize, usize) {
    let off = text.floor_char_boundary(offset);
    let start = text[..off].rfind('\n').map_or(0, |i| i + 1);
    let end = text[off..].find('\n').map_or(text.len(), |i| off + i);
    (start, end)
}

/// The line index and byte range of the line containing `offset`.
fn line_at(text: &str, offset: usize) -> (usize, usize, usize) {
    let (start, end) = line_bounds(text, offset);
    (line_index(text, start), start, end)
}

/// What an `enter` split trimmed from its seam, with the two halves exactly
/// as the split left them. [`Core::merge_into_previous`] restores the spaces
/// only when both halves still match these snapshots.
#[derive(Clone)]
struct SplitSeam {
    first: BlockId,
    second: BlockId,
    head: String,
    tail: String,
    spaces: String,
    /// Char offset of the pre-split caret within `spaces` (the head spaces'
    /// length): merging restores the caret to where it was before the split.
    caret: usize,
}

/// Drops trailing spaces and returns them: the first half of a split never
/// ends with the space the caret split at, and the split records the spaces
/// so merging the halves back can restore them.
fn trim_trailing_spaces(t: &mut RichText) -> String {
    let end = t.text.trim_end_matches(' ').len();
    if end < t.len() {
        let removed = t.text[end..].to_owned();
        t.replace(end..t.len(), &RichText::default());
        removed
    } else {
        String::new()
    }
}

/// Takes the leading spaces off `t`, returning the rest and the spaces:
/// a split's second half never opens with the space the caret split at.
fn take_leading_spaces(t: RichText) -> (RichText, String) {
    let n = t.text.len() - t.text.trim_start_matches(' ').len();
    if n == 0 {
        (t, String::new())
    } else {
        (t.slice(n..t.len()), " ".repeat(n))
    }
}

/// Where dragged text can be dropped in `t`, in order: both ends, both sides of a blank and, in
/// Chinese and Japanese, between any two words and beside a mark. Never inside a link or inline
/// code; a formula or a picture is one character, so it has no inside.
///
/// ```
/// use delu_doc::editor::core::drop_points;
/// use delu_doc::model::RichText;
///
/// assert_eq!(drop_points(&RichText::plain("to be")), [0, 2, 3, 5]);
/// // 我|喜欢|写作|。
/// assert_eq!(drop_points(&RichText::plain("我喜欢写作。")), [0, 3, 9, 15, 18]);
/// ```
#[must_use]
pub fn drop_points(t: &RichText) -> Vec<usize> {
    let s = t.text.as_str();
    let mut points = vec![0, s.len()];
    for (i, c) in s.char_indices().filter(|(_, c)| c.is_whitespace()) {
        points.extend([i, i + c.len_utf8()]);
    }
    points.extend(super::words::joints(s));
    points.sort_unstable();
    points.dedup();
    let spans: Vec<(Range<usize>, &Marks)> = t.spans().collect();
    points.retain(|&i| {
        // The run holding the character after `i`, and the one holding the character before.
        let next = spans.partition_point(|(r, _)| r.end <= i);
        let Some((r, after)) = spans.get(next) else {
            return true;
        };
        let before = if r.start < i {
            Some(after)
        } else {
            next.checked_sub(1).and_then(|k| spans.get(k)).map(|s| &s.1)
        };
        !before.is_some_and(|before| {
            before.code && after.code || before.link.is_some() && before.link == after.link
        })
    });
    points
}

/// Whether a seam between two non-space characters takes one space. This is
/// decided by the characters actually adjacent after the move, not by how the
/// source selection cut a word. Closing punctuation sticks to the text before
/// it; opening punctuation sticks to the text after it; Chinese and Japanese take no space.
fn seam_space(before: char, after: char) -> bool {
    if before.is_whitespace() || after.is_whitespace() || is_cjk(before) || is_cjk(after) {
        return false;
    }
    if matches!(after, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}') {
        return false;
    }
    if matches!(before, '(' | '[' | '{' | '<' | '“' | '‘') {
        return false;
    }
    true
}

fn append_word_text(dst: &mut RichText, src: &RichText, seam: Seam) {
    if src.is_empty() {
        return;
    }
    if let (Some(b), Some(a)) = (
        dst.plain_text().chars().next_back(),
        src.plain_text().chars().next(),
    ) && seam != Seam::NoChange
        && (seam == Seam::RestoreOne || seam_space(b, a))
    {
        dst.push(" ", Marks::default());
    }
    dst.append(src);
}

/// Whether `src` reads as a formula rather than a sentence: a command (`\alpha`), a script or
/// group (`x^2`, `H_2O`, `{a}`), a relation or operator (`=`, `<`, `>`, `|`, `&`, `+`, `*`,
/// `/`, `%`), or a dash between digits. Prose is not one, whatever its punctuation: turning
/// "Second line, with a link-free sentence." into `$…$` loses its spaces and its hyphen in the
/// math renderer (QA 56 P2).
#[must_use]
pub fn looks_like_math(src: &str) -> bool {
    let dash_between_numbers = || {
        let chars: Vec<char> = src.chars().collect();
        chars.iter().enumerate().any(|(i, c)| {
            *c == '-'
                && chars[..i]
                    .iter()
                    .rev()
                    .find(|c| !c.is_whitespace())
                    .is_some_and(char::is_ascii_digit)
                && chars[i + 1..]
                    .iter()
                    .find(|c| !c.is_whitespace())
                    .is_some_and(char::is_ascii_digit)
        })
    };
    src.chars().any(|c| {
        matches!(
            c,
            '\\' | '^' | '_' | '{' | '}' | '=' | '<' | '>' | '|' | '&' | '+' | '*' | '/' | '%'
        )
    }) || src
        .chars()
        .any(|c| matches!(c, '×' | '÷' | '≤' | '≥' | '≠' | '≈' | '∑' | '√'))
        || dash_between_numbers()
}

/// The equation source of `delim` at `open`, the text up to `close` and
/// `delim` again, when that reads as one: not empty, not an amount
/// (`$5 and $`), on boundaries, not in code or around an inline object.
fn equation_between(t: &RichText, open: usize, close: usize, delim: &str) -> Option<String> {
    let inner = &t.text[open + delim.len()..close];
    if (delim == "$" && crate::paste::is_money(inner))
        || inner.trim().is_empty()
        || inner.starts_with('$')
        || inner.ends_with('$')
        || inner.contains(EQUATION)
        || t.text[..open].ends_with('$')
        || !md_boundary(t.text[..open].chars().next_back())
        || !md_boundary(t.text[close + delim.len()..].chars().next())
        || t.slice(open..close + delim.len())
            .runs
            .iter()
            .any(|r| r.marks.code || r.marks.inline.is_some())
    {
        return None;
    }
    Some(crate::paste::markdown_equation_source(inner))
}

/// The `$x$` / `$$x$$` around `offset` (strictly between the pair, on one
/// line) that `equation_between` reads as an equation: its range, where the
/// source starts, and the source.
fn equation_around(t: &RichText, offset: usize) -> Option<(Range<usize>, usize, String)> {
    let line = t.text[..offset].rfind('\n').map_or(0, |i| i + 1)
        ..t.text[offset..].find('\n').map_or(t.len(), |i| offset + i);
    ["$$", "$"].into_iter().find_map(|delim| {
        let open = line.start + t.text[line.start..offset].rfind(delim)?;
        let close = offset + t.text[offset..line.end].find(delim)?;
        if open + delim.len() > offset {
            return None;
        }
        Some((
            open..close + delim.len(),
            open + delim.len(),
            equation_between(t, open, close, delim)?,
        ))
    })
}

fn ascii_marker(prefix: &str) -> String {
    if prefix == "—— " {
        return "- ".into();
    }
    let (fence, rest) = match prefix
        .strip_prefix("···")
        .or_else(|| prefix.strip_prefix("｀｀｀"))
    {
        Some(rest) => ("```", rest),
        None => ("", prefix),
    };
    let ascii = |c| match c {
        '＃' => '#',
        '－' => '-',
        '＋' => '+',
        '＊' => '*',
        '＞' => '>',
        '｜' => '|',
        '．' => '.',
        c => c,
    };
    fence.chars().chain(rest.chars().map(ascii)).collect()
}

/// A column goes once its last block does, and the
/// others share its width in proportion.
pub const MAX_COLUMNS: usize = 10;
pub const MIN_COLUMN_RATIO: f32 = 1. / 24.;

fn drop_empty_columns(cols: &mut Vec<Block>) {
    let ratio = |b: &Block| {
        if let BlockKind::Column { ratio } = b.kind {
            ratio
        } else {
            0.
        }
    };
    let total: f32 = cols.iter().map(ratio).sum();
    let gone: f32 = cols
        .iter()
        .filter(|c| c.children.is_empty())
        .map(ratio)
        .sum();
    if cols.iter().all(|c| !c.children.is_empty()) {
        return;
    }
    cols.retain(|c| !c.children.is_empty());
    let left = total - gone;
    for c in cols.iter_mut() {
        if let BlockKind::Column { ratio } = &mut c.kind
            && left > 0.
        {
            *ratio /= left;
        }
    }
}

/// The lines folds keep out of sight: each block that nothing of is in `seen` (the units),
/// whole, in note order, after the last line in sight above it, its fold's title.
fn hidden_lines(blocks: &[Block], seen: &HashMap<BlockId, usize>) -> Vec<(BlockId, BlockId)> {
    fn inside(b: &Block) -> impl Iterator<Item = &Block> {
        let cells = match &b.kind {
            BlockKind::Table(t) => Some(t.rows.iter().flatten().flat_map(|c| &c.blocks)),
            _ => None,
        };
        b.children.iter().chain(cells.into_iter().flatten())
    }
    fn in_sight(b: &Block, seen: &HashMap<BlockId, usize>) -> bool {
        seen.contains_key(&b.id) || inside(b).any(|c| in_sight(c, seen))
    }
    fn walk<'a>(
        blocks: impl Iterator<Item = &'a Block>,
        seen: &HashMap<BlockId, usize>,
        title: &mut BlockId,
        out: &mut Vec<(BlockId, BlockId)>,
    ) {
        for b in blocks {
            if !in_sight(b, seen) {
                // (an empty quote or column hides nothing)
                if !(b.kind.is_container() && b.children.is_empty()) {
                    out.push((*title, b.id));
                }
                continue;
            }
            if seen.contains_key(&b.id) {
                *title = b.id;
            }
            walk(inside(b), seen, title, out);
        }
    }
    let mut out = Vec::new();
    walk(blocks.iter(), seen, &mut { TITLE }, &mut out);
    out
}

/// Whether `b` or a block in it is one of `ids`.
fn holds_any(b: &Block, ids: &HashSet<BlockId>) -> bool {
    ids.contains(&b.id) || b.children.iter().any(|c| holds_any(c, ids))
}

/// Takes the folded lines in `left` out of a copy. A title taken in part (`in_part`) goes
/// open: without its lines, a fold would hide whatever it is pasted above.
fn leave_out(b: &mut Block, left: &HashSet<BlockId>, in_part: &[BlockId]) {
    if in_part.contains(&b.id) && !b.kind.is_container() {
        b.folded = false;
    }
    b.children.retain(|c| !left.contains(&c.id));
    for c in &mut b.children {
        leave_out(c, left, in_part);
    }
}

fn prune_after(b: &mut Block, end: Pos, pos: &HashMap<BlockId, usize>) {
    let ei = pos.get(&end.block).copied().unwrap_or(usize::MAX);
    /// Where `b` starts in the selection's order: a table has no place of its
    /// own, only what is in it. None: nothing in it is shown.
    fn first(b: &Block, pos: &HashMap<BlockId, usize>) -> Option<usize> {
        if let Some(i) = pos.get(&b.id) {
            return Some(*i);
        }
        let cells = match &b.kind {
            BlockKind::Table(t) => Some(t.rows.iter().flatten().flat_map(|c| &c.blocks)),
            _ => None,
        };
        b.children
            .iter()
            .chain(cells.into_iter().flatten())
            .filter_map(|c| first(c, pos))
            .min()
    }
    fn walk(list: &mut Vec<Block>, ei: usize, end: Pos, pos: &HashMap<BlockId, usize>) {
        // An emptied quote or column is tidied by the paste; a table is not.
        list.retain(|c| {
            let at = match c.kind {
                BlockKind::Table(_) => first(c, pos),
                _ => pos.get(&c.id).copied(),
            };
            at.is_none_or(|i| i <= ei)
        });
        for c in list.iter_mut() {
            if c.id == end.block {
                c.text = c.text.slice(0..end.offset.min(c.text.len()));
            }
            walk(&mut c.children, ei, end, pos);
        }
    }
    walk(&mut b.children, ei, end, pos);
}

impl BlockKind {
    /// Kind for the second half when a block is split in the middle.
    pub fn reset_for_split(self) -> BlockKind {
        match self {
            BlockKind::Ordered { .. } => BlockKind::Ordered { seq: None },
            BlockKind::Todo { .. } => BlockKind::Todo { done: false },
            k => k,
        }
    }
}

/// Ordered list numbering: number for each Ordered block given its siblings.
pub fn ordered_number(siblings: &[Block], index: usize) -> u32 {
    let mut n = 0u32;
    let mut i = index as isize;
    // Walk back to the start of the run of ordered items.
    while i >= 0 {
        match siblings[i as usize].kind {
            BlockKind::Ordered { seq } => {
                if let Some(s) = seq {
                    return s.saturating_add(n);
                }
                n += 1;
            }
            _ => break,
        }
        i -= 1;
    }
    n
}

/// Numbers of the auto-numbered headings (`seq="auto"`): "1." at the outer
/// depth, "1.2.3" below. Each container (page, callout, grid column, table
/// cell) counts on its own, and its depths are the heading levels it uses,
/// in order, so h2 + h4 number 1. / 1.1.
pub fn heading_orders(blocks: &[Block]) -> HashMap<BlockId, String> {
    fn gather<'a>(
        list: &'a [Block],
        run: &mut Vec<(BlockId, u8)>,
        containers: &mut Vec<&'a [Block]>,
    ) {
        for b in list {
            match &b.kind {
                BlockKind::Heading {
                    level,
                    seq_auto: true,
                } => run.push((b.id, *level)),
                BlockKind::Callout { .. } | BlockKind::Column { .. } => {
                    containers.push(&b.children);
                    continue;
                }
                BlockKind::Table(t) => t
                    .rows
                    .iter()
                    .flatten()
                    .for_each(|c| containers.push(&c.blocks)),
                _ => {}
            }
            gather(&b.children, run, containers);
        }
    }
    let mut out = HashMap::default();
    let mut containers = vec![blocks];
    while let Some(list) = containers.pop() {
        let mut run = vec![];
        gather(list, &mut run, &mut containers);
        let mut levels: Vec<u8> = run.iter().map(|r| r.1).collect();
        levels.sort_unstable();
        levels.dedup();
        let mut o: Vec<u32> = vec![];
        for (id, level) in run {
            let d = levels.iter().position(|l| *l == level).unwrap_or(0) + 1;
            if o.len() < d {
                o.resize(d, 1);
            } else {
                o.truncate(d);
                o[d - 1] += 1;
            }
            let s = if d == 1 {
                format!("{}.", o[0])
            } else {
                o.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
            };
            out.insert(id, s);
        }
    }
    out
}

/// Marker text for an ordered item at nesting `depth` (1. → a. → i.).
pub fn ordered_marker(n: u32, depth: usize) -> String {
    match depth % 3 {
        0 => format!("{n}."),
        1 => format!("{}.", alpha(n)),
        _ => format!("{}.", roman(n)),
    }
}

fn alpha(mut n: u32) -> String {
    let mut s = vec![];
    while n > 0 {
        n -= 1;
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s.iter().rev().collect()
}

/// Lower-case Roman numerals up to 3999; larger numbers stay digits, so a
/// huge list number costs nothing per frame (C07-12).
fn roman(mut n: u32) -> String {
    if n > 3999 {
        return n.to_string();
    }
    const T: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huge_ordered_numbers_stay_cheap() {
        assert_eq!(ordered_marker(3999, 2), "mmmcmxcix.");
        assert_eq!(ordered_marker(4000, 2), "4000.");
        assert_eq!(ordered_marker(u32::MAX, 2), "4294967295.");
        assert_eq!(ordered_marker(u32::MAX, 1).len(), 8);
    }

    #[test]
    fn word_at_takes_the_word_to_the_left_at_its_end() {
        let s = "alpha beta gamma delta";
        assert_eq!(word_at(s, 7), 6..10, "inside a word");
        assert_eq!(word_at(s, 10), 6..10, "the word's right edge");
        assert_eq!(word_at(s, 11), 11..16, "the next word's left edge");
        assert_eq!(word_at(s, 5), 0..5, "a word's right edge takes that word");
        assert_eq!(word_at(s, s.len()), 17..22, "the last word's right edge");
    }

    fn doc(xml: &str) -> Core {
        Core::new(crate::docxml::parse(xml).unwrap())
    }

    fn xml(c: &Core) -> String {
        crate::docxml::serialize(&c.doc)
    }

    fn id(c: &Core, n: usize) -> BlockId {
        c.units()[n].id
    }

    const TOGGLE: &str = "<title>T</title><p>above</p><callout md-type=\"note-\">\
        <p><b>Sources</b></p><p>folded words</p></callout><p>below</p>";

    fn texts(c: &Core) -> Vec<&str> {
        c.units()
            .iter()
            .map(|u| c.text_of(u.id).map_or("", |t| t.text.as_str()))
            .collect()
    }

    /// A toggle just made is open, so Enter after its title goes on inside it; the file's sign
    /// still says folded.
    #[test]
    fn a_new_toggle_is_open_and_takes_the_next_line() {
        let mut c = doc("<title>T</title><p></p>");
        let title = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(title, 0));
        let sign = doc(TOGGLE).doc.blocks[1].kind.clone();
        c.turn_into(&[title], sign.clone());
        assert_eq!(c.doc.blocks[0].kind, sign);
        assert!(!c.doc.blocks[0].is_folded());
        for line in ["Sources", "inside", "", "below"] {
            c.insert_text(line);
            if line != "below" {
                c.enter();
            }
        }
        assert_eq!(texts(&c), ["T", "Sources", "inside", "below"]);
        assert_eq!(c.doc.blocks.len(), 2);
        assert_eq!(c.doc.blocks[0].children.len(), 2);
    }

    /// A toggle opens as its sign says and shows one line folded; opening it changes the view
    /// and nothing that is saved.
    #[test]
    fn a_toggle_folds_to_its_first_line_and_the_file_keeps_its_sign() {
        let mut c = doc(TOGGLE);
        let before = xml(&c);
        let toggle = c.doc.blocks[1].id;
        let hidden = c.doc.blocks[1].children[1].id;
        assert_eq!(texts(&c), ["T", "above", "Sources", "below"]);
        assert!(c.is_hidden(hidden));
        assert!(!c.block_order(true).contains(&hidden));
        assert!(c.block_order(false).contains(&hidden));

        assert!(c.toggle_callout(toggle));
        assert_eq!(
            texts(&c),
            ["T", "above", "Sources", "folded words", "below"]
        );
        assert!(!c.dirty, "a tap writes nothing");
        assert_eq!(xml(&c), before);
        assert!(c.toggle_callout(toggle));
        assert_eq!(texts(&c), ["T", "above", "Sources", "below"]);

        let open = doc(&TOGGLE.replace("note-", "note+"));
        assert_eq!(
            texts(&open),
            ["T", "above", "Sources", "folded words", "below"]
        );
        // a callout with no sign is no toggle
        let plain = doc(&TOGGLE.replace("note-", "note"));
        assert!(!plain.doc.blocks[1].is_toggle());
        assert_eq!(texts(&plain).len(), 5);
    }

    /// The caret, a selection across it, or a pointer at a folded line opens the toggle; folding
    /// with the caret inside takes the caret to the title line, which opens nothing.
    #[test]
    fn folded_words_are_never_out_of_reach() {
        let mut c = doc(TOGGLE);
        let [above, toggle, below] = [0, 1, 2].map(|i| c.doc.blocks[i].id);
        let title = c.doc.blocks[1].children[0].id;
        let hidden = c.doc.blocks[1].children[1].id;

        c.sel = Selection::caret(Pos::new(title, 0));
        assert!(!c.open_toggles_at_selection(), "the title line is in sight");
        c.sel = Selection {
            anchor: Pos::new(above, 0),
            head: Pos::new(title, 3),
        };
        assert!(!c.open_toggles_at_selection(), "a selection ending on it");
        c.sel = Selection::caret(Pos::new(hidden, 2));
        assert!(c.open_toggles_at_selection());
        c.toggle_callout(toggle);
        assert_eq!(c.block_sel, None);
        assert_eq!(c.sel, Selection::caret(Pos::new(title, "Sources".len())));

        c.sel = Selection {
            anchor: Pos::new(above, 0),
            head: Pos::new(below, 1),
        };
        assert!(c.open_toggles_at_selection());
        assert!(!c.is_hidden(hidden));

        c.toggle_callout(toggle);
        c.sel = Selection::caret(Pos::new(above, 0));
        c.unfold_to(hidden);
        assert!(!c.is_hidden(hidden));
        assert!(!c.dirty);
    }

    /// The block holding `words`.
    fn saying(c: &Core, words: &str) -> BlockId {
        c.block_order(false)
            .into_iter()
            .find(|&b| c.text_of(b).is_some_and(|t| t.text == words))
            .unwrap_or_else(|| panic!("no block says {words:?}"))
    }

    fn folded_lines(c: &Core) -> Vec<String> {
        c.block_order(false)
            .into_iter()
            .filter(|&b| c.is_hidden(b))
            .filter_map(|b| c.text_of(b).map(|t| t.text.clone()))
            .collect()
    }

    /// Whatever folds with the caret or a selection in what it hides, the caret goes to the end
    /// of the fold's title line, and what is typed next is there.
    #[test]
    fn folding_takes_the_caret_to_the_end_of_the_title_line() {
        for (body, title) in [
            ("<h1>Head</h1><p>inside</p>", "Head"),
            ("<ul><li>Item<ul><li>inside</li></ul></li></ul>", "Item"),
            ("<p>Parent<p>inside</p></p>", "Parent"),
            (
                "<checkbox done=\"false\">Task<p>inside</p></checkbox>",
                "Task",
            ),
            (
                "<callout md-type=\"note+\"><p>Title</p><p>inside</p></callout>",
                "Title",
            ),
        ] {
            let start = doc(&format!("<title>T</title><p>above</p>{body}"));
            let [above, head, inside] =
                ["above", title, "inside"].map(|words| saying(&start, words));
            let toggle = start.doc.blocks[1].is_toggle();
            let fold = |c: &mut Core| {
                if toggle {
                    c.toggle_callout(start.doc.blocks[1].id);
                } else {
                    c.toggle_fold(head);
                }
            };
            let caret = |block, offset| Selection::caret(Pos::new(block, offset));
            for sel in [
                caret(inside, 2),
                Selection {
                    anchor: Pos::new(above, 1),
                    head: Pos::new(inside, 2),
                },
                Selection {
                    anchor: Pos::new(inside, 2),
                    head: Pos::new(head, 0),
                },
            ] {
                let mut c = doc(&format!("<title>T</title><p>above</p>{body}"));
                c.doc = start.doc.clone();
                c.sel = sel;
                c.extras = vec![caret(inside, 1)];
                fold(&mut c);
                assert_eq!(c.sel, caret(head, title.len()), "{body} {sel:?}");
                assert!(c.extras.is_empty(), "{body}: a hidden caret stays");
                assert_eq!(c.block_sel, None, "{body}");
                c.insert_text("!");
                assert_eq!(c.text_of(head).unwrap().text, format!("{title}!"));
                assert_eq!(c.text_of(inside).unwrap().text, "inside", "{body}");
                // Opening it again leaves the caret where it is.
                let at = c.sel;
                fold(&mut c);
                assert_eq!(c.sel, at, "{body}");
            }
            // A caret outside what folds, the title line included, does not move.
            for sel in [caret(above, 1), caret(head, 1)] {
                let mut c = doc("<title>T</title>");
                c.doc = start.doc.clone();
                c.sel = sel;
                fold(&mut c);
                assert_eq!(c.sel, sel, "{body}");
            }
        }
    }

    /// A selection across a whole fold takes in what it hides, so it goes to the title too.
    #[test]
    fn a_selection_over_what_folds_becomes_a_caret_on_the_title() {
        let mut c = doc("<title>T</title><h1>a</h1><p>inside</p><h1>after</h1>");
        let [a, after] = ["a", "after"].map(|w| saying(&c, w));
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(after, 2),
        };
        c.toggle_fold(a);
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
    }

    #[test]
    fn folding_code_under_the_caret_leaves_for_the_line_above() {
        let mut c = doc("<title>T</title><p>above</p><pre><code>code</code></pre><p>b</p>");
        let [above, code] = ["above", "code"].map(|w| saying(&c, w));
        c.sel = Selection::caret(Pos::new(code, 2));
        assert!(c.set_code_folded(code, true));
        assert_eq!(c.sel, Selection::caret(Pos::new(above, 5)));
        assert_eq!(c.block_sel, None);
        // A block selection takes the folded block whole, and keeps it.
        c.select_block(code);
        assert!(!c.leave_folds(&[]));
        assert_eq!(c.block_sel.map(|b| b.head), Some(code));

        let mut c = doc("<title>T</title><pre><code>code</code></pre>");
        let code = saying(&c, "code");
        c.sel = Selection::caret(Pos::new(code, 2));
        c.set_code_folded(code, true);
        assert_eq!(c.sel, Selection::caret(Pos::new(TITLE, 1)));
    }

    #[test]
    fn enter_on_a_folded_title_puts_nothing_in_what_it_hides() {
        let toggle =
            "<title>T</title><callout md-type=\"note-\"><p>Title</p><p>inside</p></callout>";
        let item =
            "<title>T</title><ul><li folded=\"true\">Title<ul><li>inside</li></ul></li></ul>";
        let head = "<title>T</title><h1 folded=\"true\">Title</h1><p>inside</p>";
        for body in [toggle, item, head] {
            for offset in [0, 3, 5] {
                let mut c = doc(body);
                let title = saying(&c, "Title");
                let hidden = folded_lines(&c);
                assert_eq!(hidden, ["inside"], "{body}");
                c.sel = Selection::caret(Pos::new(title, offset));
                c.enter();
                assert_eq!(folded_lines(&c), hidden, "{body} at {offset}");
                assert!(!c.is_hidden(c.sel.head.block), "{body} at {offset}");
                c.insert_text("!");
                assert_eq!(folded_lines(&c), hidden, "{body} at {offset}");
                // Backspace over the typed letter and the break gives the title back.
                c.backspace();
                if offset == 3 && body != head {
                    // (a list item loses its mark first, then joins)
                    while c.sel.head.block != title {
                        c.backspace();
                    }
                    assert_eq!(c.text_of(title).unwrap().text, "Title", "{body}");
                    assert_eq!(folded_lines(&c), hidden, "{body}");
                }
            }
        }
    }

    /// Enter above a heading that ends a folded section leaves the new line in sight.
    #[test]
    fn enter_above_the_heading_after_a_fold_stays_out_of_it() {
        let mut c = doc("<title>T</title><h2 folded=\"true\">a</h2><p>inside</p><h2>b</h2>");
        let b = saying(&c, "b");
        c.sel = Selection::caret(Pos::new(b, 0));
        c.enter();
        assert_eq!(folded_lines(&c), ["inside"]);
        assert!(matches!(
            c.doc.blocks[2].kind,
            BlockKind::Heading { level: 2, .. }
        ));
    }

    #[test]
    fn backspace_after_a_fold_leaves_the_hidden_lines_alone() {
        // A line after a fold joins its title; its own children stay in sight.
        for body in [
            "<callout md-type=\"note-\"><p>Title</p><p>inside</p></callout><p>next<p>child</p></p>",
            "<p folded=\"true\">Title<p>inside</p></p><p>next<p>child</p></p>",
        ] {
            let mut c = doc(&format!("<title>T</title>{body}"));
            let [title, next] = ["Title", "next"].map(|w| saying(&c, w));
            c.sel = Selection::caret(Pos::new(next, 0));
            c.backspace();
            assert_eq!(c.text_of(title).unwrap().text, "Titlenext", "{body}");
            assert_eq!(c.sel, Selection::caret(Pos::new(title, 5)), "{body}");
            assert_eq!(folded_lines(&c), ["inside"], "{body}");
            assert!(!c.is_hidden(saying(&c, "child")), "{body}");
        }
        // A heading that ends a folded section stays a heading: the caret goes to the title.
        let body =
            "<title>T</title><h1 folded=\"true\">Title</h1><p>inside</p><h1>next</h1><p>p</p>";
        let mut c = doc(body);
        let [title, next] = ["Title", "next"].map(|w| saying(&c, w));
        let before = xml(&c);
        c.sel = Selection::caret(Pos::new(next, 0));
        c.backspace();
        assert_eq!(c.sel, Selection::caret(Pos::new(title, 5)));
        assert_eq!(xml(&c), before);
        // Delete at the end of the title does not pull it in either.
        c.delete_forward();
        assert_eq!(xml(&c), before);
        // An empty one goes, unless what follows it would be folded in.
        for (after, stays) in [("", false), ("<h1>x</h1>", false), ("<p>x</p>", true)] {
            let mut c = doc(&format!(
                "<title>T</title><h1 folded=\"true\">Title</h1><p>inside</p><h1></h1>{after}"
            ));
            let title = saying(&c, "Title");
            let empty = c.doc.blocks[2].id;
            c.sel = Selection::caret(Pos::new(empty, 0));
            c.backspace();
            assert_eq!(c.block(empty).is_some(), stays, "{after}");
            assert_eq!(c.sel, Selection::caret(Pos::new(title, 5)), "{after}");
            assert_eq!(folded_lines(&c), ["inside"], "{after}");
        }
    }

    /// A folded toggle is copied and moved with all its words.
    #[test]
    fn a_folded_toggle_keeps_its_words_when_taken_whole() {
        let mut c = doc(TOGGLE);
        let [above, toggle] = [0, 1].map(|i| c.doc.blocks[i].id);
        c.select_block(toggle);
        let copied = c.selected_blocks_content();
        assert_eq!(copied.len(), 1);
        assert_eq!(copied[0].children.len(), 2);
        assert!(c.move_blocks(&[toggle], above, DropPlace::Before));
        assert_eq!(c.doc.blocks[0].children[1].text.text, "folded words");
    }

    /// 右键: a click inside the selection keeps it, one outside replaces it.
    #[test]
    fn right_click_keeps_the_selection_it_lands_in() {
        let mut c = doc("<title>t</title><p>one two</p><p>three four</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        // A caret has nothing to keep.
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(!c.selection_holds(Pos::new(a, 2)));
        // A selection across blocks: kept anywhere from its start to its end,
        // in the middle block's whole length included.
        c.sel = Selection {
            anchor: Pos::new(a, 4),
            head: Pos::new(b, 5),
        };
        assert!(c.selection_holds(Pos::new(a, 4)));
        assert!(c.selection_holds(Pos::new(a, 6)));
        assert!(c.selection_holds(Pos::new(b, 3)));
        assert!(!c.selection_holds(Pos::new(a, 1)));
        assert!(!c.selection_holds(Pos::new(b, 7)));
        // Whole blocks selected (handle click, Esc): kept on those blocks.
        c.clear_block_sel();
        c.select_block(a);
        assert!(c.selection_holds(Pos::new(a, 0)));
        assert!(!c.selection_holds(Pos::new(b, 0)));
    }

    /// #220: a pasted web image relinked to its download, in tables too and
    /// across undo / redo, so stepping back never revives the expiring link.
    #[test]
    fn relink_image_rewrites_document_and_history() {
        let u = "https://f.cn/a?code=1";
        let mut c = doc(&format!(
            "<title>t</title><p>x</p><img href=\"{u}\"/><table><tr><td><img href=\"{u}\"/></td></tr></table><img href=\"https://e/b.png\"/>"
        ));
        c.checkpoint(EditKind::Other);
        c.doc.blocks.remove(0);
        c.checkpoint(EditKind::Other);
        c.doc.blocks.pop();
        assert!(c.undo());
        assert!(c.relink_image(u, "/lib/assets/a.png"));
        assert!(
            !xml(&c).contains(u)
                && xml(&c).matches("/lib/assets/a.png").count() == 2
                && xml(&c).contains("https://e/b.png")
        );
        assert!(c.redo());
        assert!(!xml(&c).contains(u));
        assert!(c.undo() && c.undo());
        assert!(!xml(&c).contains(u) && xml(&c).contains("<p>x</p>"));
        assert!(!c.relink_image(u, "/lib/assets/a.png"));
    }

    #[test]
    fn file_title_keeps_current_and_history_grapheme_boundaries() {
        for title in ["中文", "👩‍💻笔记", "e\u{301}cole"] {
            let mut c = doc("<title>abc</title><p>body</p>");
            c.sel = Selection::caret(Pos::new(TITLE, 1));
            c.checkpoint(EditKind::Other);
            c.receive_file_title(title);
            assert_eq!(c.sel.head.offset, 0);
            assert_eq!(c.undo.back().unwrap().sel.head.offset, 0);
            c.backspace();
            assert_eq!(c.doc.title.text, title);
            assert!(c.undo());
            assert_eq!(c.doc.title.text, title);
        }
    }

    #[test]
    fn unchanged_code_fold_keeps_pending_edit_generation_valid() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"plaintext\"><code>x</code></pre>");
        let code = id(&c, 2);
        let generation = c.generation;
        for block in [code, TITLE, id(&c, 1)] {
            assert!(!c.set_code_folded(block, false));
            assert_eq!(c.generation, generation);
        }
        assert!(c.set_code_folded(code, true));
        let folded_generation = c.generation;
        assert!(folded_generation > generation);
        assert!(!c.set_code_folded(code, true));
        assert_eq!(c.generation, folded_generation);
    }

    /// A code block's fold is saved with the document, outside the edit history.
    #[test]
    fn code_folds_are_saved_not_undone() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"plaintext\"><code>x</code></pre>");
        let code = id(&c, 2);
        c.sel = Selection::caret(Pos::new(code, 1));
        c.checkpoint(EditKind::Other);
        c.insert_text("y");
        assert!(c.set_code_folded(code, true));
        assert!(!c.set_code_folded(code, true));
        assert_eq!(
            c.sel,
            Selection::caret(Pos::new(id(&c, 1), 1)),
            "the caret leaves the hidden code"
        );
        assert!(
            xml(&c).contains("<pre lang=\"plaintext\" folded=\"true\"><code>xy</code></pre>"),
            "{}",
            xml(&c)
        );
        assert!(c.undo());
        assert!(
            xml(&c).contains("<pre lang=\"plaintext\" folded=\"true\"><code>x</code></pre>"),
            "{}",
            xml(&c)
        );
        assert!(!c.set_code_folded(id(&c, 1), true), "only code blocks");
        c.turn_into(&[code], BlockKind::Text);
        assert!(!c.block(code).unwrap().folded, "{}", xml(&c));
        let c = doc("<title>T</title><pre lang=\"plaintext\" folded=\"true\"><code>x</code></pre>");
        assert_eq!(
            c.sel.head.block, TITLE,
            "opening never starts inside folded code"
        );
    }

    #[test]
    fn select_all_twice_deletes_a_folded_tail() {
        let mut c = doc("<title>T</title><h1>a</h1><h2 folded=\"true\">b</h2><p>hidden</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.select_all();
        c.select_all();
        assert_eq!(c.block_sel_ids().len(), 3);
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("hidden"), "{}", xml(&c));
    }

    #[test]
    fn enter_on_a_folded_heading_never_hides_the_new_line() {
        let mut c =
            doc("<title>T</title><h1>a</h1><p>x</p><h1 folded=\"true\">b</h1><p>hidden</p>");
        let b = id(&c, 3);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.enter();
        assert!(c.units().iter().any(|u| u.id == c.sel.head.block));
        assert!(c.block(b).unwrap().folded);
        assert!(
            xml(&c).ends_with("<p>hidden</p>\n<h1></h1>\n"),
            "{}",
            xml(&c)
        );
    }

    #[test]
    fn return_at_the_end_of_the_title_changes_nothing_when_writing_is_below() {
        for body in [
            "<p>Cities copy it.</p>",
            "<h2>Head</h2>",
            "<ul><li>item</li></ul>",
            "<checkbox done=\"false\">task</checkbox>",
            "<blockquote><p>said</p></blockquote>",
            "<pre lang=\"plaintext\"><code>x = 1</code></pre>",
        ] {
            for title in ["Parking", "Parking  "] {
                let mut c = doc(&format!("<title>Parking</title>{body}"));
                c.doc.title.text = title.to_owned();
                let (before, generation) = (c.doc.clone(), c.generation);
                c.sel = Selection::caret(Pos::new(TITLE, "Parking".len()));
                c.enter();
                assert_eq!(
                    c.sel,
                    Selection::caret(Pos::new(c.units()[1].id, 0)),
                    "{body}"
                );
                assert!(c.doc == before, "{body}: {}", xml(&c));
                assert_eq!((c.generation, c.dirty), (generation, false), "{body}");
                c.undo();
                assert!(c.doc == before, "{body}: no step was left behind");
            }
        }
    }

    #[test]
    fn return_in_the_title_still_makes_room_above_a_block_without_text() {
        for body in [
            "<img src=\"a.png\"/>",
            "<hr/>",
            "<table><tbody><tr><td><p>a</p></td></tr></tbody></table>",
        ] {
            let mut c = doc(&format!("<title>T</title>{body}"));
            let before = c.doc.blocks.len();
            c.sel = Selection::caret(Pos::new(TITLE, 1));
            c.enter();
            assert_eq!(c.doc.blocks.len(), before + 1, "{body}: {}", xml(&c));
            assert_eq!(c.sel.head.block, c.doc.blocks[0].id, "{body}");
        }
        // inside the title the rest still moves down
        let mut c = doc("<title>Parking lots</title><p>x</p>");
        c.sel = Selection::caret(Pos::new(TITLE, "Parking".len()));
        c.enter();
        assert_eq!(c.doc.title.text, "Parking");
        assert_eq!(c.doc.blocks[0].text.text, "lots");
        assert_eq!(c.doc.blocks.len(), 2);
    }

    #[test]
    fn code_keeps_equations_as_source_and_never_holds_children() {
        let mut c = doc(
            "<title>T</title><p>e <latex>x^2</latex><ul><li>kid</li></ul></p><p>b <b>bold</b></p>",
        );
        let p = id(&c, 1);
        c.turn_into(
            &[p],
            BlockKind::Code {
                lang: "plaintext".into(),
                caption: None,
                wrap: false,
                show_code: false,
            },
        );
        assert!(
            xml(&c).starts_with(
                "<title>T</title>\n<pre lang=\"plaintext\"><code>e $x^2$</code></pre>\n<ul>"
            ),
            "{}",
            xml(&c)
        );
        // Deleting into code merges plain words, their children after the code block.
        let mut c = doc(
            "<title>T</title><pre lang=\"plaintext\"><code>c</code></pre><p>b bold<ul><li>kid</li></ul></p>",
        );
        c.sel = Selection {
            anchor: Pos::new(id(&c, 1), 1),
            head: Pos::new(id(&c, 2), 2),
        };
        c.delete_selection();
        assert!(
            xml(&c).starts_with(
                "<title>T</title>\n<pre lang=\"plaintext\"><code>cbold</code></pre>\n<ul>"
            ),
            "{}",
            xml(&c)
        );
        // Nor does a drop open blocks that can't hold children.
        let mut c = doc("<title>T</title><hr/><p>a</p>");
        let (hr, a) = (id(&c, 1), id(&c, 2));
        assert!(!c.move_blocks(&[a], hr, DropPlace::FirstChild));
        // Found by the fuzzer: dropped files went in as a code block's or a divider's
        // children, which nothing shows or saves; they go after it.
        let mut c = doc("<title>T</title><pre lang=\"rust\"><code>c</code></pre><hr/>");
        let (code, hr) = (id(&c, 1), id(&c, 2));
        c.insert_blocks_at(vec![Block::text("x")], code, DropPlace::FirstChild);
        c.insert_blocks_at(vec![Block::text("y")], hr, DropPlace::FirstChild);
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<pre lang=\"rust\"><code>c</code></pre>\n<p>x</p>\n<hr/>\n<p>y</p>\n"
        );
    }

    /// Found by the fuzzer: ⌘B or a color with blocks selected (Esc, a marquee, cells) styled a
    /// code block among them, which saving then dropped.
    #[test]
    fn marks_on_selected_blocks_skip_code() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"rust\"><code>fn</code></pre>");
        let (p, code) = (id(&c, 1), id(&c, 2));
        c.select_blocks(p, code);
        let ids = c.block_sel_ids();
        assert_eq!(ids, [p, code]);
        c.apply_marks_to_blocks(&ids, |m| m.bold = true);
        c.apply_marks_to_blocks(&ids, |m| m.text_color = Some(ColorName("red".into())));
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<p><span text-color=\"red\"><b>a</b></span></p>\n<pre lang=\"rust\"><code>fn</code></pre>\n"
        );
        assert!(
            c.block(code)
                .unwrap()
                .text
                .runs
                .iter()
                .all(|r| r.marks == Marks::default())
        );
    }

    /// Found by the fuzzer: Markdown with a quote pasted on an empty folded heading left the
    /// caret on the quote itself (no place for a caret): the end of what was pasted was looked
    /// for among the blocks on screen, and the fold hid it.
    #[test]
    fn paste_after_a_folded_heading_puts_the_caret_in_it() {
        for md in ["> 引\n>\n> 二段", "| a |\n| - |\n| b |"] {
            let mut c = doc("<title>T</title><h1 folded=\"true\"></h1><p>藏</p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            c.paste_markdown(md);
            c.reveal_caret();
            let h = c.sel.head.block;
            assert!(
                c.units().iter().any(|u| u.id == h && u.text),
                "{md:?}: caret on {:?} in\n{}",
                c.block(h).map(|b| &b.kind),
                xml(&c)
            );
            assert_eq!(
                c.text_of(h).unwrap().text,
                if md.starts_with('>') { "二段" } else { "b" }
            );
        }
    }

    /// Found by the fuzzer: ⌘⇧↓ on blocks ending in a picture, with a folded heading next, put
    /// the heading above them; the fold hid the picture and the selection's end jumped to the
    /// document's first place (here a table cell), across the table's edge.
    #[test]
    fn a_selection_end_on_a_picture_a_fold_hides_stays_on_it() {
        let mut c = doc(
            "<title>T</title><table><tr><td><p>c</p></td></tr></table><p>a</p><img src=\"x.png\"/><h1 folded=\"true\">H</h1><p>藏</p>",
        );
        let [a, img, h] = [1, 2, 3].map(|i| c.doc.blocks[i].id);
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(img, 0),
        };
        c.move_block(h, a, false);
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(img, 0)
            }
        );
        c.reveal_caret();
        assert!(c.units().iter().any(|u| u.id == img), "{}", xml(&c));
    }

    /// #237: the unused-asset sweep reads the disk, so an editor has to say
    /// what it can still bring back — the document, and the snapshots behind it.
    #[test]
    fn asset_refs_keep_a_picture_undo_can_bring_back() {
        let mut c = doc("<title>T</title><img src=\"/lib/.assets/a.png\"/><p>x</p>");
        assert_eq!(c.asset_refs(), ["/lib/.assets/a.png".to_string()]);
        c.delete_block(id(&c, 1));
        assert!(!c.asset_refs().is_empty(), "the picture is one Undo away");
        assert!(c.asset_refs().iter().any(|s| s.ends_with("a.png")));
        assert!(c.undo());
        assert_eq!(c.asset_refs(), ["/lib/.assets/a.png".to_string()]);
        // The cover is a file of the library's assets as much as a picture is.
        let c = doc("<title cover=\".assets/c.png\">T</title><p>x</p>");
        assert_eq!(c.asset_refs(), [".assets/c.png".to_string()]);
    }

    #[test]
    fn undo_keeps_folds_and_icon() {
        let mut c = doc("<title>T</title><h1>h</h1><p>a</p>");
        let h = id(&c, 1);
        c.sel = Selection::caret(Pos::new(id(&c, 2), 1));
        c.insert_text("b");
        c.toggle_fold(h);
        c.doc.icon = Some("🐱".into());
        c.undo();
        assert_eq!(c.text_of(id(&c, 1)).map(|t| t.text.as_str()), Some("h"));
        assert!(c.block(h).unwrap().folded);
        assert_eq!(c.doc.icon.as_deref(), Some("🐱"));
        assert!(xml(&c).contains("<p>a</p>"), "{}", xml(&c));
    }

    /// Side drops preserve images and captions across new/existing grids and undo.
    #[test]
    fn image_side_drop_creates_and_extends_grid() {
        for before in [false, true] {
            let mut c = doc(
                "<img src=\"a.png\" caption=\"A\"/><p>Middle</p><img src=\"b.png\" caption=\"B\"/><img src=\"c.png\"/>",
            );
            let (a, b, third) = (c.doc.blocks[0].id, c.doc.blocks[2].id, c.doc.blocks[3].id);
            let original = xml(&c);
            assert!(!c.move_image_beside(a, a, before));
            assert!(c.move_image_beside(b, a, before));
            let g = &c.doc.blocks[0];
            assert_eq!(g.children[usize::from(!before)].children[0].id, b);
            let pair = xml(&c);
            c.undo();
            assert_eq!(xml(&c), original);
            c.redo();
            assert_eq!(xml(&c), pair);
            assert!(c.move_image_beside(third, a, before));
            assert_eq!(c.doc.blocks[0].children.len(), 3);
            assert!(c.move_image_beside(b, third, before));
            assert_eq!(c.doc.blocks[0].children.len(), 3);
            let saved = xml(&c);
            assert_eq!(
                crate::docxml::serialize(&crate::docxml::parse(&saved).unwrap()),
                saved
            );
            assert_eq!(c.block(a).unwrap().id, a);
            assert_eq!(c.block(b).unwrap().id, b);
        }
    }

    #[test]
    fn move_blocks_reorders_nests_and_undoes() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p><ul><li>c</li></ul>");
        let (a, b, li) = (id(&c, 1), id(&c, 2), id(&c, 3));
        assert!(c.move_blocks(&[a], b, DropPlace::After));
        assert!(
            xml(&c).starts_with("<title>T</title>\n<p>b</p>\n<p>a</p>"),
            "{}",
            xml(&c)
        );
        assert!(c.move_blocks(&[a, b], li, DropPlace::FirstChild));
        let li_el = c.block(li).unwrap();
        assert_eq!(
            li_el.children.iter().map(|x| x.id).collect::<Vec<_>>(),
            vec![a, b]
        );
        // Into its own subtree, or where it already is: nothing happens.
        assert!(!c.move_blocks(&[li], a, DropPlace::After));
        assert!(!c.move_blocks(&[b], a, DropPlace::After));
        c.undo();
        c.undo();
        assert!(
            xml(&c).starts_with("<title>T</title>\n<p>a</p>\n<p>b</p>"),
            "{}",
            xml(&c)
        );
    }

    #[test]
    fn can_fold_follows_feishu() {
        let c = doc(concat!(
            "<title>T</title><h2>h</h2><p>plain</p><p>parent<p>child</p></p><ul><li>leaf</li><li folded=\"true\">gone</li></ul>",
            "<callout emoji=\"💡\"><ul><li>x<ul><li>y</li></ul></li></ul></callout>",
            "<table><tbody><tr><td><h2>in cell</h2></td></tr></tbody></table>"
        ));
        fn walk(list: &[Block], t: &str) -> Option<BlockId> {
            list.iter().find_map(|b| {
                let rows = match &b.kind {
                    BlockKind::Table(tb) => tb
                        .rows
                        .iter()
                        .flat_map(|r| r.iter())
                        .find_map(|cell| walk(&cell.blocks, t)),
                    _ => None,
                };
                (b.text.text == t)
                    .then_some(b.id)
                    .or(rows)
                    .or_else(|| walk(&b.children, t))
            })
        }
        let find = |t: &str| walk(&c.doc.blocks, t).unwrap();
        assert!(c.can_fold(find("h")));
        assert!(!c.can_fold(find("plain")));
        assert!(c.can_fold(find("parent")));
        assert!(!c.can_fold(find("leaf")));
        // A list item stays foldable while marked folded, even with no children.
        assert!(c.can_fold(find("gone")));
        assert!(!c.can_fold(find("x")));
        assert!(!c.can_fold(find("in cell")));
    }

    #[test]
    fn only_a_line_with_something_under_it_hides_lines() {
        let c = doc(concat!(
            "<title>T</title><h2>over text</h2><p>a</p><h2>over a smaller one</h2><h3>nothing under</h3>",
            "<h2>over nothing</h2><h2>parent</h2><ul><li>leaf</li><li>list<ul><li>child</li></ul></li></ul>",
            "<h2>last</h2>"
        ));
        let hides = |t: &str| {
            fn walk(list: &[Block], t: &str) -> Option<BlockId> {
                list.iter().find_map(|b| {
                    (b.text.text == t)
                        .then_some(b.id)
                        .or_else(|| walk(&b.children, t))
                })
            }
            c.hides_lines(walk(&c.doc.blocks, t).unwrap())
        };
        assert!(hides("over text"));
        assert!(hides("over a smaller one"));
        assert!(!hides("nothing under"));
        assert!(!hides("over nothing"));
        assert!(hides("parent"));
        assert!(hides("list"));
        assert!(!hides("leaf"));
        assert!(!hides("child"));
        assert!(!hides("a"));
        assert!(!hides("last"));
    }

    #[test]
    fn there_is_something_to_undo_only_after_an_edit() {
        let mut c = doc("<title>T</title><p>a</p>");
        let a = id(&c, 1);
        assert!(!c.can_undo());
        c.checkpoint(EditKind::Other);
        if let Some(t) = c.text_mut(a) {
            t.insert_plain(0, "x", Marks::default());
        }
        assert!(c.can_undo());
        assert!(c.undo());
        assert!(!c.can_undo());
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut c = doc("<title>T</title><p>a</p>");
        let a = id(&c, 1);
        for _ in 0..UNDO_STEPS + 10 {
            // Each step changes the document: an unchanged one opens no step.
            c.checkpoint(EditKind::Other);
            if let Some(t) = c.text_mut(a) {
                t.insert_plain(0, "x", Marks::default());
            }
        }
        assert_eq!(c.undo.len(), UNDO_STEPS);
        // Huge steps: memory wins, down to the minimum.
        for _ in 0..UNDO_MIN_STEPS + 5 {
            c.push_undo(Snapshot {
                doc: Document::default(),
                sel: c.sel,
                extras: vec![],
                bytes: UNDO_BYTES / 4,
            });
        }
        assert_eq!(c.undo.len(), UNDO_MIN_STEPS);
        assert!(c.undo());
    }

    #[test]
    fn unfolding_to_a_heading_is_saved() {
        let mut c = doc("<title>T</title><h1 folded=\"true\">A</h1><h2>B</h2><p>b1</p>");
        let b = c.doc.blocks[1].id;
        c.dirty = false;
        c.unfold_to(b);
        assert!(c.dirty);
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<h1>A</h1>\n<h2>B</h2>\n<p>b1</p>\n"
        );
        // Nothing hidden: nothing to save.
        c.dirty = false;
        c.unfold_to(b);
        assert!(!c.dirty);
    }

    #[test]
    fn folding_moves_hidden_caret_and_enter_skips_section() {
        let mut c = doc("<title>T</title><h1>A</h1><p>a1</p><h2>B</h2><p>b1</p><h1>C</h1>");
        let (a, b1) = (id(&c, 1), id(&c, 4));
        c.sel = Selection::caret(Pos::new(b1, 1));
        c.toggle_fold(a);
        assert!(c.dirty);
        assert_eq!(c.sel.head, Pos::new(a, 1));
        assert_eq!(c.units().len(), 3);
        c.enter();
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<h1 folded=\"true\">A</h1>\n<p>a1</p>\n<h2>B</h2>\n<p>b1</p>\n<h1></h1>\n<h1>C</h1>\n"
        );
    }

    #[test]
    fn undo_into_a_folded_block_puts_the_caret_on_the_fold() {
        // fuzz seed 1470: a selection inside a cell taken before an edit; the block holding one end
        // folded after it; undo put that end back in the hidden block (folds stay outside the
        // history), out of the cell's units, so the selection crossed the table's edge
        let mut c = doc(
            "<title>T</title><p>top</p><table><tbody><tr><td><p>A<p>B</p></p><p>C</p></td></tr></tbody></table>",
        );
        let (a, b, cc) = (id(&c, 2), id(&c, 3), id(&c, 4));
        c.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(cc, 1),
        };
        c.insert_text("x");
        c.toggle_fold(a);
        assert!(c.undo());
        assert_eq!(
            c.sel,
            Selection::caret(Pos::new(a, 1)),
            "the caret on the folded block, not in what it hides"
        );
        let us = c.units();
        assert!(
            us.iter().any(|u| u.id == a && u.scope.is_some()),
            "still in the cell"
        );
        assert!(c.redo());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        // with nothing hidden the selection comes back as it was
        let mut c = doc(
            "<title>T</title><p>top</p><table><tbody><tr><td><p>A<p>B</p></p><p>C</p></td></tr></tbody></table>",
        );
        let (b, cc) = (id(&c, 3), id(&c, 4));
        c.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(cc, 1),
        };
        c.insert_text("x");
        assert!(c.undo());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(b, 0),
                head: Pos::new(cc, 1)
            }
        );
    }

    #[test]
    fn backspace_at_body_start_stays_in_body() {
        // Text, empty or not, never goes into the title, and no undo step is spent.
        for body in ["abc", ""] {
            let mut c = doc(&format!("<title>T</title><p>{body}</p>"));
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            let steps = c.undo.len();
            c.backspace();
            c.delete_to_start();
            assert_eq!(xml(&c), format!("<title>T</title>\n<p>{body}</p>\n"));
            assert_eq!(c.sel.head, Pos::new(b, 0));
            assert_eq!(c.undo.len(), steps);
        }
        // An empty first line goes when text follows, caret moves down.
        let mut c = doc("<title>T</title><p></p><h2>x</h2>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<h2>x</h2>\n");
        assert_eq!(c.sel.head, Pos::new(id(&c, 1), 0));
        // Formatted blocks first turn into a paragraph, then stay put.
        for src in [
            "<ul><li>a</li></ul>",
            "<h1>a</h1>",
            "<blockquote><p>a</p></blockquote>",
            "<checkbox done=\"false\">a</checkbox>",
        ] {
            let mut c = doc(&format!("<title>T</title>{src}"));
            let first = c.units()[1].id;
            c.sel = Selection::caret(Pos::new(first, 0));
            c.backspace();
            assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n", "{src}");
            c.backspace();
            assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n", "{src}");
            assert_ne!(c.sel.head.block, TITLE);
        }
        // 退格键回到标题 brings the old merge back.
        let mut c = doc("<title>T</title><p>a</p>");
        c.backspace_to_title = true;
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.backspace();
        assert_eq!(c.doc.title.text, "Ta");
        assert_eq!(c.sel.head, Pos::new(TITLE, 1));
        // Delete at the end of the title still pulls the body up.
        let mut c = doc("<title>T</title><p>a</p><p>b</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        c.delete_forward();
        assert_eq!(xml(&c), "<title>Ta</title>\n<p>b</p>\n");
    }

    #[test]
    fn enter_leaves_a_one_child_callout_or_quote() {
        // A callout made by `/callout` holds one empty paragraph. Enter leaves
        // the container as it is and starts a paragraph below it.
        let start = "<title>T</title><callout emoji=\"!\"><p></p></callout>";
        let mut c = doc(start);
        let kid = id(&c, 1);
        c.sel = Selection::caret(Pos::new(kid, 0));
        c.enter();
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<callout emoji=\"!\">\n  <p></p>\n</callout>\n<p></p>\n"
        );
        assert_ne!(c.sel.head.block, kid, "the caret left the callout");
        assert_eq!(c.units().len(), 3);
        assert!(c.undo());
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<callout emoji=\"!\">\n  <p></p>\n</callout>\n",
            "one undo step"
        );
        assert_eq!(c.sel.head, Pos::new(kid, 0));

        // The same for a quote.
        let mut c = doc("<title>T</title><blockquote><p></p></blockquote>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.enter();
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<blockquote>\n  <p></p>\n</blockquote>\n<p></p>\n"
        );

        // With text above, the empty last child moves out, as before.
        let mut c = doc("<title>T</title><callout emoji=\"!\"><p>a</p><p></p></callout>");
        let empty = id(&c, 2);
        c.sel = Selection::caret(Pos::new(empty, 0));
        c.enter();
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<callout emoji=\"!\">\n  <p>a</p>\n</callout>\n<p></p>\n"
        );
        assert_eq!(c.sel.head.block, empty);
    }

    #[test]
    fn a_wiki_link_replaces_the_query_and_writes_brackets() {
        let mut c = doc("<title>T</title><p>See [[Ide</p>");
        let b = id(&c, 1);
        let end = c.len_of(b);
        c.sel = Selection::caret(Pos::new(b, end));
        assert!(c.insert_wikilink(b, 4..end, "Ideas", "Ideas").is_some());
        let t = c.text_of(b).unwrap();
        assert_eq!(t.text, "See Ideas");
        assert_eq!(
            t.spans().find_map(|(_, m)| m.link.clone()).as_deref(),
            Some("delu-wiki:Ideas")
        );
        assert!(
            crate::markdown::write_file(&c.doc, "", None).contains("See [[Ideas]]"),
            "the writer emits the link as written"
        );
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "See [[Ide");
    }

    #[test]
    fn enter_splits_and_backspace_merges() {
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        assert_eq!(c.units().len(), 3);
        // The seam spaces stay with neither half (beta.2 QA 12): the second
        // half never opens with one, and the merge puts the one the seam
        // needs back.
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "world");
        assert_eq!(c.text_of(b).unwrap().text, "hello");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world</p>\n");
        assert_eq!(c.sel.head, Pos::new(b, 5));
    }

    #[test]
    fn enter_after_the_space_trims_both_halves_and_merge_restores_one_space() {
        let mut c = doc("<title>T</title><p>hello world again</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 6));
        c.enter();
        assert_eq!(c.text_of(b).unwrap().text, "hello");
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "world again");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world again</p>\n");
        // The caret returns to its pre-split offset (after the restored space).
        assert_eq!(c.sel.head, Pos::new(b, 6));
    }

    #[test]
    fn enter_inside_a_word_merges_back_verbatim() {
        // No seam spaces to trim, and the merge restores the word exactly:
        // an accidental Enter + Backspace is a no-op.
        let mut c = doc("<title>T</title><p>mandates now</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 3));
        c.enter();
        assert_eq!(c.text_of(b).unwrap().text, "man");
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "dates now");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>mandates now</p>\n");
        assert_eq!(c.sel.head, Pos::new(b, 3));
    }

    #[test]
    fn title_split_and_merge_back_round_trips() {
        // Review r1 finding 2: the paragraph a title split creates merges
        // back with its seam space, while a genuinely separate first
        // paragraph still joins verbatim (C07-08, tested in
        // `text_merged_into_the_title_is_one_plain_line`).
        let mut c = doc("<title>Hello World</title><p>body text here</p>");
        c.backspace_to_title = true;
        c.sel = Selection::caret(Pos::new(TITLE, 5));
        c.enter();
        assert_eq!(c.doc.title.text, "Hello");
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "World");
        c.backspace();
        assert_eq!(c.doc.title.text, "Hello World");
        assert_eq!(c.sel.head, Pos::new(TITLE, 5));
    }

    #[test]
    fn a_run_of_spaces_at_the_caret_survives_split_and_merge() {
        let mut c = doc("<title>T</title><p>hello  world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 6));
        c.enter();
        assert_eq!(c.text_of(b).unwrap().text, "hello");
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "world");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello  world</p>\n");
    }

    #[test]
    fn split_seam_is_carried_to_a_fresh_core_by_its_halves() {
        // B2: a fresh parse (new block ids) rebinds the seam by the exact
        // adjacent half texts, when that pair occurs exactly once.
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "world");
        let mut fresh = doc(&xml(&c));
        let fresh_second = id(&fresh, 2);
        assert_ne!(fresh_second, c.sel.head.block, "fresh parse, new ids");
        fresh.carry_split_seam_from(&c);
        fresh.sel = Selection::caret(Pos::new(fresh_second, 0));
        fresh.backspace();
        assert_eq!(xml(&fresh), "<title>T</title>\n<p>hello world</p>\n");
        assert!(fresh.split_seam.is_none(), "consumed by the merge");
    }

    #[test]
    fn split_seam_is_dropped_when_halves_changed_or_ambiguous() {
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        // (a) One half edited in the fresh document: not carried, verbatim join.
        let mut edited = doc("<title>T</title><p>hello</p><p>world!</p>");
        edited.carry_split_seam_from(&c);
        assert!(edited.split_seam.is_none());
        let second = id(&edited, 2);
        edited.sel = Selection::caret(Pos::new(second, 0));
        edited.backspace();
        assert_eq!(xml(&edited), "<title>T</title>\n<p>helloworld!</p>\n");
        // (b) Two identical adjacent pairs: ambiguous, dropped, no space.
        let mut dup = doc("<title>T</title><p>hello</p><p>world</p><p>hello</p><p>world</p>");
        dup.carry_split_seam_from(&c);
        assert!(dup.split_seam.is_none(), "ambiguous pair must not bind");
    }

    #[test]
    fn split_seam_survives_intervening_typing_and_undo() {
        // Type in the second half, delete it again: merge restores the space.
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        c.insert_text("zq");
        c.backspace();
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello</p>\n<p>world</p>\n");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world</p>\n");
        // Type, undo the typing, merge.
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        c.break_coalescing();
        c.insert_text("zq");
        assert!(c.undo(), "undo the typing");
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "world");
        c.sel = Selection::caret(Pos::new(c.sel.head.block, 0));
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world</p>\n");
        // Undo the split itself, redo it, merge.
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        assert!(c.undo(), "undo the split");
        assert!(c.redo(), "redo the split");
        let second = c.sel.head.block;
        c.sel = Selection::caret(Pos::new(second, 0));
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world</p>\n");
    }

    #[test]
    fn split_seam_is_replaced_by_the_next_split_and_only_applied_on_exact_match() {
        let mut c = doc("<title>T</title><p>one two three</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 3));
        c.enter();
        // Split the second half again: the record now describes the new seam.
        let second = c.sel.head.block;
        c.sel = Selection::caret(Pos::new(second, 3));
        c.enter();
        let third = c.sel.head.block;
        c.sel = Selection::caret(Pos::new(third, 0));
        c.backspace();
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<p>one</p>\n<p>two three</p>\n",
            "second seam restored, first seam's space not invented"
        );
        // A mutated half blocks the restore: verbatim join, no wrong space.
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        let second = c.sel.head.block;
        c.sel = Selection::caret(Pos::new(second, 5));
        c.insert_text("!");
        c.sel = Selection::caret(Pos::new(second, 0));
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>helloworld!</p>\n");
    }

    #[test]
    fn carry_split_seam_from_does_not_override_a_valid_incoming_peer_seam() {
        // The incoming Core (peer clone) has its own seam; it wins over the
        // outgoing Core's when its halves still match exactly.
        let mut peer = doc("<title>T</title><p>peer seam here</p>");
        let pb = id(&peer, 1);
        peer.sel = Selection::caret(Pos::new(pb, 4));
        peer.enter();
        let peer_second = peer.sel.head.block;
        let mut outgoing = doc("<title>T</title><p>hello world</p>");
        let b = id(&outgoing, 1);
        outgoing.sel = Selection::caret(Pos::new(b, 5));
        outgoing.enter();
        peer.carry_split_seam_from(&outgoing);
        peer.sel = Selection::caret(Pos::new(peer_second, 0));
        peer.backspace();
        assert_eq!(xml(&peer), "<title>T</title>\n<p>peer seam here</p>\n");
    }

    #[test]
    fn merging_a_code_block_up_keeps_its_leading_spaces() {
        // Review r1 finding 4: the merge joins verbatim, so code indent the
        // user wrote survives merging up into a text block.
        let mut c = doc("<title>T</title><p>say</p><pre><code>  indented</code></pre>");
        let code_id = id(&c, 2);
        c.merge_into_previous(code_id);
        assert_eq!(xml(&c), "<title>T</title>\n<p>say  indented</p>\n");
    }

    #[test]
    fn code_enter_keeps_indent_and_down_leaves_last_block() {
        let mut c = doc("<title>T</title><pre lang=\"py\"><code>def f():\n    x</code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, c.len_of(b)));
        c.enter();
        c.insert_text("y");
        assert!(
            xml(&c).contains("<pre lang=\"python\"><code>def f():\n    x\n    y</code></pre>"),
            "{}",
            xml(&c)
        );
        let t = c.trailing_line();
        assert_ne!(t, b);
        assert_eq!(c.trailing_line(), t);
        assert!(xml(&c).ends_with("</pre>\n<p></p>\n"), "{}", xml(&c));
    }

    /// A copy from inside the title into the text: the blocks begin with the title's part, so
    /// a paste that reads them has every word the text has.
    #[test]
    fn a_copy_from_the_title_has_its_words_in_the_blocks() {
        let mut c = doc("<title>Green tea</title><p>Steep it.</p>");
        let line = c.units()[1].id;
        for (from, text, lines) in [
            (6, "tea\nSteep", vec!["tea", "Steep"]),
            (0, "Green tea\nSteep", vec!["Green tea", "Steep"]),
            // at the title's end none of its words are taken
            (9, "Steep", vec!["Steep"]),
        ] {
            c.sel = Selection {
                anchor: Pos::new(TITLE, from),
                head: Pos::new(line, 5),
            };
            let (copied, blocks) = c.copied().unwrap();
            assert_eq!(copied, text);
            let got: Vec<&str> = blocks.iter().map(|b| b.text.text.as_str()).collect();
            assert_eq!(got, lines);
        }
    }

    /// Nothing goes into code or the title that is no plain text, and asking takes nothing out.
    #[test]
    fn a_refused_insert_keeps_the_selected_words() {
        let mut c = doc("<title>Tea</title><pre><code>let tea = 1;</code></pre>");
        let code = c.units()[1].id;
        for block in [code, TITLE] {
            c.sel = Selection {
                anchor: Pos::new(block, 0),
                head: Pos::new(block, 3),
            };
            let before = c.doc.clone();
            let link = InlineDocLink {
                id: "a".into(),
                title: "A".into(),
            };
            assert!(c.insert_doc_link(&link).is_none());
            assert_eq!(c.doc, before);
            assert!(!c.can_undo());
        }
    }

    #[test]
    fn copy_text_has_no_markdown_marks() {
        let mut c = doc("<title>T</title><h2>Head</h2><p>a <b>b</b></p><ul><li>one</li></ul>");
        let us = c.units();
        assert!(c.copied().is_none());
        let marks = |t: &str| ["#", "- ", "**", "*", "`"].iter().any(|m| t.contains(m));
        // Inside one block: the text as it reads.
        c.sel = Selection {
            anchor: Pos::new(us[2].id, 0),
            head: Pos::new(us[2].id, 3),
        };
        assert_eq!(c.copied().unwrap().0, "a b");
        // Across blocks, from the title, or blocks selected: still the plain text.
        c.sel = Selection {
            anchor: Pos::new(us[1].id, 0),
            head: Pos::new(us[3].id, 3),
        };
        let t = c.copied().unwrap().0;
        assert!(
            !marks(&t) && t.contains("Head") && t.contains("a b") && t.contains("one"),
            "{t:?}"
        );
        c.sel = Selection {
            anchor: Pos::new(TITLE, 0),
            head: Pos::new(us[2].id, 1),
        };
        assert_eq!(c.copied().unwrap().0, "T\nHead\na");
        c.select_block(us[1].id);
        c.block_sel_move(true, true);
        c.block_sel_move(true, true);
        let (t, blocks) = c.copied().unwrap();
        assert!(
            !marks(&t) && t.contains("Head") && t.contains("a b") && t.contains("one"),
            "{t:?}"
        );
        assert_eq!(blocks.len(), 3);
    }

    #[test]
    fn caret_on_picture_copies_and_cuts_it() {
        let mut c = doc("<title>T</title><p>a</p><img href=\"x.png\"/><p>b</p>");
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[2].id, 0));
        let (_, blocks) = c.copied().expect("a clicked picture is selected");
        assert!(matches!(
            blocks[..],
            [Block {
                kind: BlockKind::Image { .. },
                ..
            }]
        ));
        assert!(c.caret_on_atomic());
        c.backspace();
        assert_eq!(c.doc.blocks.len(), 2);
        c.sel = Selection::caret(Pos::new(us[1].id, 1));
        assert!(!c.caret_on_atomic() && c.copied().is_none());
    }

    #[test]
    fn backspace_stays_inside_table_cells() {
        let src = "<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p><p>y</p></td></tr></table>";
        let mut c = doc(src);
        let us = c.units();
        // Start of the first cell: nothing happens, however often.
        c.sel = Selection::caret(Pos::new(us[2].id, 0));
        c.backspace();
        c.backspace();
        assert_eq!(xml(&c), xml(&doc(src)));
        assert!(!c.in_block_mode());
        // An empty first line of a cell goes; the next one takes the caret.
        c.sel = Selection::caret(Pos::new(us[3].id, 0));
        c.backspace();
        assert_eq!(c.sel.head, Pos::new(us[4].id, 0));
        assert!(xml(&c).contains("<td><p>y</p></td>"), "{}", xml(&c));
        // Then it stays put too.
        c.backspace();
        assert!(
            xml(&c).contains("<td><p>x</p></td><td><p>y</p></td>"),
            "{}",
            xml(&c)
        );
        assert_eq!(c.sel.head, Pos::new(us[4].id, 0));
        assert!(!c.in_block_mode());
        // Delete at the end of a cell doesn't pull the next one in.
        c.sel = Selection::caret(Pos::new(us[2].id, 1));
        c.delete_forward();
        assert!(
            xml(&c).contains("<td><p>x</p></td><td><p>y</p></td>"),
            "{}",
            xml(&c)
        );
    }

    #[test]
    fn backspace_in_empty_cell_selects_then_deletes_table() {
        let mut c = doc(
            "<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p></td></tr></table><p>cd</p>",
        );
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[3].id, 0));
        c.backspace();
        assert!(c.in_block_mode());
        assert!(xml(&c).contains("<table>"), "{}", xml(&c));
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
        // A nested table goes first, leaving the outer one.
        let mut c = doc(
            "<title>T</title><table><tr><td><table><tr><td><p></p></td></tr></table></td><td><p>y</p></td></tr></table>",
        );
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[1].id, 0));
        c.backspace();
        c.delete_selected_blocks();
        assert_eq!(xml(&c).matches("<table>").count(), 1, "{}", xml(&c));
    }

    #[test]
    fn backspace_after_table_selects_then_deletes_it() {
        let mut c = doc(
            "<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p></td></tr></table><p></p>",
        );
        let last = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(last, 0));
        // Empty line goes, table is selected.
        c.backspace();
        assert!(c.in_block_mode());
        assert!(xml(&c).contains("<table>"), "{}", xml(&c));
        assert!(!xml(&c).ends_with("<p></p>\n"), "{}", xml(&c));
        // Next Backspace (block mode) removes the table, caret lands on "ab".
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "ab");
        assert_eq!(c.sel.head.offset, 2);
        // And deletion keeps going through the text.
        c.backspace();
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "a");

        // A non-empty line after the table stays; only the table is selected.
        let mut c = doc("<title>T</title><table><tr><td><p>x</p></td></tr></table><p>keep</p>");
        let last = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(last, 0));
        c.backspace();
        assert!(c.in_block_mode());
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>keep</p>\n");
    }

    #[test]
    fn a_table_caption_survives_editing_saving_and_reopening() {
        let mut c = doc("<title>T</title><table><tr><td><p>a</p></td></tr></table><p>b</p>");
        let t = c.doc.blocks[0].id;
        // 编辑表注:界面按 Typing 检查点后直接改表字段。
        c.checkpoint(EditKind::Typing);
        let Some(b) = c.block_mut(t) else { panic!() };
        let BlockKind::Table(tt) = &mut b.kind else {
            panic!("table expected")
        };
        tt.caption = Some("材料 $x^2$".into());
        let saved = xml(&c);
        assert!(saved.contains("<table caption=\"材料 $x^2$\">"), "{saved}");
        // 保存后重开:表注仍在,原样再存一次一个字节都不变。
        let mut c2 = doc(&saved);
        let t2 = c2.doc.blocks[0].id;
        let BlockKind::Table(t2t) = &c2.doc.blocks[0].kind else {
            panic!()
        };
        assert_eq!(t2t.caption.as_deref(), Some("材料 $x^2$"));
        assert_eq!(xml(&c2), saved);
        // 清空表注等于没有:不写属性,读回是 None。
        c2.checkpoint(EditKind::Typing);
        let BlockKind::Table(t3) = &mut c2.block_mut(t2).unwrap().kind else {
            panic!()
        };
        t3.caption = None;
        assert!(!xml(&c2).contains("caption="), "{}", xml(&c2));
        // 撤销回到有表注的版本。
        assert!(c2.undo());
        assert!(xml(&c2).contains("caption=\"材料 $x^2$\""));
        // 最初那次编辑也只是一步撤销。
        assert!(c.undo());
        assert!(!xml(&c).contains("caption="));
    }

    #[test]
    fn delete_before_table_selects_it() {
        let mut c = doc("<title>T</title><p>ab</p><table><tr><td><p>x</p></td></tr></table>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        c.delete_forward();
        assert!(c.in_block_mode());
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
    }

    #[test]
    fn tab_steps_through_table_cells() {
        let mut c =
            doc("<title>T</title><table><tr><td><p></p></td><td><p></p></td></tr></table><p></p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        c.insert_text("a");
        assert!(c.cell_step(true));
        c.insert_text("b");
        assert!(c.cell_step(true));
        c.insert_text("c");
        assert!(c.cell_step(false));
        assert!(c.cell_step(false));
        c.insert_text("X");
        let out = xml(&c);
        assert!(out.contains("<td><p>aX</p></td>"), "{out}");
        assert!(out.contains("<td><p>b</p></td>"), "{out}");
        assert!(out.contains("<td><p>c</p></td>"), "{out}");
        assert_eq!(out.matches("<tr>").count(), 2, "{out}");
        let p = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(p, 0));
        assert!(!c.cell_step(true));
    }

    #[test]
    fn up_down_keep_the_table_column() {
        let row = |r: usize| {
            format!(
                "<tr>{}</tr>",
                ["A", "B", "C"]
                    .map(|k| format!("<td><p>{k}{r}</p></td>"))
                    .concat()
            )
        };
        let c = doc(&format!(
            "<title>T</title><p>before</p><table>{}{}{}</table><p>after</p>",
            row(1),
            row(2),
            row(3)
        ));
        let us = c.units();
        let at = |name: &str| {
            us.iter()
                .position(|u| c.text_of(u.id).is_some_and(|t| t.text == name))
                .unwrap()
        };
        let name = |k: Option<usize>| k.map(|k| c.text_of(us[k].id).unwrap().text.clone());
        assert_eq!(
            name(c.cell_vertical(&us, at("B2"), false).unwrap()).as_deref(),
            Some("B1")
        );
        assert_eq!(
            name(c.cell_vertical(&us, at("B2"), true).unwrap()).as_deref(),
            Some("B3")
        );
        assert_eq!(
            name(c.cell_vertical(&us, at("C1"), false).unwrap()).as_deref(),
            Some("before")
        );
        assert_eq!(
            name(c.cell_vertical(&us, at("A3"), true).unwrap()).as_deref(),
            Some("after")
        );
        assert_eq!(c.cell_vertical(&us, at("before"), true), None);
        let c = doc("<title>T</title><table><tr><td><p>a</p></td><td><p>b</p></td></tr></table>");
        let us = c.units();
        assert_eq!(c.cell_vertical(&us, 1, true), Some(None));
        // A cell holding two paragraphs steps between them first.
        let c = doc(
            "<title>T</title><table><tr><td><p>x</p><p>y</p></td></tr><tr><td><p>z</p></td></tr></table>",
        );
        let us = c.units();
        assert_eq!(c.cell_vertical(&us, 1, true), None);
        assert_eq!(c.cell_vertical(&us, 2, true), Some(Some(3)));
        assert_eq!(c.cell_vertical(&us, 3, false), Some(Some(2)));
    }

    #[test]
    fn a_space_typed_after_a_wide_or_non_breaking_space_is_safe() {
        // The word before the caret starts after the whole space character:
        // one byte past the start of a longer one is not a place to cut.
        for ws in ["\u{a0}", "\u{2003}", "\u{3000}"] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            c.insert_text(&format!("a{ws}b "));
            assert!(!c.autolink(), "{ws:?}");
            c.insert_text(&format!("{ws}www.a.com "));
            assert!(c.autolink(), "{ws:?}");
            assert!(
                xml(&c).contains("<a href=\"https://www.a.com\">www.a.com</a>"),
                "{ws:?}: {}",
                xml(&c)
            );
        }
    }

    #[test]
    fn typed_url_becomes_link() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.insert_text("见 www.a.com/x).");
        c.insert_text(" ");
        assert!(c.autolink());
        c.insert_text("https:// ");
        assert!(!c.autolink());
        assert!(
            xml(&c)
                .contains("<p>见 <a href=\"https://www.a.com/x\">www.a.com/x</a>). https:// </p>"),
            "{}",
            xml(&c)
        );
    }

    /// 中英文之间自动加空格 (#293): typing, IME commits of several characters,
    /// code blocks left alone; 整理本文空格 over title, folded, table and nested
    /// text in one undo step, the caret kept on its character.
    #[test]
    fn cjk_spacing_typed_and_whole_document() {
        let mut c = doc("<title>T</title><p>用</p><pre lang=\"go\"><code>中a</code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "用".len()));
        for s in ["i", "Phone", "拍了3张", " ", "a"] {
            c.insert_text(s);
            c.space_typed(s.len());
        }
        assert_eq!(c.text_of(b).unwrap().text, "用 iPhone 拍了 3 张 a");
        assert_eq!(c.sel.head.offset, c.text_of(b).unwrap().len());
        let code = id(&c, 2);
        c.sel = Selection::caret(Pos::new(code, "中a".len()));
        c.insert_text("文");
        assert!(!c.space_typed("文".len()));
        assert_eq!(c.text_of(code).unwrap().text, "中a文");

        let mut c = doc(
            "<title>标题v2</title><h2 folded=\"true\">折叠a</h2><p>藏b</p><table><tr><td><p>格c</p></td></tr></table><ul><li>一<ul><li>二d</li></ul></li></ul><pre><code>码e</code></pre>",
        );
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "折叠a".len()));
        let before = xml(&c);
        assert_eq!(c.space_document(), 5);
        let after = xml(&c);
        for t in ["标题 v2", "折叠 a", "藏 b", "格 c", "二 d", "码e"] {
            assert!(after.contains(t), "{t}: {after}");
        }
        assert_eq!(c.sel.head.offset, "折叠 a".len());
        assert_eq!(c.space_document(), 0);
        c.undo();
        assert_eq!(xml(&c), before);
    }

    #[test]
    fn list_enter_on_empty_exits() {
        let mut c = doc("<title>T</title><ul><li>a</li></ul>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.enter();
        c.enter();
        assert!(
            xml(&c).contains("<ul>\n  <li>a</li>\n</ul>\n<p></p>"),
            "{}",
            xml(&c)
        );
    }

    #[test]
    fn markdown_shortcuts() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        for ch in ["#", "#", " "] {
            c.insert_text(ch);
        }
        assert!(c.markdown_block_shortcut());
        assert!(matches!(
            c.kind_of(b),
            Some(BlockKind::Heading { level: 2, .. })
        ));
        c.insert_text("a**b*");
        assert!(!c.markdown_inline_shortcut());
        c.insert_text("*");
        assert!(c.markdown_inline_shortcut());
        assert_eq!(xml(&c), "<title>T</title>\n<h2>a<b>b</b></h2>\n");
        c.undo();
        assert_eq!(c.text_of(b).unwrap().text, "a**b**");
    }

    #[test]
    fn typed_callout_marker_converts_the_quote() {
        // `> ` wraps a quote; `[!note] ` then turns that quote into the
        // callout the file parse of the same line makes, marker stripped.
        // (`typed` fires the block shortcut on each space, as typing does.)
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "> ");
        assert!(
            matches!(c.doc.blocks[0].kind, BlockKind::Quote),
            "the quote wraps first: {}",
            xml(&c)
        );
        typed(&mut c, "[!note] ");
        let quote = c.doc.blocks[0].clone();
        assert!(
            matches!(&quote.kind, BlockKind::Callout { md: Some(m), .. } if m == "note"),
            "{:?} {}",
            quote.kind,
            xml(&c)
        );
        assert_eq!(c.text_of(b).unwrap().text, "", "the marker is gone");
        typed(&mut c, "body");
        assert!(xml(&c).contains("<callout"), "{}", xml(&c));
        // Enter right after the marker converts too, with the fold sign kept.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "> ");
        typed(&mut c, "[!tip]-");
        assert!(c.markdown_enter_shortcut(), "the marker converts on Enter");
        let quote = c.doc.blocks[0].clone();
        assert!(
            matches!(&quote.kind, BlockKind::Callout { md: Some(m), .. } if m == "tip-"),
            "{:?}",
            quote.kind
        );
        // Outside a quote, or malformed, the marker stays ordinary text.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "[!note] ");
        assert!(
            matches!(c.kind_of(b), Some(BlockKind::Text)),
            "no quote, no conversion: {}",
            xml(&c)
        );
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "> ");
        typed(&mut c, "[!no te] ");
        assert!(
            matches!(c.doc.blocks[0].kind, BlockKind::Quote),
            "a spaced type is not a marker: {}",
            xml(&c)
        );
    }

    #[test]
    fn markdown_equations() {
        for (typed_text, src) in [
            ("x $a^2$", Some("a^2")),
            ("x $$b$$", Some("b")),
            ("x$a$", None),
            ("$ $", None),
            ("价格：$5", None),
            ("$2$", Some("2")),
            ("x $0 < p < 2$", Some("0 < p < 2")),
            ("pay $5 and $10", None),
            ("pay $20 + $30", None),
            ("pay $5-$10", None),
            ("($5)/($10)", None),
            ("$.50 and $.75", None),
            ("价格：$5到$10", None),
            ("价格：$5，$10", None),
            ("lim x $0^+$", Some("0^+")),
            ("QPS：$1000 / 30 = 33$", Some("1000 / 30 = 33")),
            ("外推：$1 \\\\times 2 = 2$", Some("1 \\times 2 = 2")),
        ] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, typed_text);
            let t = c.text_of(b).unwrap().text.clone();
            match src {
                Some(src) => {
                    let at = t.rfind(EQUATION).unwrap();
                    assert_eq!(
                        c.equation_source(Pos::new(b, at)).as_deref(),
                        Some(src),
                        "{typed_text}"
                    );
                    assert_eq!(c.sel.head.offset, t.len());
                }
                None => assert!(!t.contains(EQUATION), "{typed_text}"),
            }
        }
    }

    /// #69: `$$` (or `$$$$`) typed first, the caret moved between them and the
    /// source typed there: an equation once the caret leaves, not before.
    #[test]
    fn equation_delimiters_first() {
        for (pair, inside, source) in [("$$", 1, "X_t"), ("$$$$", 2, "\\frac{a}{b}")] {
            for after in ["", " cd"] {
                let mut c = doc("<title>T</title><p></p>");
                let b = id(&c, 1);
                c.sel = Selection::caret(Pos::new(b, 0));
                typed(&mut c, &format!("ab {pair}{after}"));
                c.sel = Selection::caret(Pos::new(b, 3 + inside));
                typed(&mut c, source);
                assert!(!c.equation_on_leave(), "still inside");
                assert!(!c.text_of(b).unwrap().text.contains(EQUATION));
                let raw = c.text_of(b).unwrap().text.clone();
                c.sel = Selection::caret(Pos::new(b, raw.len()));
                assert!(c.equation_on_leave());
                assert_eq!(
                    c.equation_source(Pos::new(b, 3)).as_deref(),
                    Some(source.replace("\\\\", "\\").as_str())
                );
                assert_eq!(c.text_of(b).unwrap().text, format!("ab {EQUATION}{after}"));
                assert_eq!(
                    c.sel.head.offset,
                    c.text_of(b).unwrap().len(),
                    "the caret stays after the text"
                );
                assert!(!c.equation_on_leave(), "once");
                c.undo();
                assert_eq!(c.text_of(b).unwrap().text, raw);
            }
        }
        // Left by moving before the pair: the caret keeps its place.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "ab $$");
        c.sel = Selection::caret(Pos::new(b, 4));
        typed(&mut c, "y");
        c.sel = Selection::caret(Pos::new(b, 1));
        assert!(c.equation_on_leave());
        assert_eq!(c.sel.head.offset, 1);
        assert_eq!(c.equation_source(Pos::new(b, 3)).as_deref(), Some("y"));
    }

    /// What the typed closing `$` leaves alone stays text this way too: an
    /// amount, no boundary, an empty pair, a pair nobody typed in.
    #[test]
    fn equation_delimiters_first_rules() {
        for (text, inside, typed_in) in [("$$", 1, "5 and 6 "), ("x$$", 2, "a"), ("$ $", 1, "")] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, text);
            c.sel = Selection::caret(Pos::new(b, inside));
            typed(&mut c, typed_in);
            let len = c.text_of(b).unwrap().len();
            c.sel = Selection::caret(Pos::new(b, len));
            assert!(!c.equation_on_leave(), "{text} {typed_in}");
            assert!(
                !c.text_of(b).unwrap().text.contains(EQUATION),
                "{text} {typed_in}"
            );
        }
        let mut c = doc("<title>T</title><p>$a$ b</p>");
        let b = id(&c, 1);
        // The caret only passing through: nothing typed between the pair.
        c.sel = Selection::caret(Pos::new(b, 1));
        assert!(!c.equation_on_leave());
        c.sel = Selection::caret(Pos::new(b, 5));
        assert!(!c.equation_on_leave());
    }

    #[test]
    fn equation_edits_coalesce() {
        let mut c = doc("<title>T</title><p>ab</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        let p = c.insert_equation("").unwrap();
        c.break_coalescing();
        for s in ["x", "x^", "x^2"] {
            c.set_equation_source(p, s);
        }
        assert_eq!(c.equation_source(p).as_deref(), Some("x^2"));
        c.undo();
        assert_eq!(c.equation_source(p).as_deref(), Some(""));
        c.undo();
        assert_eq!(c.text_of(b).unwrap().text, "ab");
    }

    #[test]
    fn tab_indents_under_previous() {
        let mut c = doc("<title>T</title><ul><li>a</li><li>b</li><li>c</li></ul>");
        let b = id(&c, 2);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.indent();
        assert_eq!(c.doc.blocks.len(), 2);
        assert_eq!(c.doc.blocks[0].children.len(), 1);
        c.outdent();
        assert_eq!(c.doc.blocks.len(), 3);
    }

    #[test]
    fn cross_block_delete() {
        let mut c = doc("<title>T</title><p>abc</p><hr/><h1>def</h1>");
        let a = id(&c, 1);
        let d = id(&c, 3);
        c.sel = Selection {
            anchor: Pos::new(a, 1),
            head: Pos::new(d, 2),
        };
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>af</p>\n");
    }

    #[test]
    fn ordered_numbering() {
        let c = doc(
            "<title>T</title><ol><li>a</li><li>b</li></ol><p>x</p><ol><li seq=\"5\">c</li><li>d</li></ol>",
        );
        let bl = &c.doc.blocks;
        assert_eq!(ordered_number(bl, 1), 2);
        assert_eq!(ordered_number(bl, 4), 6);
        assert_eq!(ordered_marker(3, 1), "c.");
        assert_eq!(ordered_marker(4, 2), "iv.");
    }

    #[test]
    fn paste_multiline() {
        let mut c = doc("<title>T</title><p>xy</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        c.paste_text("1\n2\n3");
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<p>x1</p>\n<p>2</p>\n<p>3y</p>\n"
        );
        assert_eq!(c.sel.head.offset, 1);
    }

    #[test]
    fn paste_markdown_targets() {
        // An empty paragraph gets block rules.
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.paste_markdown("# H\n- a\n**b**");
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<h1>H</h1>\n<ul>\n  <li>a</li>\n</ul>\n<p><b>b</b></p>\n"
        );
        // A non-empty one only inline rules, one paragraph per line.
        let mut c = doc("<title>T</title><p>xy</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.paste_markdown("# H\n**b**");
        assert_eq!(xml(&c), "<title>T</title>\n<p>x# H</p>\n<p><b>b</b>y</p>\n");
        // The title takes the first line; the rest starts the body.
        let mut c = doc("<title>T</title><p>body</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        c.paste_markdown("A\nB");
        assert_eq!(xml(&c), "<title>TA</title>\n<p>B</p>\n<p>body</p>\n");
        assert_eq!(c.sel.head, Pos::new(id(&c, 1), 1));
    }

    #[test]
    fn paste_markdown_display_math_into_nonempty_block() {
        let mut c = doc("<title>T</title><p>x</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.paste_markdown("$$\nV = I R\n$$\nafter");
        assert_eq!(c.doc.blocks[0].text.text, "x");
        assert_eq!(c.doc.blocks[1].text.text, EQUATION);
        let equation = c
            .doc
            .blocks
            .iter()
            .find(|b| b.text.text == EQUATION)
            .unwrap();
        assert_eq!(
            c.equation_source(Pos::new(equation.id, 0)).as_deref(),
            Some("V = I R")
        );
        assert!(c.doc.blocks.iter().any(|b| b.text.text == "after"));
    }

    #[test]
    fn paste_images_at_selection_undo_and_round_trip() {
        for (body, range, before, after) in [
            ("前后", 3..3, "前", "后"),
            ("前删除后", 3..9, "前", "后"),
            ("", 0..0, "", ""),
        ] {
            let mut c = doc(&format!("<title>T</title><p>{body}</p>"));
            let p = id(&c, 1);
            c.sel = Selection {
                anchor: Pos::new(p, range.start),
                head: Pos::new(p, range.end),
            };
            let original = xml(&c);
            let selection = c.sel;
            let images = crate::docxml::parse(
                "<title></title><img src=\"a.png\"/><img src=\"b.png\"/><p></p>",
            )
            .unwrap();
            c.paste_blocks(images.blocks);
            let blocks = &c.doc.blocks;
            let first = usize::from(!before.is_empty());
            assert_eq!(blocks.len(), first + 3);
            if first > 0 {
                assert_eq!(blocks[0].text.text, before);
            }
            assert!(matches!(&blocks[first].kind, BlockKind::Image { src, .. } if src == "a.png"));
            assert!(
                matches!(&blocks[first + 1].kind, BlockKind::Image { src, .. } if src == "b.png")
            );
            assert_eq!(blocks[first + 2].text.text, after);
            assert_eq!(c.sel, Selection::caret(Pos::new(blocks[first + 2].id, 0)));
            let pasted = xml(&c);
            assert_eq!(xml(&doc(&pasted)), pasted);
            assert!(c.undo());
            assert_eq!(xml(&c), original);
            assert_eq!(c.sel, selection);
            assert!(c.redo());
            assert_eq!(xml(&c), pasted);
        }
    }

    /// Each kind a paragraph carries and the words code holds for it.
    const WRITTEN: [(&str, &str); 10] = [
        (
            "<a href=\"https://a.com/x\">link</a>",
            "[link](https://a.com/x)",
        ),
        (
            "<a href=\"https://a.com\">https://a.com</a>",
            "https://a.com",
        ),
        (
            "<a href=\"obsidian://open\">there</a>",
            "[there](obsidian://open)",
        ),
        (
            "<time expire-time=\"1761200000000\">10/23/2026</time>",
            "10/23/2026",
        ),
        (
            "<source path=\"/a/my c.pdf\" name=\"c.pdf\"/>",
            "[c.pdf](/a/my%20c.pdf)",
        ),
        ("<latex>x^2</latex>", "$x^2$"),
        (
            "<cite type=\"doc\" href=\"../Plans/\">Plans</cite>",
            "[Plans](../Plans/)",
        ),
        (
            "<button action=\"OpenLink\" src=\"https://a.com/go\">Go</button>",
            "[Go](https://a.com/go)",
        ),
        ("<footnote-ref id=\"1\"/>", "[^1]"),
        ("<b>bold</b>", "bold"),
    ];

    fn code_kind() -> BlockKind {
        BlockKind::Code {
            lang: "plaintext".into(),
            caption: None,
            wrap: false,
            show_code: false,
        }
    }

    #[test]
    fn turning_a_line_into_code_writes_out_its_chips_and_links() {
        for (rich, words) in WRITTEN {
            for fence in [false, true] {
                let lead = if fence { "```" } else { "" };
                let mut c = doc(&format!("<title>T</title><p>{lead}a {rich} b_*</p>"));
                let p = id(&c, 1);
                let before = xml(&c);
                if fence {
                    c.sel = Selection::caret(Pos::new(p, 3));
                    assert!(c.markdown_enter_shortcut(), "{rich}");
                } else {
                    c.sel = Selection::caret(Pos::new(p, c.len_of(p)));
                    c.turn_into(&[p], code_kind());
                    // The caret stays by its word.
                    assert_eq!(c.sel.head.offset, c.len_of(p), "{rich}");
                }
                let held = RichText::plain(format!("a {words} b_*"));
                assert_eq!(c.text_of(p), Some(&held), "{rich}");
                // Back to a paragraph the words stay words.
                c.turn_into(&[p], BlockKind::Text);
                assert_eq!(c.text_of(p), Some(&held), "{rich}");
                assert!(c.undo() && c.undo());
                assert_eq!(xml(&c), before, "{rich}");
            }
        }
    }

    /// What a copy puts in the plain text, for each chip: what it shows, with no address or
    /// marks.
    const SAID: &[(&str, &str)] = &[
        (
            "<time expire-time=\"1761200000000\">10/23/2026</time>",
            "10/23/2026",
        ),
        ("<source path=\"/a/my c.pdf\" name=\"c.pdf\"/>", "c.pdf"),
        ("<latex>x_1</latex>", "x_1"),
        (
            "<cite type=\"doc\" doc-id=\"d1\" file-type=\"docx\">Plans_2</cite>",
            "Plans_2",
        ),
        ("<a href=\"https://x.y/\">the *site*</a>", "the *site*"),
        (
            "<button action=\"OpenLink\" src=\"https://a.com/go\">Go</button>",
            "Go",
        ),
        ("<footnote-ref id=\"1\"/>", "[^1]"),
    ];

    #[test]
    fn a_copy_says_what_each_chip_shows() {
        for (rich, words) in SAID {
            let mut c = doc(&format!(
                "<title>T</title><p>a {rich} b</p><p>c {rich} d</p>"
            ));
            let (p, q) = (id(&c, 1), id(&c, 2));
            let want = format!("a {words} b");
            // A selection in the words.
            c.sel = Selection {
                anchor: Pos::new(p, 0),
                head: Pos::new(p, c.len_of(p)),
            };
            assert_eq!(c.copied().unwrap().0, want, "{rich}");
            // Across paragraphs, all of it, and whole blocks.
            let both = format!("{want}\nc {words} d");
            c.sel.head = Pos::new(q, c.len_of(q));
            assert_eq!(c.copied().unwrap().0, both, "{rich}");
            assert_eq!(c.copied_all().unwrap().0, both, "{rich}");
            c.select_blocks(p, q);
            assert_eq!(c.copied().unwrap().0, both, "{rich}");
            // Several selections.
            c.block_sel = None;
            c.sel = Selection {
                anchor: Pos::new(p, 0),
                head: Pos::new(p, c.len_of(p)),
            };
            c.extras = vec![Selection {
                anchor: Pos::new(q, 0),
                head: Pos::new(q, c.len_of(q)),
            }];
            assert_eq!(c.copied().unwrap().0, both, "{rich}");
        }
    }

    #[test]
    fn a_copied_mention_says_the_title_its_chip_shows() {
        let mut c = doc(
            "<title>T</title><p><cite type=\"doc\" doc-id=\"d1\" file-type=\"docx\">Old</cite></p>",
        );
        c.title_of = Some(std::rc::Rc::new(|id| (id == "d1").then(|| "New".into())));
        let p = id(&c, 1);
        c.sel = Selection {
            anchor: Pos::new(p, 0),
            head: Pos::new(p, c.len_of(p)),
        };
        assert_eq!(c.copied().unwrap().0, "New");
    }

    #[test]
    fn a_file_in_code_is_named_as_the_view_says() {
        let mut c = doc("<title>T</title><p><source path=\"/lib/a/c.pdf\" name=\"c.pdf\"/></p>");
        c.address_of = Some(std::rc::Rc::new(|_| Some("c.pdf".into())));
        let p = id(&c, 1);
        c.turn_into(&[p], code_kind());
        assert_eq!(c.text_of(p).unwrap().text, "[c.pdf](c.pdf)");
    }

    #[test]
    fn pasting_into_code_writes_out_chips_and_links() {
        for (rich, words) in WRITTEN {
            let mut c = doc("<title>T</title><pre lang=\"plaintext\"><code>x </code></pre>");
            let p = id(&c, 1);
            let before = xml(&c);
            c.sel = Selection::caret(Pos::new(p, 2));
            let src = doc(&format!("<title></title><p>{rich}</p>"));
            c.paste_blocks(src.doc.blocks);
            assert_eq!(c.text_of(p).unwrap().text, format!("x {words}"));
            assert!(c.undo());
            assert_eq!(xml(&c), before, "{rich}");
        }
    }

    /// A picture, a file card and a divider are written as lines; a countdown has no words and
    /// stays a block, after the code.
    #[test]
    fn pasting_blocks_without_words_into_code_keeps_them() {
        let mut c = doc("<title>T</title><pre lang=\"plaintext\"><code></code></pre>");
        let p = id(&c, 1);
        let before = xml(&c);
        c.sel = Selection::caret(Pos::new(p, 0));
        let src = doc("<title></title><img src=\"a b.png\" caption=\"cat\"/>\
             <figure view-type=\"Card\"><source path=\"/a/c.zip\" name=\"c.zip\"/></figure>\
             <hr/><countdown duration=\"60000\" start-time=\"0\" notify=\"false\" color=\"blue\" timing=\"false\"/>\
             <ul><li>one<ul><li>two</li></ul></li></ul>");
        c.paste_blocks(src.doc.blocks);
        assert_eq!(
            c.text_of(p).unwrap().text,
            "![cat](a%20b.png)\n[c.zip](/a/c.zip)\n---\none\n  two"
        );
        assert!(matches!(c.doc.blocks[1].kind, BlockKind::Countdown(_)));
        assert!(c.undo());
        assert_eq!(xml(&c), before);
    }

    #[test]
    fn pasting_lines_into_the_title_keeps_the_lines_nested_under_the_first() {
        let mut c = doc("<title>T</title><p>end</p>");
        let before = xml(&c);
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        let src = doc(
            "<title></title><ul><li>one<ul><li>under<ul><li>deeper</li></ul></li></ul></li><li>two</li></ul>",
        );
        c.paste_blocks(src.doc.blocks);
        assert_eq!(c.doc.title.text, "Tone");
        assert_eq!(c.doc.plain_text(), "under\ndeeper\ntwo\nend");
        assert!(c.undo());
        assert_eq!(xml(&c), before);
    }

    /// A headline copied from the web is a link: its words are the title.
    #[test]
    fn a_pasted_headline_with_a_link_is_the_title() {
        let mut c = doc("<title>old</title><p>end</p>");
        c.sel = Selection {
            anchor: Pos::new(TITLE, 0),
            head: Pos::new(TITLE, 3),
        };
        let src = doc("<title></title><h1><a href=\"https://a.com\">The news</a></h1><p>more</p>");
        c.paste_blocks(src.doc.blocks);
        assert_eq!(c.doc.title.text, "The news");
        assert_eq!(c.doc.plain_text(), "more\nend");
    }

    /// The title takes a first line only when its words are all there is to it.
    #[test]
    fn a_pasted_line_the_title_cannot_hold_goes_below_it() {
        let cannot = CARRIED
            .iter()
            .skip(1)
            .map(|r| format!("<p>{r}<ul><li>under</li></ul></p>"))
            .chain([
                "<img src=\"a.png\"/>".into(),
                "<blockquote><p>said</p></blockquote>".into(),
                "<table><tr><td><p>cell</p></td></tr></table>".into(),
            ]);
        for first in cannot {
            let mut c = doc("<title>T</title><p>end</p>");
            let before = xml(&c);
            c.sel = Selection::caret(Pos::new(TITLE, 1));
            let src = doc(&format!("<title></title>{first}"));
            let text = src.doc.plain_text();
            c.paste_blocks(src.doc.blocks.clone());
            assert_eq!(c.doc.title.text, "T", "{first}");
            assert_eq!(c.doc.blocks.len(), 2, "{first}");
            assert_eq!(
                std::mem::discriminant(&c.doc.blocks[0].kind),
                std::mem::discriminant(&src.doc.blocks[0].kind),
                "{first}"
            );
            assert_eq!(c.doc.blocks[0].text, src.doc.blocks[0].text, "{first}");
            assert_eq!(c.doc.plain_text(), format!("{text}\nend").trim_start());
            assert!(c.undo());
            assert_eq!(xml(&c), before, "{first}");
        }
    }

    #[test]
    fn paste_blocks_into_code_flattens() {
        let mut c = doc("<title>T</title><pre lang=\"python\"><code></code></pre>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        let src = crate::docxml::parse(
            "<title>x</title><ul><li><b>a</b><ul><li>b</li></ul></li></ul><p>c</p>",
        )
        .unwrap();
        c.paste_blocks(src.blocks);
        assert_eq!(c.text_of(id(&c, 1)).unwrap().text, "a\n  b\nc");
    }

    #[test]
    fn paste_table_into_table() {
        let mut c = doc(
            "<title>T</title><table><tbody><tr><td><p>1</p></td><td><p>2</p></td></tr></tbody></table>",
        );
        let cell = id(&c, 2);
        c.sel = Selection::caret(Pos::new(cell, 0));
        let src = crate::docxml::parse("<title>x</title><table><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p>c</p></td><td><p>d</p></td></tr></tbody></table>").unwrap();
        c.paste_blocks(src.blocks);
        let t = c.doc.blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Table(t) => Some(t.clone()),
            _ => None,
        });
        let t = t.unwrap();
        let cells: Vec<String> = t
            .cells()
            .map(|(_, _, c)| c.blocks[0].text.text.clone())
            .collect();
        assert_eq!((t.rows.len(), t.ncols()), (2, 3));
        assert_eq!(cells, ["1", "a", "b", "", "c", "d"]);
        assert!(c.cell_sel.is_some());
        // Anything else with a table drops it, with a notice.
        let mut c = doc("<title>T</title><table><tbody><tr><td><p>1</p></td></tr></tbody></table>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        let src = crate::docxml::parse(
            "<title>x</title><p>p</p><table><tbody><tr><td><p>a</p></td></tr></tbody></table>",
        )
        .unwrap();
        c.paste_blocks(src.blocks);
        assert_eq!(c.notice, Some("Tables can't be pasted here"));
        assert_eq!(c.text_of(id(&c, 1)).unwrap().text, "1p");
    }

    fn typed(c: &mut Core, s: &str) {
        for ch in s.chars() {
            c.insert_text(&ch.to_string());
            if ch == ' ' {
                c.markdown_block_shortcut();
            }
            if ch == '-' || ch == ' ' {
                c.markdown_divider();
            }
            c.markdown_inline_shortcut();
        }
    }

    /// `---`, `key: value` lines and `---` typed at the top of a note are its front matter.
    #[test]
    fn front_matter_typed_at_the_top_is_kept() {
        let mut c = doc("<title>T</title><p></p>");
        let first = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(first, 0));
        typed(&mut c, "---");
        typed(&mut c, "title: Front matter test");
        c.enter();
        typed(&mut c, "tags: qa");
        c.enter();
        typed(&mut c, "---");
        let typed_blocks = c.doc.blocks.clone();
        assert!(c.take_front_matter());
        let front = "---\ntitle: Front matter test\ntags: qa\n---\n";
        let kept = c.doc.front.clone().unwrap();
        assert_eq!((kept.was.as_str(), kept.now.as_str()), ("", front));
        assert_eq!(c.doc.blocks.len(), 1);
        assert_eq!(c.sel, Selection::caret(Pos::new(c.doc.blocks[0].id, 0)));
        // One Undo: exactly what was typed, and nothing for the file.
        c.undo();
        assert_eq!(c.doc.blocks, typed_blocks);
        let back = c.doc.front.clone().unwrap();
        assert_eq!((back.was.as_str(), back.now.as_str()), (front, ""));
        c.redo();
        assert_eq!(c.doc.front.clone().unwrap().now, front);
    }

    /// A divider, ordinary words and another divider are what they look like.
    #[test]
    fn a_thematic_break_and_words_are_not_front_matter() {
        for lines in [
            &["Some words."][..],
            &["title: x", "and then words"],
            &["no space:here"],
            &["two words: x"],
            &["Note: this matters"],
            &["tags: qa", "Then: we left"],
            &["注意: 这很重要"],
            &["2026: the year"],
            &[""],
        ] {
            let mut c = doc("<title>T</title><p></p>");
            c.sel = Selection::caret(Pos::new(c.doc.blocks[0].id, 0));
            typed(&mut c, "---");
            for line in lines {
                typed(&mut c, line);
                c.enter();
            }
            typed(&mut c, "---");
            assert!(!c.take_front_matter(), "{lines:?}");
            assert_eq!(c.doc.front, None);
        }
    }

    /// Typing as the app does it, with smart punctuation (W5).
    fn typed_smart(c: &mut Core, s: &str) {
        for ch in s.chars() {
            c.insert_text(&ch.to_string());
            if ch == '-' || ch == ' ' {
                c.markdown_divider();
            }
            c.typographic_shortcut();
        }
    }

    /// W5: `--`, `...` and quotes become their typographic glyphs; a divider,
    /// code and an inline code run keep what was typed.
    #[test]
    fn smart_punctuation_curls_dashes_and_quotes() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(
            &mut c,
            "He said -- and then stopped... She said \"hi\" and 'bye', don't.",
        );
        assert_eq!(
            c.text_of(b).unwrap().text,
            "He said \u{2014} and then stopped\u{2026} She said \u{201c}hi\u{201d} and \u{2018}bye\u{2019}, don\u{2019}t."
        );
        // W5 (QA 57): the substitution is its own step. The first ⌘Z gives back the typed
        // character, and only the next one undoes the run that led to it.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "don");
        c.break_coalescing();
        c.insert_text("'");
        assert_eq!(c.typographic_shortcut(), Some(Typographic::Apostrophe));
        assert_eq!(c.text_of(b).unwrap().text, "don\u{2019}");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "don'");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "don");
        // A run typed before the substitution is one step, and the dashes are the next.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "so --");
        assert_eq!(c.text_of(b).unwrap().text, "so \u{2014}");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "so --");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "");
        // Typing after the substitution is a step of its own, not part of the one before it.
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "a--b");
        assert_eq!(c.text_of(b).unwrap().text, "a\u{2014}b");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "a\u{2014}");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "a--");
        assert!(c.undo());
        assert_eq!(
            c.text_of(b).unwrap().text,
            "",
            "the run before the substitution is one step"
        );
        // A divider in the making stays three dashes (the block shortcut takes it).
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "---");
        assert!(!xml(&c).contains('\u{2014}'), "{}", xml(&c));
        // A code block never curls.
        let mut c = doc("<title>T</title><pre lang=\"plaintext\"><code></code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "a--b");
        assert_eq!(c.text_of(b).unwrap().text, "a--b");
        // Nor does an inline code run.
        let mut c = doc("<title>T</title><p>a<code>bc</code></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 2));
        typed_smart(&mut c, "--");
        assert_eq!(c.text_of(b).unwrap().text, "ab--c");
    }

    /// QA 59: redo is the mirror of undo across a substitution. The first redo puts the typed
    /// characters back and the next the glyph, never a half-restored run.
    #[test]
    fn redo_across_a_substitution_restores_the_glyph() {
        // (typed, the glyph it ends in)
        for (typed, glyph) in [
            ("wait...", "wait\u{2026}"),
            ("so --", "so \u{2014}"),
            ("don'", "don\u{2019}"),
        ] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed_smart(&mut c, typed);
            let text = |c: &Core| c.text_of(b).map(|t| t.text.clone()).unwrap_or_default();
            assert_eq!(text(&c), glyph);
            assert!(c.undo(), "undo the substitution");
            assert_eq!(text(&c), typed);
            assert!(c.redo(), "redo the substitution");
            assert_eq!(
                text(&c),
                glyph,
                "one redo restores the glyph, not the typed run"
            );
            // Undoing the typing itself, then redoing both steps, lands back on the glyph too.
            assert!(c.undo());
            assert!(c.undo(), "the run that led to the substitution");
            assert!(!text(&c).contains('\u{2026}') && !text(&c).contains('\u{2014}'));
            assert!(c.redo());
            assert_eq!(text(&c), typed);
            assert!(c.redo());
            assert_eq!(text(&c), glyph);
        }
    }

    /// QA 59: one tap of undo is one visible change. Walking a typed run with substitutions
    /// never lands on a step that leaves the text as it was.
    #[test]
    fn every_undo_and_redo_step_changes_the_text() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed_smart(&mut c, "He said -- and stopped... \"oh\"");
        let text = |c: &Core| c.text_of(b).map(|t| t.text.clone()).unwrap_or_default();
        let start = text(&c);
        let mut back = vec![start.clone()];
        while c.undo() {
            let now = text(&c);
            assert_ne!(
                now,
                *back.last().unwrap(),
                "an undo step that changes nothing"
            );
            back.push(now);
        }
        assert_eq!(back.last().map(String::as_str), Some(""));
        for want in back.iter().rev().skip(1) {
            assert!(c.redo(), "redo back through the same steps");
            assert_eq!(&text(&c), want);
        }
    }

    /// QA 59: an IME committing the composition the document already holds is not an edit. It
    /// opens no undo step that undoes nothing, so one tap still undoes one visible change.
    #[test]
    fn a_commit_of_the_same_text_opens_no_empty_undo_step() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "so ");
        // The composition is already in the document (the IME path replaces the marked range),
        // and the commit types the same characters over it.
        c.replace_in_block(b, 3..3, "--...");
        assert_eq!(c.text_of(b).unwrap().text, "so --...");
        c.sel = Selection {
            anchor: Pos::new(b, 3),
            head: Pos::new(b, 8),
        };
        c.insert_text("--...");
        assert_eq!(
            c.text_of(b).unwrap().text,
            "so --...",
            "the commit changes nothing"
        );
        // The first undo takes the run, not an empty step.
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "");
        assert!(c.redo());
        assert_eq!(c.text_of(b).unwrap().text, "so --...");
    }

    #[test]
    fn typing_in_two_paragraphs_is_two_undo_steps() {
        let mut c = doc("<title>T</title><p></p><p></p>");
        let (one, two) = (id(&c, 1), id(&c, 2));
        let words = |c: &Core| [one, two].map(|b| c.text_of(b).unwrap().text.clone());
        c.sel = Selection::caret(Pos::new(one, 0));
        typed(&mut c, "first");
        c.sel = Selection::caret(Pos::new(two, 0));
        typed(&mut c, "second");
        assert!(c.undo());
        assert_eq!(words(&c), ["first", ""]);
        assert!(c.undo());
        assert_eq!(words(&c), ["", ""]);
    }

    #[test]
    fn typing_after_a_pause_is_its_own_undo_step() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "before");
        // the writer stops: the last keystroke is as old as the pause that ends a step
        let last = c.last_edit.as_mut().expect("the last keystroke");
        last.1 = last
            .1
            .checked_sub(Duration::from_millis(700))
            .expect("a moment before now");
        typed(&mut c, " after");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "before");
        assert!(c.undo());
        assert_eq!(c.text_of(b).unwrap().text, "");
    }

    #[test]
    fn markdown_block_triggers() {
        let cases = [
            ("- ", "<ul>\n  <li></li>\n</ul>"),
            ("+ ", "<ul>\n  <li></li>\n</ul>"),
            ("3. ", "<ol>\n  <li seq=\"3\"></li>\n</ol>"),
            ("1。 ", "<ol>\n  <li></li>\n</ol>"),
            ("【】 ", "<checkbox"),
            ("> ", "<blockquote>"),
            ("```rust ", "<pre lang=\"rust\""),
            ("--- ", "<hr/>"),
            ("*** ", "<hr/>"),
        ];
        for (input, want) in cases {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
        }
        // Full-width markers from a Chinese input method, then a half-width space.
        for (input, want) in [
            ("＃ ", "<h1>"),
            ("＃＃＃ ", "<h3>"),
            ("－ ", "<ul>\n  <li></li>\n</ul>"),
            ("＋ ", "<ul>\n  <li></li>\n</ul>"),
            ("＊ ", "<ul>\n  <li></li>\n</ul>"),
            ("—— ", "<ul>\n  <li></li>\n</ul>"),
            ("1． ", "<ol>\n  <li></li>\n</ol>"),
            ("3． ", "<ol>\n  <li seq=\"3\"></li>\n</ol>"),
            ("＞ ", "<blockquote>"),
            ("｜ ", "<blockquote>"),
            ("···rust ", "<pre lang=\"rust\""),
        ] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
            assert!(
                !xml(&c).contains(input.trim_end()),
                "{input:?} -> {}",
                xml(&c)
            );
        }
        // Not a marker: full-width text stays as typed.
        for input in ["＃标题 ", "——破折号 ", "中＃ ", "1．5 ", "· ", "·· "] {
            let mut c = doc("<title>T</title><p></p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            typed(&mut c, input);
            assert_eq!(
                xml(&c),
                format!("<title>T</title>\n<p>{input}</p>\n"),
                "{input:?}"
            );
        }
        // "[x] " stays literal.
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        typed(&mut c, "[x] ");
        assert!(xml(&c).contains("<p>[x] </p>"), "{}", xml(&c));
    }

    #[test]
    fn markdown_full_width_markers() {
        // Typed in front of existing text: the text stays, ⌘Z brings back the marker as typed.
        let mut c = doc("<title>T</title><p>a<b>bc</b></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "＃＃ ");
        assert_eq!(xml(&c), "<title>T</title>\n<h2>a<b>bc</b></h2>\n");
        c.undo();
        assert_eq!(xml(&c), "<title>T</title>\n<p>＃＃ a<b>bc</b></p>\n");
        // Mid-paragraph is not a line start.
        let mut c = doc("<title>T</title><p>中文</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "中".len()));
        typed(&mut c, "＞ ");
        assert_eq!(xml(&c), "<title>T</title>\n<p>中＞ 文</p>\n");
        // "···lang" + Enter, like "```lang" + Enter; the text after the caret stays.
        let mut c = doc("<title>T</title><p>x</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "···java");
        assert!(c.markdown_enter_shortcut());
        assert!(
            matches!(c.kind_of(b), Some(BlockKind::Code { lang, .. }) if lang == "Java"),
            "{}",
            xml(&c)
        );
        assert_eq!(c.text_of(b).unwrap().text, "x");
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        typed(&mut c, "··java");
        assert!(!c.markdown_enter_shortcut());
        // Not in a table cell, as with "| ".
        let mut c = doc("<title>T</title><table><tr><td></td></tr></table>");
        let cell = c.units().into_iter().find(|u| u.id != TITLE).unwrap().id;
        c.sel = Selection::caret(Pos::new(cell, 0));
        typed(&mut c, "｜ ");
        assert_eq!(c.text_of(cell).unwrap().text, "｜ ");
    }

    #[test]
    fn markdown_in_list_and_heading() {
        // Triggers also convert non-text blocks.
        let mut c = doc("<title>T</title><ul><li></li></ul>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "## ");
        assert!(matches!(
            c.kind_of(b),
            Some(BlockKind::Heading {
                level: 2,
                seq_auto: false
            })
        ));
        typed(&mut c, "1. ");
        assert!(matches!(
            c.kind_of(b),
            Some(BlockKind::Heading {
                level: 2,
                seq_auto: true
            })
        ));
    }

    /// A `.md` note cannot keep heading numbers: the typed number stays text.
    #[test]
    fn a_number_on_a_markdown_files_heading_stays_text() {
        let mut c = doc("<title>T</title><h2></h2>");
        c.markdown_file = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "1. ");
        assert_eq!(xml(&c), "<title>T</title>\n<h2>1. </h2>\n");
    }

    #[test]
    fn markdown_inline_rules() {
        let cases = [
            ("a __b__ ", "<b>b</b>"),
            ("a_b_c", "a_b_c"),
            ("_i_", "<em>i</em>"),
            ("***x***", "<b><em>x</em></b>"),
            ("~~s~~", "<del>s</del>"),
            ("~u~", "<u>u</u>"),
            ("`c`", "<code>c</code>"),
            ("a * x*", "a * x*"),
        ];
        for (input, want) in cases {
            let mut c = doc("<title>T</title><p></p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
        }
    }

    #[test]
    fn toggle_turn_into_quote() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.toggle_turn_into(&[a, b], BlockKind::Quote);
        assert_eq!(c.doc.blocks.len(), 1);
        assert_eq!(c.doc.blocks[0].children.len(), 2);
        c.toggle_turn_into(&[a, b], BlockKind::Quote);
        assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n<p>b</p>\n");
    }

    /// Found by the edit fuzzer: blocks first in one cell and second in the next were taken
    /// for neighbours (the same place in their cells) and wrapped as one group: a panic.
    #[test]
    fn turn_into_a_quote_across_cells_wraps_each_cells_own() {
        let mut c = doc(
            "<title>T</title><table><tr><td><p>a</p></td><td><p>b</p><p>c</p></td></tr><tr><td><p>d</p><p>e</p></td><td><p>f</p></td></tr></table>",
        );
        let ids = |c: &Core, cell: (usize, usize), i: usize| match &c.doc.blocks[0].kind {
            BlockKind::Table(t) => t.rows[cell.0][cell.1].blocks[i].id,
            _ => unreachable!(),
        };
        let (b, e) = (ids(&c, (0, 1), 0), ids(&c, (1, 0), 1));
        c.turn_into(&[b, e], BlockKind::Quote);
        assert_eq!(
            xml(&c),
            "<title>T</title>\n<table>\n  <colgroup><col width=\"100\"/><col width=\"100\"/></colgroup>\n  <tbody>\n    <tr><td><p>a</p></td><td><blockquote><p>b</p></blockquote><p>c</p></td></tr>\n    <tr><td><p>d</p><blockquote><p>e</p></blockquote></td><td><p>f</p></td></tr>\n  </tbody>\n</table>\n"
        );
    }

    #[test]
    fn heading_numbers() {
        let c = doc(concat!(
            "<title>T</title><h2 seq=\"auto\">a</h2><h4 seq=\"auto\">b</h4><h4 seq=\"auto\">c</h4>",
            "<h2 seq=\"auto\">d</h2><h2>e</h2><callout><h3 seq=\"auto\">f</h3></callout><h4 seq=\"auto\">g</h4>"
        ));
        let o = heading_orders(&c.doc.blocks);
        let n = |i| o.get(&id(&c, i)).map(String::as_str);
        assert_eq!(
            [n(1), n(2), n(3), n(4), n(5), n(6), n(7)],
            [
                Some("1."),
                Some("1.1"),
                Some("1.2"),
                Some("2."),
                None,
                Some("1."),
                Some("2.1")
            ]
        );
    }

    #[test]
    fn block_selection() {
        let mut c = doc("<title>T</title><p>a</p><ul><li>b<ul><li>c</li></ul></li></ul><p>d</p>");
        let (a, b, cc, d) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4));
        c.select_block(a);
        c.block_sel_move(true, false);
        assert_eq!(c.block_sel_ids(), vec![b]);
        // Plain ↓ from a parent skips over its children.
        c.block_sel_move(true, false);
        assert_eq!(c.block_sel_ids(), vec![d]);
        c.block_sel_move(false, true);
        assert_eq!(c.block_sel_ids(), vec![cc, d]);
        c.block_sel_horizontal(false);
        assert_eq!(c.block_sel_ids(), vec![b]);
        c.select_range(a, cc);
        assert_eq!(c.block_sel_ids(), vec![a, b]);
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>d</p>\n");
        assert_eq!(c.sel.head, Pos::new(d, 0));
    }

    /// 框选: a marquee's range either way round; the title or a block gone leaves things as they are.
    #[test]
    fn select_blocks_takes_a_range() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p><p>c</p><p>d</p>");
        let (a, b, cc, d) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4));
        c.select_blocks(cc, a);
        assert_eq!(c.block_sel_ids(), vec![a, b, cc]);
        c.select_blocks(TITLE, d);
        assert_eq!(c.block_sel_ids(), vec![a, b, cc]);
        c.select_blocks(b, d);
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n");
    }

    #[test]
    fn selected_text_keeps_equations() {
        let mut c = doc("<title>T</title><p>ab</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        let p = c.insert_equation("X_t").unwrap();
        c.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(b, p.offset + EQUATION.len() + 1),
        };
        assert_eq!(c.selected_text(), "aX_tb");
    }

    #[test]
    fn selection_to_equation() {
        let mut c = doc(
            "<title>T</title><p>a <b>x^2</b><code>+1</code> b</p><p>c</p><pre lang=\"plaintext\"><code>y</code></pre>",
        );
        let (b, cb, code) = (id(&c, 1), id(&c, 2), id(&c, 3));
        let before = xml(&c);
        c.sel = Selection {
            anchor: Pos::new(b, 7),
            head: Pos::new(b, 2),
        };
        assert_eq!(c.selection_equation_source().as_deref(), Some("x^2+1"));
        let p = c.selection_to_equation().unwrap();
        assert_eq!(p, Pos::new(b, 2));
        assert_eq!(c.equation_source(p).as_deref(), Some("x^2+1"));
        assert_eq!(c.sel, Selection::caret(Pos::new(b, 2 + EQUATION.len())));
        let after = xml(&c);
        // (bold like the text it was: its first run's marks, links and code aside)
        assert!(
            after.contains("<p>a <b><latex>x^2+1</latex></b> b</p>"),
            "{after}"
        );
        // Markdown keeps it as `$...$`, and reads it back as the same equation.
        let md = crate::markdown::write_file(&c.doc, "", None);
        assert!(md.contains("a $x^2+1$ b"), "{md}");
        let back = crate::markdown::parse_file(&md, "T", None);
        assert_eq!(crate::markdown::write_file(&back, "", None), md);
        assert_eq!(
            back.blocks[0]
                .text
                .runs
                .iter()
                .find_map(|r| r.marks.inline.as_ref()?.equation().map(str::to_string))
                .as_deref(),
            Some("x^2+1")
        );
        // The equation itself, across blocks, blank, in code: refused.
        for (a, h) in [
            (Pos::new(b, 2), Pos::new(b, 2 + EQUATION.len())),
            (Pos::new(b, 0), Pos::new(cb, 1)),
            (Pos::new(b, 1), Pos::new(b, 2)),
            (Pos::new(code, 0), Pos::new(code, 1)),
        ] {
            c.sel = Selection { anchor: a, head: h };
            assert!(c.selection_to_equation().is_none());
        }
        assert_eq!(xml(&c), after);
        c.undo();
        assert_eq!(xml(&c), before);
    }

    /// QA 56 P2: the toolbar's 转为公式 must not turn a line of prose into math. The line keeps
    /// its marks and its words; a formula still converts.
    #[test]
    fn prose_is_not_turned_into_an_equation() {
        assert!(looks_like_math("x^2"));
        assert!(looks_like_math("E = mc^2"));
        assert!(looks_like_math("\\alpha"));
        assert!(looks_like_math("100 - 30"));
        assert!(!looks_like_math("Second line, with a link-free sentence."));
        assert!(!looks_like_math("a lone number 2"));
        let mut c = doc("<title>T</title><p>Second line, with a link-free sentence.</p>");
        let b = id(&c, 1);
        let len = c.text_of(b).unwrap().len();
        c.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(b, len),
        };
        c.toggle_mark(|m| m.italic, |m, v| m.italic = v);
        c.toggle_mark(|m| m.underline, |m, v| m.underline = v);
        let styled = xml(&c);
        assert!(c.selection_to_equation().is_none());
        assert_eq!(xml(&c), styled, "the prose and its marks are untouched");
    }

    #[test]
    fn select_all_escalates() {
        let mut c = doc("<title>T</title><p>x</p><callout><p>ab</p></callout>");
        let (x, ab) = (id(&c, 1), id(&c, 2));
        let callout = c.doc.blocks[1].id;
        c.sel = Selection::caret(Pos::new(ab, 1));
        c.select_all();
        assert_eq!(c.selected_text(), "ab");
        c.select_all();
        assert_eq!(c.block_sel_ids(), vec![callout]);
        c.select_all();
        assert_eq!(c.block_sel_ids(), vec![x, callout]);
    }

    /// Copy all is ⌘C with everything selected: the ⌘A whole-document block
    /// selection's text and blocks, title not included, whatever the current
    /// selection is (and the current selection is left alone).
    #[test]
    fn copied_all_is_copy_with_everything_selected_without_the_title() {
        let mut c = doc("<title>Head</title><p>x</p><callout><p>ab</p></callout>");
        let (x, ab) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(ab, 1));
        let sel_before = c.sel;
        let (text, blocks) = c.copied_all().expect("blocks to copy");
        assert_eq!(c.sel, sel_before, "copy all does not move the selection");
        assert_eq!(text, "x\nab", "the whole note's plain text, no title");
        assert_eq!(blocks, c.doc.blocks, "every block, as stored");
        // The same payload ⌘C produces once ⌘A has escalated to the document.
        let whole = vec![x, c.doc.blocks[1].id];
        for _ in 0..4 {
            c.select_all();
            if c.block_sel_ids() == whole {
                break;
            }
        }
        assert_eq!(c.block_sel_ids(), whole, "⌘A reached the whole document");
        assert_eq!(
            c.copied(),
            Some((text, blocks)),
            "selecting everything then copying gives the copy-all payload"
        );
    }

    /// A title over an empty body has nothing to copy: `copied_all` is `None`
    /// (no empty clipboard item), matching ⌘A+⌘C there, which cannot
    /// block-select a lone empty paragraph either.
    #[test]
    fn copied_all_copies_nothing_from_an_empty_body() {
        let c = doc("<title>Head</title><p></p>");
        assert_eq!(c.copied_all(), None);
        let c = doc("<title>Head</title><p></p><p></p>");
        assert_eq!(
            c.copied_all(),
            None,
            "several blank paragraphs still copy nothing"
        );
    }

    #[test]
    fn block_mode_enter() {
        let mut c = doc("<title>T</title><p>ab</p><hr/>");
        let (ab, hr) = (id(&c, 1), id(&c, 2));
        c.select_range(ab, hr);
        c.enter_from_block_sel();
        assert_eq!(c.sel.head, Pos::new(ab, 2));
        c.select_block(hr);
        c.enter_from_block_sel();
        assert_eq!(c.units().len(), 4);
    }

    /// ⌥← / ⌥→ in a text field land where the editor's do.
    #[test]
    fn words_are_moved_past_whole_words() {
        let s = "rename this file";
        assert_eq!(next_word(s, 0), 6);
        assert_eq!(next_word(s, 6), 11);
        assert_eq!(prev_word(s, 11), 7);
        assert_eq!(prev_word(s, 6), 0);
        // Runs of spaces are skipped, not stopped in.
        assert_eq!(next_word("rename  this", 6), 12);
        assert_eq!(prev_word("  this", 6), 2);
        // Chinese has no spaces between words: a stop per word, as in the editor.
        assert_eq!(next_word("中文标题", 0), 6);
        assert_eq!(prev_word("中文标题", 12), 6);
    }

    fn text(c: &Core, id: BlockId) -> String {
        c.text_of(id).unwrap().text.clone()
    }

    /// ⌥⌘↑/↓ and a drag share this: the moved text is an ordinary edit, the
    /// run stays selected, and one undo brings everything back.
    #[test]
    fn move_range_keeps_marks_and_undoes_as_one_step() {
        let mut c = doc("<title>t</title><p>alpha <b>beta</b> gamma</p>");
        let a = id(&c, 1);
        let (start, end) = c
            .move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(a, 16))
            .unwrap();
        assert_eq!(text(&c, a), "alpha gamma beta");
        assert_eq!(&text(&c, a)[start.offset..end.offset], "beta");
        let moved = c.text_of(a).unwrap().slice(start.offset..end.offset);
        assert!(moved.runs.iter().all(|r| r.marks.bold));
        assert!(c.undo());
        assert_eq!(text(&c, a), "alpha beta gamma");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 6),
                head: Pos::new(a, 10)
            }
        );
    }

    /// Slice 2: the preview and the drop are one deletion/paste/join path.
    /// A same-block and a cross-block move must give the same text and single
    /// spaces through the plan as through `move_range`.
    #[test]
    fn the_planned_move_matches_the_committed_move() {
        let base = doc("<title>t</title><p>one two three four five</p><p>six seven eight</p>");
        let (a, b) = (id(&base, 1), id(&base, 2));
        // Same block: "two" (4..7) to the front.
        let mut same = base.clone();
        let source = (Pos::new(a, 4), Pos::new(a, 7));
        let to = Pos::new(a, 0);
        let preview = same
            .plan_move_frame(source, to)
            .expect("the same-block preview");
        let preview_text = preview
            .blocks
            .iter()
            .find(|b| b.id == a)
            .map(|b| b.text.plain_text())
            .expect("the source block");
        assert_eq!(preview_text, "two one three four five");
        assert!(
            !preview_text.contains("  "),
            "single spaces: {preview_text}"
        );
        assert_eq!(preview.carried, vec![(a, 0..3)], "the tinted run");
        assert_eq!(
            preview.stable,
            vec![(a, RichText::plain("one three four five"))],
            "the slot hit test reads the source-closed paragraph"
        );
        assert!(
            same.doc == base.doc,
            "the preview does not touch the document"
        );
        assert_eq!(
            same.move_range(source, to).expect("the same-block drop"),
            (Pos::new(a, 0), Pos::new(a, 3))
        );
        assert_eq!(text(&same, a), preview_text, "the drop joins the same way");

        // Another block: "two" into the second paragraph's head.
        let mut across = base.clone();
        let to = Pos::new(b, 0);
        let preview = across
            .plan_move_frame(source, to)
            .expect("the cross-block preview");
        let at = |id: BlockId| {
            preview
                .blocks
                .iter()
                .find(|b| b.id == id)
                .map(|b| b.text.plain_text())
                .expect("an affected block")
        };
        assert_eq!(at(a), "one three four five");
        assert_eq!(at(b), "two six seven eight");
        assert_eq!(preview.carried, vec![(b, 0..3)]);
        assert!(
            across.doc == base.doc,
            "the preview does not touch the document"
        );
        across.move_range(source, to).expect("the cross-block drop");
        assert_eq!(text(&across, a), at(a), "the source joins the same way");
        assert_eq!(text(&across, b), at(b), "the target joins the same way");
    }

    /// Owner's seam rule: lifting a run must leave the source with exactly
    /// one space between words, whether or not the selection included the
    /// space after the run. The preview and the committed move agree, and
    /// the moved run is selected at its new place.
    #[test]
    fn move_seam_keeps_one_space_with_a_trailing_space_in_the_run() {
        let base = doc(
            "<title>t</title><p>I have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.</p>",
        );
        let a = id(&base, 1);
        let at = base.text_of(a).unwrap().text.find("street is a").unwrap();
        let plain = base.text_of(a).unwrap().text.clone();
        for end in [at + "street is a".len(), at + "street is a ".len()] {
            for to in [
                0,
                plain.find("walls").expect("a later slot"),
                plain.find("which").expect("another slot"),
                plain.find("are").expect("the web slot"),
            ] {
                let mut c = base.clone();
                let preview = c
                    .plan_move_frame((Pos::new(a, at), Pos::new(a, end)), Pos::new(a, to))
                    .expect("the preview");
                let held = preview
                    .blocks
                    .iter()
                    .find(|b| b.id == a)
                    .map(|b| b.text.plain_text())
                    .expect("the source block");
                eprintln!("run {:?} to {to} held {:?}", &plain[at..end], held);
                assert!(!held.contains("  "), "double space in {held:?}");
                let (start, stop) = c
                    .move_range((Pos::new(a, at), Pos::new(a, end)), Pos::new(a, to))
                    .expect("the drop");
                let now = text(&c, a);
                let selected = now.get(start.offset..stop.offset).unwrap_or("??");
                eprintln!("run {:?} to {to} sel {:?}", &plain[at..end], selected);
                assert_eq!(now, held, "the drop is the held paragraph");
            }
        }
    }

    /// The owner's web case: a long phrase ending just before a period,
    /// moved to a word edge in the same paragraph. Both seams keep one space
    /// where words meet and none before the period.
    #[test]
    fn move_a_long_phrase_keeps_the_sentence_and_destination_seams() {
        let base = doc(
            "<title>t</title><p>I have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.</p>",
        );
        let a = id(&base, 1);
        let plain = text(&base, a);
        let run = "street is a room without a ceiling";
        let at = plain.find(run).expect("the run");
        let to = plain.find("buildings").expect("the slot");
        let preview = base
            .plan_move_frame(
                (Pos::new(a, at), Pos::new(a, at + run.len())),
                Pos::new(a, to),
            )
            .expect("the preview");
        let held = preview
            .blocks
            .iter()
            .find(|b| b.id == a)
            .map(|b| b.text.plain_text())
            .expect("the source block");
        let carried = preview
            .carried
            .iter()
            .find(|(b, _)| *b == a)
            .map(|(_, r)| r.clone())
            .expect("the carried run");
        eprintln!(
            "carried {:?} = {:?}; selection {:?}",
            carried,
            held.get(carried.clone()),
            preview.selection
        );
        eprintln!("held {held:?}");
        assert_eq!(
            held,
            "I have started to think that a. It has walls, which are the fronts of the street is a room without a ceiling buildings."
        );
    }

    /// Word-edge offsets in `text`: 0, the end, and each side of a space.
    fn word_edges(text: &str) -> Vec<usize> {
        let mut out = vec![0, text.len()];
        for (i, c) in text.char_indices() {
            if c.is_whitespace() {
                out.push(i);
                out.push(i + c.len_utf8());
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|o| {
            *o == 0
                || *o == text.len()
                || text[..*o]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
                || text[*o..].chars().next().is_some_and(char::is_whitespace)
        });
        out
    }

    /// The preview and the drop must agree on the result, including marks, the
    /// kind and the selection, or both refuse and leave the document alone.
    fn preview_matches_move(base: &Document, source: (Pos, Pos), to: Pos) {
        let preview = Core::new(base.clone());
        let mut moved = Core::new(base.clone());
        let p = preview.plan_move_frame(source, to);
        let m = moved.move_range(source, to);
        assert_eq!(
            p.is_some(),
            m.is_some(),
            "refusal differs for {source:?} -> {to:?}"
        );
        assert!(
            preview.doc == *base,
            "planning changed the document for {source:?} -> {to:?}"
        );
        let Some(p) = p else {
            assert!(
                moved.doc == *base,
                "move_range changed a refused document for {source:?} -> {to:?}"
            );
            return;
        };
        let m = m.expect("the move");
        assert_eq!(p.selection, m, "selection differs for {source:?} -> {to:?}");
        for held in &p.blocks {
            let id = held.id;
            let b = moved.block(id).expect("the moved block");
            assert_eq!(
                held.text, b.text,
                "text or marks differ for {id:?} at {source:?} -> {to:?}"
            );
            assert_eq!(
                held.kind, b.kind,
                "kind differs for {id:?} at {source:?} -> {to:?}"
            );
        }
    }

    /// Every word-edge source against every word-edge slot, over the inline
    /// shapes the writer can put in a paragraph.
    #[test]
    fn a_planned_move_equals_move_range_across_words_marks_and_edits() {
        let samples = [
            "<title>T</title><p>one two three four five six</p>",
            "<title>T</title><p>a <b>bold</b> word and a <a href=\"https://x\">link</a>.</p>",
            "<title>T</title><p>an <code>inline code</code> run, here</p>",
            "<title>T</title><p>a [[Note|alias]] and a word</p>",
            "<title>T</title><p>e <latex>x^2</latex> and more words</p>",
            "<title>T</title><p>walk to the ferry. No, stop!</p>",
            "<title>T</title><p>中文标题在这里 以及 英文 words</p>",
            "<title>T</title><p>שלום עולם זה מבחן</p>",
            "<title>T</title><p>🙂 emoji stays 🙂 near words</p>",
            "<title>T</title><p><ul><li>one two three four</li></ul></p>",
        ];
        for xml in samples {
            let base = doc(xml);
            let units = base.units();
            let (id, text) = units
                .iter()
                .filter(|u| u.text && u.id != TITLE)
                .find_map(|u| base.text_of(u.id).map(|t| (u.id, t.text.clone())))
                .expect("a text block");
            let edges = word_edges(&text);
            for i in 0..edges.len() {
                for j in i + 1..edges.len() {
                    let source = (Pos::new(id, edges[i]), Pos::new(id, edges[j]));
                    for &to in &edges {
                        if to < edges[i] || to > edges[j] {
                            preview_matches_move(&base.doc, source, Pos::new(id, to));
                        }
                    }
                }
            }
        }
    }

    /// Every block of `c` in order: its text, and two spaces for each level under another.
    fn outline(c: &Core) -> Vec<String> {
        fn walk(blocks: &[Block], depth: usize, out: &mut Vec<String>) {
            for b in blocks {
                out.push(format!("{}{}", "  ".repeat(depth), b.text.text));
                walk(&b.children, depth + 1, out);
            }
        }
        let mut out = vec![];
        walk(&c.doc.blocks, 0, &mut out);
        out
    }

    #[test]
    fn the_held_picture_of_several_paragraphs_has_the_dropped_blocks() {
        let base = doc(
            "<title>t</title><h2>Head</h2><p>one two</p><p>three</p><hr/><ul><li>item one</li></ul><p>last words</p>",
        );
        let (one, three, item, last) = (id(&base, 2), id(&base, 3), id(&base, 5), id(&base, 6));
        // Half of "one two" and all of "three", before the last paragraph.
        let frame = base
            .plan_move_frame((Pos::new(one, 4), Pos::new(three, 5)), Pos::new(last, 0))
            .expect("a move");
        let held = base.after_move(&frame).expect("a fresh frame");
        assert_eq!(
            outline(&held),
            ["Head", "one", "", "item one", "two", "three", "last words"]
        );
        assert_eq!(item, id(&held, 4), "the item is the same block");
        let mut dropped = base.clone();
        dropped.commit_move_frame(&frame).expect("the drop");
        assert!(held.doc == dropped.doc && held.sel == dropped.sel);
        assert_eq!(base.undo_len(), 0, "holding makes no undo step");
    }

    #[test]
    fn a_dropped_word_stays_selected_when_the_space_after_it_goes() {
        for word in ["abc", "三"] {
            let mut c = doc(&format!("<title>t</title><p>{word}x</p><p> </p>"));
            let (a, b) = (id(&c, 1), id(&c, 2));
            let (s, e) = c
                .move_range((Pos::new(a, 0), Pos::new(a, word.len())), Pos::new(b, 0))
                .expect("a move");
            assert_eq!(text(&c, b).get(s.offset..e.offset), Some(word));
        }
    }

    #[test]
    fn a_run_dropped_into_a_folded_heading_is_all_in_sight() {
        let mut c = doc(
            "<title>t</title><p>body</p><h1>big</h1><p>tail</p><h2 folded=\"true\">shut</h2><p>inside</p>",
        );
        let (body, big, shut) = (id(&c, 1), id(&c, 2), id(&c, 4));
        let frame = c
            .plan_move_frame((Pos::new(body, 0), Pos::new(big, 3)), Pos::new(shut, 4))
            .expect("a move");
        let held = c.after_move(&frame).expect("a fresh frame");
        c.commit_move_frame(&frame).expect("the drop");
        for note in [&held, &c] {
            assert!(
                note.doc
                    .blocks
                    .iter()
                    .all(|b| !note.is_hidden(b.id) || b.text.text == "inside")
            );
        }
        assert_eq!(frame.carried.len(), 2, "{:?}", frame.carried);
    }

    #[test]
    fn a_stale_frame_has_no_held_picture() {
        let mut base = doc("<title>t</title><p>one two</p><p>three</p>");
        let (a, b) = (id(&base, 1), id(&base, 2));
        let frame = base
            .plan_move_frame((Pos::new(a, 4), Pos::new(a, 7)), Pos::new(b, 0))
            .expect("a move");
        base.sel = Selection::caret(Pos::new(b, 0));
        base.insert_text("x");
        assert!(base.after_move(&frame).is_none());
    }

    #[test]
    fn duplicating_the_last_line_selects_the_copy() {
        let mut c = doc("<title>t</title><pre lang=\"text\"><code>a\n二</code></pre>");
        let code = id(&c, 1);
        c.sel = Selection::caret(Pos::new(code, 2));
        assert!(c.duplicate_lines(true));
        assert_eq!(text(&c, code), "a\n二\n二");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(code, 6),
                head: Pos::new(code, 9)
            }
        );
    }

    #[test]
    fn selecting_a_word_takes_in_the_carets_inside_it() {
        let mut c = doc("<title>t</title><p>ab cdv</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 6));
        assert!(c.add_caret(Pos::new(a, 4)));
        assert!(c.select_next_occurrence());
        assert!(c.extras().is_empty(), "{:?}", c.extras());
        c.delete_forward();
        assert_eq!(text(&c, a), "ab ");
    }

    /// A nested source inside its target: the plan copies the ancestor once,
    /// so the child is not duplicated in the scratch; the reverse (a target
    /// inside the source) is refused on both paths.
    #[test]
    fn a_planned_move_matches_move_range_for_a_nested_source_and_target() {
        let base = doc("<title>T</title><p>outer one two<p>inner three four</p></p>");
        let units = base.units();
        let texts: Vec<(BlockId, String)> = units
            .iter()
            .filter(|u| u.text && u.id != TITLE)
            .filter_map(|u| base.text_of(u.id).map(|t| (u.id, t.text.clone())))
            .collect();
        let (outer, outer_text) = &texts[0];
        let (inner, inner_text) = &texts[1];
        let target_edges = word_edges(outer_text);
        let source_edges = word_edges(inner_text);
        for i in 0..source_edges.len() {
            for j in i + 1..source_edges.len() {
                let source = (
                    Pos::new(*inner, source_edges[i]),
                    Pos::new(*inner, source_edges[j]),
                );
                for &to in &target_edges {
                    preview_matches_move(&base.doc, source, Pos::new(*outer, to));
                }
            }
        }
        // The other direction is the destination inside the source: refused.
        for &to in &source_edges {
            preview_matches_move(
                &base.doc,
                (
                    Pos::new(*outer, target_edges[0]),
                    Pos::new(*outer, target_edges[1]),
                ),
                Pos::new(*inner, to),
            );
        }
    }

    /// Chinese and Japanese: a move never invents a space, never loses one that stood beside
    /// English or digits, and takes the pair around an English word with it.
    #[test]
    fn a_move_keeps_the_spaces_at_chinese_and_japanese_edges() {
        let mut wrong = vec![];
        // (the paragraph, the run, the text before the drop point, the result)
        for (text, run, before, want) in [
            // The space before English stays.
            ("拍。用 iPhone", "拍", "拍。用 ", "。用 拍iPhone"),
            ("拍。用 iPhone", "拍", "拍。用", "。用拍 iPhone"),
            ("很。love you", "很", "很。love ", "。love 很you"),
            // No space beside a full-width mark.
            (
                "用iPhone拍照。",
                "iPhone",
                "用iPhone拍照。",
                "用拍照。iPhone",
            ),
            ("很好，iPhone。用", "用", "很好，", "很好，用iPhone。"),
            ("好，拍照", "拍照", "", "拍照好，"),
            // The one space left beside English is kept.
            (
                "中 拍照 iPhone。好",
                "拍照",
                "中 拍照 iPhone。好",
                "中 iPhone。好拍照",
            ),
            ("我 喜欢 写作。", "喜欢 ", "我 喜欢 写作", "我 写作喜欢 。"),
            // The pair around an English word goes with it.
            (
                "用 iPhone 拍照。好",
                "iPhone",
                "用 iPhone 拍照。好",
                "用拍照。好iPhone",
            ),
        ] {
            let mut c = doc(&format!("<title>t</title><p>{text}</p>"));
            let a = id(&c, 1);
            let at = text.find(run).expect("the run");
            let source = (Pos::new(a, at), Pos::new(a, at + run.len()));
            let moved = c.move_range(source, Pos::new(a, before.len()));
            let got = c.text_of(a).unwrap().text.clone();
            if moved.is_none() || got != want {
                wrong.push(format!("{text}: {run} after {before:?}: {got}, not {want}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_drop_is_never_inside_a_link_code_or_a_character() {
        let mut t = RichText::default();
        let link = Marks {
            link: Some("https://a".into()),
            ..Default::default()
        };
        let code = Marks {
            code: true,
            ..Default::default()
        };
        t.push("看", Marks::default());
        t.push("北京大学 主页", link);
        t.push("和", Marks::default());
        t.push("写作工具", code);
        // A formula or picture is one character, and か with a separate ゙ is one too.
        t.push("\u{fffc}の か\u{3099}", Marks::default());
        let text = t.text.clone();
        let points: Vec<&str> = drop_points(&t).iter().map(|&i| &text[i..]).collect();
        let at = |s: &str| points.contains(&&text[text.find(s).unwrap()..]);
        for edge in ["北京", "和", "写作", "\u{fffc}", "の", "か"] {
            assert!(at(edge), "before {edge}: {points:?}");
        }
        for inside in ["大学", " 主页", "主页", "工具", "\u{3099}"] {
            assert!(!at(inside), "before {inside}: {points:?}");
        }
    }

    /// Words, marks and objects of mixed text; some in a link or in code.
    fn mixed() -> impl proptest::strategy::Strategy<Value = RichText> {
        use proptest::prelude::*;
        let words = prop::sample::select(vec![
            "我",
            "喜欢",
            "写作",
            "今天",
            "東京",
            "に",
            "コーヒー",
            "か\u{3099}",
            "。",
            "，",
            "「",
            "」",
            "iPhone",
            "word",
            "3.5",
            " ",
            " ",
            "  ",
            ".",
            ",",
            "(",
            "\u{fffc}",
            "😀",
            "한글",
            "é",
        ]);
        prop::collection::vec((words, 0..8u8), 1..16).prop_map(|pieces| {
            let mut t = RichText::default();
            for (piece, mark) in pieces {
                let marks = Marks {
                    code: mark == 1,
                    link: (mark == 2).then(|| "https://a".into()),
                    bold: mark == 3,
                    ..Default::default()
                };
                t.push(piece, marks);
            }
            t
        })
    }

    /// The unbroken stretches of `t` that are a link or code.
    fn stretches(t: &RichText) -> (usize, usize) {
        let count = |on: fn(&Marks) -> bool| {
            let mut was = false;
            t.spans()
                .filter(|(_, m)| {
                    let starts = on(m) && !was;
                    was = on(m);
                    starts
                })
                .count()
        };
        (count(|m| m.code), count(|m| m.link.is_some()))
    }

    proptest::proptest! {
        /// A dragged run dropped anywhere it can go, in its paragraph or another: the
        /// characters only move. Spaces are the one thing that changes, and a space is never
        /// made beside Chinese or Japanese writing.
        #[test]
        fn a_drop_only_moves_the_characters(
            a in mixed(),
            b in mixed(),
            picks in proptest::array::uniform3(proptest::prelude::any::<proptest::sample::Index>()),
            across: bool,
        ) {
            use proptest::prelude::*;
            let edges: Vec<usize> = a
                .text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([a.len()])
                .collect();
            let (x, y) = (*picks[0].get(&edges), *picks[1].get(&edges));
            let (s, e) = (x.min(y), x.max(y));
            prop_assume!(s < e);
            let target = if across { &b } else { &a };
            let to = *picks[2].get(&drop_points(target));
            let blocks = vec![
                Block::new(BlockKind::Text, a.clone()),
                Block::new(BlockKind::Text, b.clone()),
            ];
            let mut c = Core::new(Document { blocks, ..Default::default() });
            let (ida, idb) = (id(&c, 1), id(&c, 2));
            let dest = Pos::new(if across { idb } else { ida }, to);
            prop_assume!(c.move_range((Pos::new(ida, s), Pos::new(ida, e)), dest).is_some());

            let solid = |s: &str| s.replace(' ', "");
            let run = &a.text[s..e];
            let got = c.text_of(if across { idb } else { ida }).unwrap().clone();
            let want = if across {
                format!("{}{run}{}", &b.text[..to], &b.text[to..])
            } else if to < s {
                format!("{}{run}{}{}", &a.text[..to], &a.text[to..s], &a.text[e..])
            } else {
                format!("{}{}{run}{}", &a.text[..s], &a.text[e..to], &a.text[to..])
            };
            prop_assert_eq!(solid(&got.text), solid(&want));
            if across {
                let rest = c.text_of(ida).map_or_else(String::new, |t| t.text.clone());
                prop_assert_eq!(solid(&rest), solid(&format!("{}{}", &a.text[..s], &a.text[e..])));
            }

            let spaceless = !a.text.contains(' ') && !b.text.contains(' ');
            if spaceless {
                for (i, _) in got.text.match_indices(' ') {
                    let beside = [got.text[..i].chars().next_back(), got.text[i + 1..].chars().next()];
                    prop_assert!(!beside.into_iter().flatten().any(is_cj_writing), "{}", got.text);
                }
            }

            // A run that cuts no link or code leaves them whole wherever it lands.
            let whole = |at: usize| drop_points_would_keep(&a, at);
            if whole(s) && whole(e) {
                let was = if across {
                    let (x, y) = (stretches(&a), stretches(&b));
                    (x.0 + y.0, x.1 + y.1)
                } else {
                    stretches(&a)
                };
                let now = c.doc.blocks.iter().map(|b| stretches(&b.text));
                let now = now.fold((0, 0), |n, s| (n.0 + s.0, n.1 + s.1));
                let untouched = if across { (0, 0) } else { stretches(&b) };
                prop_assert!(now.0 <= was.0 + untouched.0 && now.1 <= was.1 + untouched.1,
                    "{was:?} then {now:?}: {:?} from {s}..{e} to {to}", a.text);
            }
        }
    }

    /// Whether a cut at `at` goes through no link or code of `t`.
    fn drop_points_would_keep(t: &RichText, at: usize) -> bool {
        let before = t.spans().find(|(r, _)| r.start < at && at <= r.end);
        let after = t.spans().find(|(r, _)| r.start <= at && at < r.end);
        !before.zip(after).is_some_and(|((_, x), (_, y))| {
            x.code && y.code || x.link.is_some() && x.link == y.link
        })
    }

    /// Only blanks between the place and the run: every word keeps its order,
    /// so it is the run's own place and no drop there edits anything.
    #[test]
    fn a_place_that_reorders_no_word_is_the_runs_own() {
        let note = "<p>Alpha one two.</p><p>Bravo three four.</p><p>Charlie five six.</p>";
        let mut wrong = vec![];
        for (run, to) in [
            // Several paragraphs: the space before, the space after, the end of
            // the paragraph before and the start of the one after.
            (((1, 6), (2, 11)), (1, 5)),
            (((1, 6), (2, 11)), (2, 12)),
            (((2, 0), (3, 7)), (1, 14)),
            (((1, 6), (2, 17)), (3, 0)),
            // One paragraph: the spaces on both sides.
            (((2, 6), (2, 11)), (2, 5)),
            (((2, 6), (2, 11)), (2, 12)),
        ] {
            let mut c = doc(note);
            let at = |c: &Core, (n, o): (usize, usize)| Pos::new(id(c, n), o);
            let source = (at(&c, run.0), at(&c, run.1));
            let to_pos = at(&c, to);
            let was = c.doc.clone();
            let planned = c.can_move_range(source, to_pos)
                || c.plan_move_frame(source, to_pos).is_some()
                || c.move_range_inline(source, to_pos).is_some();
            if planned || c.doc != was || c.undo() {
                wrong.push(format!("{run:?} to {to:?}"));
            }
        }
        // Blanks a move would only close up, in any script.
        for (text, run, at) in [
            ("我  に", "に", "我 "),
            ("abc X   def", "X", "abc X  "),
            ("abc   X def", "X", "abc  "),
        ] {
            let mut c = doc(&format!("<p>{text}</p>"));
            let a = id(&c, 1);
            let s = text.find(run).unwrap();
            let source = (Pos::new(a, s), Pos::new(a, s + run.len()));
            if c.move_range(source, Pos::new(a, at.len())).is_some() {
                wrong.push(format!("{run} to {at:?} in {text:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The break may still move past a run inside one paragraph, and a run may
    /// cross a picture, a divider or the edge of a callout.
    #[test]
    fn a_move_that_keeps_the_word_order_but_changes_the_page_stays() {
        let three = "<p>Alpha.</p><p>Bravo three. Four.</p><p>Charlie.</p>";
        let two = "<p>one</p><p>two</p>";
        for (note, run, to, want) in [
            (
                three,
                ((2, 0), (2, 12)),
                (1, 6),
                "Alpha. Bravo three.|Four.|Charlie.",
            ),
            (
                three,
                ((2, 13), (2, 18)),
                (3, 0),
                "Alpha.|Bravo three.|Four. Charlie.",
            ),
            (
                three,
                ((2, 0), (2, 18)),
                (1, 6),
                "Alpha. Bravo three. Four.|Charlie.",
            ),
            (
                &format!("{two}<hr/><p>three</p>"),
                ((1, 0), (2, 3)),
                (4, 0),
                "one|two|three",
            ),
            (
                &format!("{two}<callout emoji=\"💡\"><p>three</p></callout>"),
                ((1, 0), (2, 3)),
                (3, 0),
                "one|two|three",
            ),
        ] {
            let mut c = doc(note);
            let at = |c: &Core, (n, o): (usize, usize)| Pos::new(id(c, n), o);
            let source = (at(&c, run.0), at(&c, run.1));
            let to_pos = at(&c, to);
            let was = c.doc.clone();
            assert!(
                c.move_range_inline(source, to_pos).is_some(),
                "{note} {run:?}"
            );
            assert!(c.doc != was, "{note} {run:?}");
            let got: Vec<&str> = c
                .units()
                .iter()
                .filter(|u| u.text && u.id != TITLE)
                .map(|u| c.text_of(u.id).unwrap().text.as_str())
                .filter(|t| !t.is_empty())
                .collect();
            assert_eq!(got.join("|"), want, "{note} {run:?}");
        }
    }

    /// The keyboard move of several paragraphs does not stop at an empty line, and they stay
    /// paragraphs of their own, as after a drag.
    #[test]
    fn a_selection_over_paragraphs_moves_past_an_empty_line() {
        let mut c = doc("<p>one</p><p></p><p>two</p><p>three</p>");
        c.sel = Selection {
            anchor: Pos::new(id(&c, 3), 0),
            head: Pos::new(id(&c, 4), 5),
        };
        let lines = |c: &Core| -> String {
            c.units()
                .iter()
                .filter(|u| u.text && u.id != TITLE)
                .map(|u| c.text_of(u.id).unwrap().text.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        assert!(c.move_selection_paragraph(false));
        assert_eq!(lines(&c), "two|three|one|");
        assert!(c.move_selection_paragraph(true));
        assert_eq!(lines(&c), "one|two|three|");
    }

    #[test]
    fn can_move_range_is_the_same_rule_without_editing() {
        let c = doc("<title>t</title><p>alpha beta</p><p>gamma</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        let source = (Pos::new(a, 6), Pos::new(a, 10));
        assert!(c.can_move_range(source, Pos::new(a, 0)));
        assert!(!c.can_move_range(source, Pos::new(a, 8)));
        assert!(!c.can_move_range(source, Pos::new(a, 6)));
        assert!(c.can_move_range(source, Pos::new(b, 0)));
        assert!(!c.can_move_range(source, Pos::new(TITLE, 0)));
    }

    #[test]
    fn move_range_before_the_source_and_across_blocks() {
        let mut c = doc("<title>t</title><p>alpha beta gamma</p><p>three four</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        // Backwards inside one paragraph: beta goes to the front.
        let (start, end) = c
            .move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(a, 0))
            .unwrap();
        assert_eq!(text(&c, a), "beta alpha gamma");
        assert_eq!(&text(&c, a)[start.offset..end.offset], "beta");
        // Across blocks: gamma joins the next paragraph at its start.
        let (start, end) = c
            .move_range((Pos::new(a, 11), Pos::new(a, 16)), Pos::new(b, 0))
            .unwrap();
        assert_eq!(text(&c, a), "beta alpha");
        assert_eq!(text(&c, b), "gamma three four");
        assert_eq!(&text(&c, b)[start.offset..end.offset], "gamma");
        // One undo restores both blocks at once.
        assert!(c.undo());
        assert_eq!(text(&c, a), "beta alpha gamma");
        assert_eq!(text(&c, b), "three four");
    }

    fn text_blocks(c: &Core) -> Vec<String> {
        c.units()
            .iter()
            .filter(|u| u.text && u.id != TITLE)
            .map(|u| c.text_of(u.id).unwrap().text.clone())
            .collect()
    }

    /// The note's non-blank characters and what they carry, nested and
    /// folded-away ones too.
    fn solid(c: &Core) -> Vec<String> {
        crate::editor::fuzz_tests::solid_chars(&c.doc)
    }

    /// A drag across paragraphs with an indented one in the way used to leave
    /// that one where it was and add a second copy of it, held or not.
    #[test]
    fn a_drag_past_an_indented_paragraph_copies_nothing() {
        for held in [false, true] {
            let mut c = doc("<title>t</title><p>zz</p><p>aa<p>bb</p></p><p>cc dd</p>");
            let (z, b, d) = (id(&c, 1), id(&c, 3), id(&c, 4));
            let source = (Pos::new(b, 0), Pos::new(d, 2));
            let before = c.doc.clone();
            let moved = if held {
                let frame = c.plan_move_frame(source, Pos::new(z, 2)).expect("a frame");
                c.commit_move_frame(&frame)
            } else {
                c.move_range_inline(source, Pos::new(z, 2))
            };
            assert!(moved.is_some(), "held {held}");
            assert_eq!(
                text_blocks(&c),
                ["zz", "bb", "cc", "aa", "dd"],
                "held {held}"
            );
            assert!(c.undo());
            assert_eq!(c.doc, before, "held {held}");
        }
    }

    /// A drag of empty lines and the start of nothing moves no words: it used
    /// to remove the empty lines and then answer that nothing had moved.
    #[test]
    fn a_refused_drag_changes_nothing() {
        for (note, from, till, to) in [
            // Only empty lines.
            ("<p></p><p></p><p>words</p>", (1, 0), (2, 0), (3, 5)),
            // A table in the run.
            (
                "<p>ab cd</p><table><tbody><tr><td><p>cell</p></td></tr></tbody></table><p>ef gh</p><p>end</p>",
                (1, 3),
                (3, 2),
                (4, 3),
            ),
            // A folded item in the run: what it hides would be copied.
            (
                "<p>one</p><ul><li folded=\"true\">two<ul><li>hidden</li></ul></li></ul><p>three</p><p>four</p>",
                (1, 0),
                (3, 5),
                (4, 4),
            ),
        ] {
            let mut c = doc(&format!("<title>t</title>{note}"));
            let at = |c: &Core, (unit, offset): (usize, usize)| Pos::new(id(c, unit), offset);
            let (source, to) = ((at(&c, from), at(&c, till)), at(&c, to));
            let (before, sel, undo) = (c.doc.clone(), c.sel, c.undo_len());
            assert!(c.plan_move_frame(source, to).is_none(), "{note}");
            assert!(c.move_range_inline(source, to).is_none(), "{note}");
            assert_eq!(c.doc, before, "{note}");
            assert_eq!((c.sel, c.undo_len()), (sel, undo), "{note}");
        }
    }

    /// The keyboard move across paragraphs refuses a folded item too.
    #[test]
    fn move_range_refuses_a_folded_item_in_a_run_across_blocks() {
        let mut c = doc(
            "<title>t</title><p>one</p><ul><li folded=\"true\">two<ul><li>hidden</li></ul></li></ul><p>three</p><p>four</p>",
        );
        let source = (Pos::new(id(&c, 1), 0), Pos::new(id(&c, 3), 5));
        let to = Pos::new(id(&c, 4), 4);
        let before = c.doc.clone();
        assert!(c.move_range(source, to).is_none());
        assert_eq!(c.doc, before);
    }

    /// The fuzzer's seeds 53 and 611: a folded toggle's title line with lines indented under
    /// it. A move across lines that started, ended or passed there copied those hidden lines
    /// and left them behind too, so they were in the note twice.
    #[test]
    fn a_move_across_lines_never_copies_what_a_folded_toggle_hides() {
        let body = "<title>t</title><p>above</p><callout md-type=\"note-\">\
                    <p>Title<checkbox done=\"false\">inside<hr/></checkbox></p><p>more</p></callout>\
                    <p>below</p><p>end</p>";
        // Ending in the title line, passing over it and starting in it.
        for (from, till, to) in [
            (("above", 2), ("Title", 3), ("end", 3)),
            (("above", 2), ("below", 2), ("end", 3)),
            (("Title", 2), ("below", 2), ("above", 0)),
        ] {
            let mut c = doc(body);
            let at = |(words, offset): (&str, usize)| Pos::new(saying(&c, words), offset);
            let (source, to) = ((at(from), at(till)), at(to));
            let before = c.doc.clone();
            assert!(!c.can_move_range(source, to), "{from:?} {till:?}");
            assert_eq!(c.move_range(source, to), None, "{from:?} {till:?}");
            assert_eq!(c.move_range_inline(source, to), None, "{from:?} {till:?}");
            assert_eq!(c.doc, before, "{from:?} {till:?}");
        }
        // ⌘⌥↓, the way a writer reached it.
        let mut c = doc(body);
        c.sel = Selection {
            anchor: Pos::new(saying(&c, "above"), 2),
            head: Pos::new(saying(&c, "Title"), 3),
        };
        let before = c.doc.clone();
        assert!(!c.move_selection_paragraph(true));
        assert_eq!(c.doc, before);
    }

    /// A note with one fold, of each kind, over the line "inside".
    const FOLDS: [&str; 3] = [
        "<title>t</title><p>above</p><callout md-type=\"note-\"><p>Title</p><p>inside</p></callout>\
         <p>below</p><p>end</p>",
        "<title>t</title><p>above</p><h2 folded=\"true\">Title</h2><p>inside</p><h2>below</h2>\
         <p>end</p>",
        "<title>t</title><p>above</p><ul><li folded=\"true\">Title<ul><li>inside</li></ul></li></ul>\
         <p>below</p><p>end</p>",
    ];

    fn select(c: &mut Core, from: (&str, usize), till: (&str, usize)) {
        c.sel = Selection {
            anchor: Pos::new(saying(c, from.0), from.1),
            head: Pos::new(saying(c, till.0), till.1),
        };
    }

    /// How often `word` is in the note, hidden lines included.
    fn times(c: &Core, word: &str) -> usize {
        c.doc.plain_text().matches(word).count()
    }

    /// Passing over a folded title, or taking all of it, takes what it hides: copied, cut
    /// and put back by one undo.
    #[test]
    fn a_cut_over_a_folded_title_takes_the_hidden_lines_it_copies() {
        for body in FOLDS {
            for till in [("Title", 5), ("below", 2)] {
                let mut c = doc(body);
                select(&mut c, ("above", 2), till);
                let before = c.doc.clone();
                let (text, blocks) = c.copied().expect("a copy");
                assert!(text.contains("Title\ninside"), "{body}: {text:?}");
                let copy = Document {
                    blocks,
                    ..Default::default()
                };
                assert_eq!(copy.plain_text().matches("inside").count(), 1, "{body}");
                c.delete_selection();
                assert_eq!(times(&c, "inside"), 0, "{body} {till:?}");
                assert!(c.undo());
                assert_eq!(c.doc, before, "{body} {till:?}");
            }
        }
    }

    /// The fault: a cut starting above and ending in a folded toggle's title copied the lines
    /// under that title and left them behind, so a paste made a second copy.
    #[test]
    fn a_cut_ending_in_a_folded_title_leaves_the_hidden_lines_where_they_are() {
        for body in FOLDS {
            let mut c = doc(body);
            select(&mut c, ("above", 2), ("Title", 3));
            let (text, blocks) = c.copied().expect("a copy");
            assert_eq!(text, "ove\nTit", "{body}");
            let copy = Document {
                blocks,
                ..Default::default()
            };
            assert!(!copy.plain_text().contains("inside"), "{body}");
            c.delete_selection();
            assert_eq!(times(&c, "inside"), 1, "{body}");
            // The rest of the title stays a line of its own, still folded over them.
            assert_eq!(folded_lines(&c), ["inside"], "{body}");
            assert_eq!(c.text_of(saying(&c, "le")).map(|t| t.len()), Some(2));
        }
        // Lines indented under a toggle's title, in part and whole.
        let body = "<title>t</title><p>above</p><callout md-type=\"note-\"><p>Title<p>inside</p></p>\
                    </callout><p>end</p>";
        for (till, copied, left) in [(3, 0, 1), (5, 1, 0)] {
            let mut c = doc(body);
            select(&mut c, ("above", 2), ("Title", till));
            let (text, _) = c.copied().expect("a copy");
            assert_eq!(text.matches("inside").count(), copied, "{till}");
            c.delete_selection();
            assert_eq!(times(&c, "inside"), left, "{till}");
        }
    }

    #[test]
    fn a_cut_starting_in_a_folded_title_keeps_the_hidden_lines() {
        for body in FOLDS {
            let mut c = doc(body);
            select(&mut c, ("Title", 2), ("below", 2));
            let (text, _) = c.copied().expect("a copy");
            assert!(!text.contains("inside"), "{body}: {text:?}");
            c.delete_selection();
            assert_eq!(times(&c, "inside"), 1, "{body}");
        }
    }

    /// Delete and typing over such a selection follow the cut. Where the heading that ended a
    /// folded section goes, the section opens rather than take in the lines after it.
    #[test]
    fn typing_over_a_folded_title_hides_and_loses_nothing() {
        for body in FOLDS {
            for (from, till) in [(("above", 2), ("Title", 3)), (("Title", 2), ("below", 2))] {
                let mut c = doc(body);
                select(&mut c, from, till);
                c.insert_text("!");
                assert_eq!(times(&c, "inside"), 1, "{body} {from:?}");
                assert_eq!(times(&c, "end"), 1, "{body} {from:?}");
                assert!(!c.is_hidden(saying(&c, "end")), "{body} {from:?}");
                assert!(!c.is_hidden(c.sel.head.block), "{body} {from:?}");
            }
        }
        let mut c = doc(FOLDS[1]);
        select(&mut c, ("Title", 2), ("below", 2));
        c.delete_selection();
        assert!(folded_lines(&c).is_empty(), "{}", xml(&c));
    }

    /// The fuzzer's seeds 96, 651 and 2713: a version put back with both ends of the selection
    /// in folded lines kept them there, and unfolding them showed a selection from one table
    /// into the text beside it.
    #[test]
    fn a_restored_version_leaves_no_selection_in_what_it_folds() {
        let mut c = doc(
            "<title>t</title><h1 folded=\"true\">h</h1><table><tbody><tr><td><p>one</p></td></tr></tbody></table>\
             <p>two</p>",
        );
        let version = c.doc.clone();
        // The note since: the fold open, the cell's line now a paragraph of its own.
        c.doc.blocks[0].folded = false;
        let cell = match &mut c.doc.blocks[1].kind {
            BlockKind::Table(t) => t.rows[0][0].blocks[0].clone(),
            _ => panic!("a table"),
        };
        let two = c.doc.blocks[2].id;
        c.sel = Selection {
            anchor: Pos::new(cell.id, 0),
            head: Pos::new(two, 1),
        };
        c.doc.blocks[1] = cell;
        c.restore_document(version, String::new(), String::new());
        c.reveal_caret();
        crate::editor::fuzz_tests::check(&c).expect("a sound note");
        assert!(c.sel.is_collapsed());
    }

    /// A drag that empties a column takes the column with it, held or not.
    #[test]
    fn a_drag_out_of_a_column_leaves_no_empty_column() {
        for held in [false, true] {
            let mut c = doc(
                "<title>t</title><grid><column width-ratio=\"0.5\"><p>aa</p><p>bb</p></column><column width-ratio=\"0.5\"><p>cc</p></column></grid><p>end</p>",
            );
            let (a, b, t) = (id(&c, 1), id(&c, 2), id(&c, 4));
            let source = (Pos::new(a, 0), Pos::new(b, 2));
            let moved = if held {
                let frame = c.plan_move_frame(source, Pos::new(t, 3)).expect("a frame");
                c.commit_move_frame(&frame)
            } else {
                c.move_range_inline(source, Pos::new(t, 3))
            };
            assert!(moved.is_some(), "held {held}");
            assert_eq!(text_blocks(&c), ["cc", "end", "aa", "bb"], "held {held}");
            crate::editor::fuzz_tests::check(&c).expect("a sound note");
        }
    }

    /// An empty line inside the run does not travel, and the selection the move
    /// leaves ends with the run, not with the words after the drop.
    #[test]
    fn a_drag_over_an_empty_line_selects_only_the_moved_words() {
        let mut c = doc("<title>t</title><p>one</p><p></p><p>two</p><p>x y</p>");
        let source = (Pos::new(id(&c, 1), 0), Pos::new(id(&c, 3), 3));
        let to = Pos::new(id(&c, 4), 3);
        let (s, e) = c.move_range_inline(source, to).expect("the move");
        assert_eq!(
            (c.text_of(s.block).unwrap().text.as_str(), s.offset),
            ("one", 0)
        );
        assert_eq!(
            (c.text_of(e.block).unwrap().text.as_str(), e.offset),
            ("two", 3)
        );
    }

    /// A drop at the start of a paragraph puts the run above it: no empty line,
    /// and the paragraph stays the same block.
    #[test]
    fn a_drop_at_a_paragraph_start_leaves_no_empty_line() {
        let mut c = doc("<title>t</title><p>ab cd</p><p>ef gh</p><p>target</p>");
        let (a, b, t) = (id(&c, 1), id(&c, 2), id(&c, 3));
        let source = (Pos::new(a, 3), Pos::new(b, 2));
        assert!(c.move_range_inline(source, Pos::new(t, 0)).is_some());
        assert_eq!(text_blocks(&c), ["ab", "gh", "cd", "ef", "target"]);
        assert_eq!(c.units().last().map(|u| u.id), Some(t));
    }

    /// Korean writes spaces between words: a move keeps one between them, as
    /// in English.
    #[test]
    fn a_move_keeps_the_space_between_korean_words() {
        let para = "오늘 날씨 좋다";
        let mut c = doc(&format!("<title>t</title><p>{para}</p><p>내일 비</p>"));
        let (a, b) = (id(&c, 1), id(&c, 2));
        let today = (Pos::new(a, 0), Pos::new(a, "오늘".len()));
        let before = solid(&c);
        assert!(c.move_range(today, Pos::new(a, para.len())).is_some());
        assert_eq!(text(&c, a), "날씨 좋다 오늘");
        assert!(c.undo());
        assert!(c.move_range(today, Pos::new(b, "내일 비".len())).is_some());
        assert_eq!(text(&c, a), "날씨 좋다");
        assert_eq!(text(&c, b), "내일 비 오늘");
        assert_eq!(solid(&c).len(), before.len());
    }

    /// Several paragraphs also go before or after a block that takes no words: a table,
    /// code, a diagram, a picture, a divider. From above and from below, the held picture
    /// being what the drop makes; the edge the run is already at moves nothing.
    #[test]
    fn move_range_inline_goes_before_or_after_a_block_without_words() {
        for block in [
            "<table><tbody><tr><td><p>cell</p></td></tr></tbody></table>",
            "<pre lang=\"rust\"><code>x</code></pre>",
            "<pre lang=\"mermaid\"><code>flowchart LR</code></pre>",
            "<pre lang=\"plaintext\"><code></code></pre>",
            "<img src=\"a.png\"/>",
            "<hr/>",
        ] {
            let note = format!(
                "<title>t</title><p>one</p><p>two</p><p>mid</p>{block}<p>end</p><p>three</p><p>four</p>"
            );
            let top = |c: &Core| -> Vec<String> {
                c.doc
                    .blocks
                    .iter()
                    .map(|b| match b.kind {
                        BlockKind::Text => b.text.text.clone(),
                        _ => "#".to_owned(),
                    })
                    .collect()
            };
            let cases: [(&str, usize, Option<[&str; 7]>); 4] = [
                (
                    "one",
                    0,
                    Some(["mid", "one", "two", "#", "end", "three", "four"]),
                ),
                (
                    "one",
                    1,
                    Some(["mid", "#", "one", "two", "end", "three", "four"]),
                ),
                (
                    "three",
                    0,
                    Some(["one", "two", "mid", "three", "four", "#", "end"]),
                ),
                (
                    "three",
                    1,
                    Some(["one", "two", "mid", "#", "three", "four", "end"]),
                ),
            ];
            for (first, offset, want) in cases {
                let mut c = doc(&note);
                let before = xml(&c);
                let at = |c: &Core, words: &str| {
                    c.units()
                        .iter()
                        .find(|u| c.text_of(u.id).is_some_and(|t| t.text == words))
                        .map(|u| u.id)
                        .expect("the paragraph")
                };
                let second = if first == "one" { "two" } else { "four" };
                let (a, b) = (at(&c, first), at(&c, second));
                let source = (Pos::new(a, 0), Pos::new(b, c.len_of(b)));
                let beside = c.doc.blocks[3].id;
                let to = Pos::new(beside, offset);
                let frame = c.plan_move_frame(source, to).expect("a place");
                let held = c.after_move(&frame).expect("the held picture");
                assert!(c.move_range_inline(source, to).is_some(), "{block}");
                assert_eq!(
                    Some(top(&c)),
                    want.map(|w| w.map(String::from).to_vec()),
                    "{block}"
                );
                assert_eq!(top(&held), top(&c), "{block}: held is what drops");
                crate::editor::fuzz_tests::check(&c).expect("a sound note");
                c.undo();
                assert_eq!(xml(&c), before, "{block}: one undo");
            }
            // A run next to the block is already at its near edge.
            let c = doc(&format!(
                "<title>t</title><p>one</p><p>two</p>{block}<p>three</p><p>four</p>"
            ));
            let beside = c.doc.blocks[2].id;
            let run = |a: usize, b: usize| {
                let (a, b) = (c.doc.blocks[a].id, c.doc.blocks[b].id);
                (Pos::new(a, 0), Pos::new(b, c.len_of(b)))
            };
            assert!(
                c.plan_move_frame(run(0, 1), Pos::new(beside, 0)).is_none(),
                "{block}"
            );
            assert!(
                c.plan_move_frame(run(3, 4), Pos::new(beside, 1)).is_none(),
                "{block}"
            );
            assert!(
                c.plan_move_frame(run(0, 1), Pos::new(beside, 1)).is_some(),
                "{block}"
            );
            assert!(
                c.plan_move_frame(run(3, 4), Pos::new(beside, 0)).is_some(),
                "{block}"
            );
            // Words of one paragraph still don't go there.
            let one = c.doc.blocks[0].id;
            let words = (Pos::new(one, 0), Pos::new(one, 3));
            assert!(
                c.plan_move_frame(words, Pos::new(beside, 1)).is_none(),
                "{block}"
            );
        }
    }

    /// Several paragraphs go between paragraphs: before the target at its
    /// start, after it at its end. One undo gives the note back.
    #[test]
    fn move_range_inline_goes_before_or_after_a_paragraph() {
        let three =
            "<title>T</title><p>one two three</p><p>four five six</p><p>seven eight nine</p>";
        let four = "<title>T</title><p>one two three</p><p>four five</p><p>six seven</p><p>eight nine ten</p>";
        for (note, run, after, want) in [
            (
                three,
                ((1, 4), (2, 4)),
                false,
                &["one", "five six", "two three", "four", "seven eight nine"][..],
            ),
            (
                three,
                ((1, 4), (2, 4)),
                true,
                &["one", "five six", "seven eight nine", "two three", "four"][..],
            ),
            // A run that starts and ends inside words.
            (
                three,
                ((1, 6), (2, 2)),
                false,
                &["one tw", "ur five six", "o three", "fo", "seven eight nine"][..],
            ),
            (
                four,
                ((1, 4), (3, 3)),
                false,
                &[
                    "one",
                    "seven",
                    "two three",
                    "four five",
                    "six",
                    "eight nine ten",
                ][..],
            ),
            (
                four,
                ((1, 4), (3, 3)),
                true,
                &[
                    "one",
                    "seven",
                    "eight nine ten",
                    "two three",
                    "four five",
                    "six",
                ][..],
            ),
        ] {
            let mut c = doc(note);
            let at = |c: &Core, (n, o): (usize, usize)| Pos::new(id(c, n), o);
            let source = (at(&c, run.0), at(&c, run.1));
            let last = c.units().last().expect("a paragraph").id;
            let to = Pos::new(last, if after { c.len_of(last) } else { 0 });
            let before = text_blocks(&c);
            let ids: Vec<_> = c.units().iter().map(|u| u.id).collect();
            assert!(c.move_range_inline(source, to).is_some(), "{run:?}");
            assert_eq!(text_blocks(&c), want, "{run:?} after {after}");
            assert!(c.undo());
            assert_eq!(text_blocks(&c), before);
            assert_eq!(c.units().iter().map(|u| u.id).collect::<Vec<_>>(), ids);
        }
    }

    /// Paragraphs dragged anywhere cut nothing: a place inside a paragraph is
    /// refused, and every paragraph outside the run reads as before.
    #[test]
    fn a_drag_of_paragraphs_cuts_no_other_paragraph() {
        let c = doc(
            "<title>t</title><h1>head words</h1><p>alpha beta</p><ul><li>item one<ul><li>nested item</li></ul></li><li>item two</li></ul><p></p><p>gamma delta</p><p>last words here</p>",
        );
        let ids: Vec<BlockId> = c
            .units()
            .iter()
            .filter(|u| u.text && u.id != TITLE)
            .map(|u| u.id)
            .collect();
        let mut moved = 0;
        for (i, &a) in ids.iter().enumerate() {
            for (j, &b) in ids.iter().enumerate().skip(i + 1) {
                for (from, till) in [(0, c.len_of(b)), (c.len_of(a) / 2, c.len_of(b) / 2)] {
                    let source = (Pos::new(a, from), Pos::new(b, till));
                    for &t in &ids {
                        for offset in 0..=c.len_of(t) {
                            let to = Pos::new(t, offset);
                            let Some(frame) = c.plan_move_frame(source, to) else {
                                continue;
                            };
                            assert!(offset == 0 || offset == c.len_of(t), "cut at {offset}");
                            let mut after = c.clone();
                            after.commit_move_frame(&frame).expect("the drop");
                            for (k, &other) in ids.iter().enumerate() {
                                if k < i || k > j {
                                    assert_eq!(
                                        after.text_of(other),
                                        c.text_of(other),
                                        "{source:?} to {to:?}"
                                    );
                                }
                            }
                            moved += 1;
                        }
                    }
                }
            }
        }
        assert!(moved > 100, "too few moves: {moved}");
    }

    #[test]
    fn move_range_keeps_the_space_before_a_mid_word_cut() {
        let mut c = doc("<title>T</title><p>one autumn and</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 4), Pos::new(a, 8)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "one mn and");

        let mut c = doc("<title>T</title><p>allowed to do</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 4), Pos::new(a, 10)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "allo do");
    }

    #[test]
    fn qa73_move_whole_word_with_both_spaces_keeps_the_destination_word() {
        let mut c =
            doc("<title>T</title><p>Edwards built a whole course.</p><p>and I have not worked</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        let run = text(&c, a)
            .find(" built ")
            .expect("the run has both spaces");
        let at = text(&c, b).find("have").expect("the destination word");
        assert!(
            c.move_range((Pos::new(a, run), Pos::new(a, run + 7)), Pos::new(b, at))
                .is_some()
        );
        assert_eq!(text(&c, b), "and I built have not worked");
    }

    /// QA 75 N34: dragging "built" from P2 of *Talent is a rumour* to the word
    /// edge before "before-and-after" used to land one byte inside the word.
    #[test]
    fn qa75_move_later_in_one_paragraph_keeps_the_following_word_whole() {
        let p2 = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a whole course on this and the before-and-after portraits in her book are the best argument I know.";
        let mut c = doc(&format!("<title>T</title><p>{p2}</p>"));
        let p = id(&c, 1);
        let run = text(&c, p).find("built").expect("the run");
        let to = text(&c, p)
            .find("before-and-after")
            .expect("QA's word-edge target");
        assert!(
            c.move_range((Pos::new(p, run), Pos::new(p, run + 5)), Pos::new(p, to))
                .is_some()
        );
        assert_eq!(
            text(&c, p),
            p2.replace("Edwards built a", "Edwards a")
                .replace("and the before-and-after", "and the built before-and-after")
        );
    }

    /// QA 76 N37: the X5 move (P2 start through the "I" of P3, dropped in
    /// P5) left P3 starting with a space when the source tail kept its block.
    #[test]
    fn qa76_multi_block_move_leaves_no_leading_space_in_the_source_tail() {
        let p1 = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.";
        let p2 = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a whole course on this and the before-and-after portraits in her book are the best argument I know.";
        let p3 = "I am my own small experiment. On 1 September I could not draw a mug. Twelve weeks on I can draw a mug, a hand on a bad day, and most of a bicycle. Nothing about my eyes changed. I just looked for longer. The record is in Learning to draw at thirty-four.";
        let p4 = "Can anyone really learn to draw, or only the people who already see?";
        let p5 = "I think anyone. But I notice I am arguing against my own note about Ines, and I have not worked out which of us is right.";
        let mut c = doc(&format!(
            "<title>T</title><p>{p1}</p><p>{p2}</p><p>{p3}</p><p>{p4}</p><p>{p5}</p>"
        ));
        let (a, b, t) = (id(&c, 2), id(&c, 3), id(&c, 5));
        let before = text_blocks(&c);
        assert!(
            c.move_range_inline((Pos::new(a, 0), Pos::new(b, 1)), Pos::new(t, 0))
                .is_some()
        );
        let tail = text(&c, b);
        assert!(
            tail.starts_with("am my own small experiment"),
            "the source tail keeps no space the selection consumed: {tail:?}"
        );
        assert!(c.undo());
        assert_eq!(text_blocks(&c), before);
    }

    /// Random multi-block whole-word moves keep every source block free of
    /// the edge spaces the cut consumed; undo restores the document exactly.
    #[test]
    fn move_range_multi_block_never_spaces_a_source_block_edge() {
        let paras = [
            "alpha beta gamma delta epsilon",
            "zeta eta theta iota kappa",
            "lambda mu nu xi omicron",
            "pi rho sigma tau upsilon",
            "phi chi psi omega",
        ];
        let spans: Vec<Vec<(usize, usize)>> = paras
            .iter()
            .map(|p| {
                p.split(' ')
                    .scan(0, |at, w| {
                        let start = *at;
                        *at += w.len() + 1;
                        Some((start, start + w.len()))
                    })
                    .collect()
            })
            .collect();
        let mut rng = 0x6A09_E667_F3BC_C909_u64;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            (rng >> 33) as usize
        };
        for case in 0..128 {
            let si = next() % (paras.len() - 1);
            let ei = si + 1 + next() % (paras.len() - si - 1);
            if si == 0 && ei == paras.len() - 1 {
                continue;
            }
            let sw = next() % spans[si].len();
            let ew = next() % spans[ei].len();
            let ti = if next() % 2 == 0 {
                if ei == paras.len() - 1 {
                    next() % si
                } else {
                    ei + 1 + next() % (paras.len() - ei - 1)
                }
            } else if si == 0 {
                ei + 1 + next() % (paras.len() - ei - 1)
            } else {
                next() % si
            };
            let at_end = next() % 2 == 1;
            // The start of the paragraph right after the run, and the end of the
            // one right before it, are its own place.
            if (ti == ei + 1 && !at_end && ew + 1 == spans[ei].len())
                || (ti + 1 == si && at_end && sw == 0)
            {
                continue;
            }
            let mut c = doc(&format!(
                "<title>T</title>{}",
                paras
                    .iter()
                    .map(|p| format!("<p>{p}</p>"))
                    .collect::<String>()
            ));
            let before = text_blocks(&c);
            let before_ids: Vec<_> = c.units().iter().map(|u| u.id).collect();
            let source = (
                Pos::new(id(&c, si + 1), spans[si][sw].0),
                Pos::new(id(&c, ei + 1), spans[ei][ew].1),
            );
            let target = id(&c, ti + 1);
            let to = Pos::new(target, if at_end { c.len_of(target) } else { 0 });
            assert!(
                c.move_range_inline(source, to).is_some(),
                "case {case}: a whole-word multi-block move was refused"
            );
            for (i, block) in text_blocks(&c).iter().enumerate() {
                assert!(
                    !block.starts_with(' ') && !block.ends_with(' '),
                    "case {case}: block {i} gained an edge space: {block:?}"
                );
            }
            assert!(c.undo(), "case {case}: undo failed");
            assert_eq!(text_blocks(&c), before, "case {case}: undo changed text");
            assert_eq!(
                c.units().iter().map(|u| u.id).collect::<Vec<_>>(),
                before_ids,
                "case {case}: undo changed blocks"
            );
        }
    }

    /// Random same-block whole-word moves to word edges never split a word:
    /// the word multiset survives whichever side of the source wins and
    /// whichever way either join shifts the offsets.
    #[test]
    fn move_range_same_block_never_splits_a_whole_word() {
        let words = [
            "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        ];
        let before = words.join(" ");
        let mut sorted_before = words.to_vec();
        sorted_before.sort_unstable();
        let mut rng = 0x2545_F491_4F6C_DD1D_u64;
        for case in 0..256 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let source = ((rng >> 33) as usize) % words.len();
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let target = ((rng >> 33) as usize) % words.len();
            // The next word's start is the run's own place too.
            if source == target || target == source + 1 {
                continue;
            }
            let starts: Vec<usize> = words
                .iter()
                .scan(0, |at, w| {
                    let start = *at;
                    *at += w.len() + 1;
                    Some(start)
                })
                .collect();
            let mut c = doc(&format!("<title>T</title><p>{before}</p>"));
            let p = id(&c, 1);
            assert!(
                c.move_range(
                    (
                        Pos::new(p, starts[source]),
                        Pos::new(p, starts[source] + words[source].len())
                    ),
                    Pos::new(p, starts[target])
                )
                .is_some()
            );
            let now = text(&c, p);
            let mut after: Vec<&str> = now.split_whitespace().collect();
            after.sort_unstable();
            assert_eq!(
                after, sorted_before,
                "case {case}: moving {:?} to {:?} split a word: {now:?}",
                words[source], words[target]
            );
        }
    }

    #[test]
    fn move_range_restores_a_space_the_selection_consumed() {
        let mut c = doc("<title>T</title><p>one autumn and</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 3), Pos::new(a, 8)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "one mn and");

        let mut c = doc("<title>T</title><p>allowed to do</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 4), Pos::new(a, 11)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "allo do");
    }

    #[test]
    fn move_range_inline_keeps_the_space_before_a_mid_word_cut() {
        let mut c = doc("<title>T</title><p>one autumn and</p><p>target</p><p>end</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range_inline((Pos::new(a, 4), Pos::new(a, 8)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "one mn and");
        assert_eq!(text(&c, b), "autu target");
    }

    #[test]
    fn move_range_does_not_split_a_mid_word_source() {
        let mut c = doc("<title>T</title><p>door</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 1), Pos::new(a, 3)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "dr");
        assert_eq!(text(&c, b), "oo target");

        let mut c = doc("<title>T</title><p>good</p><p>target</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 1), Pos::new(a, 4)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "g");
        assert_eq!(text(&c, b), "ood target");
    }

    #[test]
    fn move_range_does_not_space_a_mid_word_destination() {
        let mut c = doc("<title>T</title><p>measuring one</p><p>thread</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(a, 1), Pos::new(a, 11)), Pos::new(b, 3))
                .is_some()
        );
        assert_eq!(text(&c, a), "mne");
        assert_eq!(text(&c, b), "threasuring oead");
    }

    #[test]
    fn move_range_spaces_at_the_destination() {
        // A run ending in punctuation still gets one space before the next word.
        let mut c = doc("<title>T</title><p>walk to the ferry.</p><p>new st</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection {
            anchor: Pos::new(a, 12),
            head: Pos::new(a, 18),
        };
        assert!(
            c.move_range((Pos::new(a, 12), Pos::new(a, 18)), Pos::new(b, 0))
                .is_some()
        );
        assert_eq!(text(&c, a), "walk to the");
        assert_eq!(text(&c, b), "ferry. new st");

        // Punctuation before the run gets one space too.
        let mut c = doc("<title>T</title><p>end.</p><p>new</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(b, 0), Pos::new(b, 3)), Pos::new(a, 4))
                .is_some()
        );
        assert_eq!(text(&c, a), "end. new");
        assert_eq!(text(&c, b), "");

        // CJK stays unspaced.
        let mut c = doc("<title>T</title><p>中文 字</p><p>词</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        assert!(
            c.move_range((Pos::new(b, 0), Pos::new(b, 3)), Pos::new(a, 10))
                .is_some()
        );
        assert_eq!(text(&c, a), "中文 字词");
    }

    #[test]
    fn move_range_keeps_one_space_at_the_joins() {
        let mut c = doc("<title>t</title><p>engine garden, meadow paper</p>");
        let a = id(&c, 1);
        // The selected word has no spaces of its own: both joins must keep one.
        let (start, end) = c
            .move_range((Pos::new(a, 7), Pos::new(a, 14)), Pos::new(a, 27))
            .unwrap();
        assert_eq!(text(&c, a), "engine meadow paper garden,");
        assert_eq!(&text(&c, a)[start.offset..end.offset], "garden,");
        assert!(c.undo());
        assert_eq!(text(&c, a), "engine garden, meadow paper");
    }

    #[test]
    fn move_range_leaves_the_selection_on_text_units() {
        let mut c = doc("<title>t</title><blockquote><p>abc</p></blockquote><p>def</p><p>ghi</p>");
        let us: Vec<BlockId> = c.units().iter().map(|u| u.id).collect();
        // The run starts inside a quote: the moved blocks begin with the quote
        // container, which is not a caret unit.
        let (s, e, to) = (us[1], us[2], us[3]);
        let (start, end) = c
            .move_range((Pos::new(s, 0), Pos::new(e, 2)), Pos::new(to, 3))
            .unwrap();
        let now: Vec<BlockId> = c.units().iter().map(|u| u.id).collect();
        assert!(now.contains(&start.block), "{start:?} is on a unit");
        assert!(now.contains(&end.block), "{end:?} is on a unit");
    }

    #[test]
    fn move_range_into_a_list_keeps_the_list_item() {
        let mut c = doc("<title>t</title><p>alpha beta</p><ul><li>gamma</li></ul>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        let (start, end) = c
            .move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(b, 5))
            .unwrap();
        assert_eq!(text(&c, a), "alpha");
        assert_eq!(text(&c, b), "gamma beta");
        assert_eq!(c.kind_of(b), Some(&BlockKind::Bullet));
        assert_eq!(&text(&c, b)[start.offset..end.offset], "beta");
    }

    #[test]
    fn move_range_refuses_the_edges_inside_and_unsuitable_blocks() {
        let mut c =
            doc("<title>t</title><p>alpha beta</p><pre lang=\"rust\"><code>cd</code></pre><hr/>");
        let (a, code, hr) = (id(&c, 1), id(&c, 2), id(&c, 3));
        let before = xml(&c);
        for to in [Pos::new(a, 6), Pos::new(a, 8), Pos::new(a, 10)] {
            assert_eq!(c.move_range((Pos::new(a, 6), Pos::new(a, 10)), to), None);
        }
        // Title, code and atomic destinations or sources are refused.
        assert_eq!(
            c.move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(TITLE, 1)),
            None
        );
        assert_eq!(
            c.move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(code, 1)),
            None
        );
        assert_eq!(
            c.move_range((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(hr, 0)),
            None
        );
        assert_eq!(
            c.move_range((Pos::new(code, 0), Pos::new(code, 2)), Pos::new(a, 0)),
            None
        );
        assert_eq!(xml(&c), before);
        assert!(!c.undo());
    }

    #[test]
    fn move_range_refuses_a_table_cell() {
        let mut c = doc("<title>t</title><table><tr><td><p>ab</p></td></tr></table><p>cd</p>");
        let cell = id(&c, 1);
        let out = id(&c, 2);
        assert_eq!(
            c.move_range((Pos::new(cell, 0), Pos::new(cell, 2)), Pos::new(out, 0)),
            None
        );
    }

    #[test]
    fn moving_a_selection_by_a_paragraph() {
        let mut c = doc("<title>t</title><p>one two</p><p>three four</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(b, 5),
        };
        assert!(c.move_selection_paragraph(false));
        assert_eq!(text(&c, a), "three one two");
        assert_eq!(text(&c, b), "four");
        assert!(c.undo());
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 3),
        };
        assert!(c.move_selection_paragraph(true));
        assert_eq!(text(&c, a), "two");
        assert_eq!(text(&c, b), "three four one");
    }

    // ---- line commands (code editor shortcut mode)

    /// A core whose only body block holds `text`, with no undo history: tests
    /// build the soft-break lines directly, so one undo is one command.
    fn multiline(text: &str) -> (Core, BlockId) {
        let mut c = doc("<title>t</title><p></p>");
        let a = id(&c, 1);
        if let Some(t) = c.text_mut(a) {
            t.insert_plain(0, text, Marks::default());
        }
        (c, a)
    }

    #[test]
    fn code_lines_move_swaps_a_line_and_keeps_it_selected() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.move_lines(false));
        assert_eq!(text(&c, a), "two\none\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        assert!(c.undo());
        assert_eq!(text(&c, a), "one\ntwo\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 5)));
        assert!(c.move_lines(true));
        assert_eq!(text(&c, a), "one\nthree\ntwo");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 11)));
        assert!(c.undo());
        assert_eq!(text(&c, a), "one\ntwo\nthree");
        // The line's marks travel with it.
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.text_mut(a).unwrap().update_marks(4..7, |m| m.bold = true);
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.move_lines(false));
        assert_eq!(text(&c, a), "two\none\nthree");
        assert!(
            c.text_of(a)
                .unwrap()
                .slice(0..3)
                .runs
                .iter()
                .all(|r| r.marks.bold)
        );
    }

    #[test]
    fn code_lines_whole_block_takes_the_block_path() {
        let mut c = doc("<title>t</title><p>one</p><p>two</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.move_lines(true));
        assert!(xml(&c).starts_with("<title>t</title>\n<p>two</p>\n<p>one</p>"));
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        assert!(c.undo());
        assert!(xml(&c).starts_with("<title>t</title>\n<p>one</p>\n<p>two</p>"));
        assert!(!c.move_lines(false));
        // A list item moves as the item, child included; numbering renumbers.
        let mut c = doc("<title>t</title><ul><li>a<ul><li>a1</li></ul></li><li>b</li></ul>");
        let (a, a1, b) = (id(&c, 1), id(&c, 2), id(&c, 3));
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.move_lines(true));
        let ids: Vec<BlockId> = c.units().into_iter().map(|u| u.id).collect();
        assert_eq!(ids, vec![TITLE, b, a, a1]);
        assert!(c.block(a).unwrap().children.iter().any(|x| x.id == a1));
        assert!(c.undo());
        let ids: Vec<BlockId> = c.units().into_iter().map(|u| u.id).collect();
        assert_eq!(ids, vec![TITLE, a, a1, b]);
        // At the document's end there is nowhere to go.
        let mut c = doc("<title>t</title><p>one</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(!c.move_lines(true));
    }

    #[test]
    fn code_lines_move_crosses_the_block_edge() {
        // First line up into the previous paragraph's end.
        let mut c = doc("<title>t</title><p>one</p><p></p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.text_mut(b)
            .unwrap()
            .insert_plain(0, "two\nthree", Marks::default());
        c.sel = Selection::caret(Pos::new(b, 0));
        assert!(c.move_lines(false));
        assert_eq!(text(&c, a), "one\ntwo");
        assert_eq!(text(&c, b), "three");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 7),
            }
        );
        assert!(c.undo());
        assert_eq!(text(&c, a), "one");
        assert_eq!(text(&c, b), "two\nthree");
        // Last line down into the next paragraph's start.
        let mut c = doc("<title>t</title><p></p><p>next</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.text_mut(a)
            .unwrap()
            .insert_plain(0, "one\ntwo", Marks::default());
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.move_lines(true));
        assert_eq!(text(&c, a), "one");
        assert_eq!(text(&c, b), "two\nnext");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(b, 0),
                head: Pos::new(b, 3),
            }
        );
        assert!(c.undo());
        assert_eq!(text(&c, a), "one\ntwo");
        assert_eq!(text(&c, b), "next");
    }

    #[test]
    fn code_lines_duplicate_copies_once() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection {
            anchor: Pos::new(a, 4),
            head: Pos::new(a, 7),
        };
        assert!(c.duplicate_lines(true));
        assert_eq!(text(&c, a), "one\ntwo\ntwo\nthree");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 8),
                head: Pos::new(a, 11),
            }
        );
        assert!(c.undo());
        assert_eq!(text(&c, a), "one\ntwo\nthree");
        assert!(c.duplicate_lines(false));
        assert_eq!(text(&c, a), "one\ntwo\ntwo\nthree");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 7),
            }
        );
        // A one-line block duplicates as a new block with a fresh id.
        let mut c = doc("<title>t</title><p>one</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.duplicate_lines(true));
        let us = c.units();
        assert_eq!(us.len(), 3);
        assert_eq!(us[1].id, a);
        assert_ne!(us[2].id, a);
        assert_eq!(c.text_of(us[2].id).unwrap().text, "one");
        assert!(c.undo());
        assert_eq!(c.units().len(), 2);
        // Duplicating above puts the fresh block first.
        let mut c = doc("<title>t</title><p>one</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.duplicate_lines(false));
        let us = c.units();
        assert_ne!(us[1].id, a);
        assert_eq!(us[2].id, a);
    }

    #[test]
    fn code_lines_delete_handles_middle_last_and_whole() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.delete_lines());
        assert_eq!(text(&c, a), "one\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 4)));
        assert!(c.undo());
        // The last line takes the newline before it; the caret lands at the
        // previous line's end.
        c.sel = Selection::caret(Pos::new(a, 10));
        assert!(c.delete_lines());
        assert_eq!(text(&c, a), "one\ntwo");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 7)));
        assert!(c.undo());
        // A whole block goes, and the caret lands on the block after it.
        let mut c = doc("<title>t</title><p>one</p><p>two</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.delete_lines());
        assert_eq!(c.units().len(), 2);
        assert_eq!(c.units()[1].id, b);
        assert_eq!(c.sel, Selection::caret(Pos::new(b, 0)));
        assert!(c.undo());
        assert_eq!(c.units().len(), 3);
        assert_eq!(c.units()[1].id, a);
    }

    #[test]
    fn code_lines_insert_stays_inside_or_makes_a_block() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.insert_line(false));
        assert_eq!(text(&c, a), "one\ntwo\n\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 8)));
        assert!(c.undo());
        assert!(c.insert_line(true));
        assert_eq!(text(&c, a), "one\n\ntwo\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 4)));
        assert!(c.undo());
        // Above the block's first line: a new block before, of the same kind.
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.insert_line(true));
        let us = c.units();
        assert_eq!(us.len(), 3);
        assert_ne!(us[1].id, a);
        assert!(c.text_of(us[1].id).unwrap().text.is_empty());
        assert_eq!(c.sel, Selection::caret(Pos::new(us[1].id, 0)));
        assert!(c.undo());
        // Below the block's last line: a new block after it.
        let (mut c, a) = multiline("one\ntwo");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.insert_line(false));
        let us = c.units();
        assert_eq!(us.len(), 3);
        assert_eq!(us[1].id, a);
        assert!(c.text_of(us[2].id).unwrap().text.is_empty());
        assert_eq!(c.sel, Selection::caret(Pos::new(us[2].id, 0)));
        assert!(c.undo());
        // A code block takes its new line inside itself, indented.
        let mut c = doc("<title>t</title><pre><code>  let x = 1;</code></pre>");
        let code = id(&c, 1);
        c.sel = Selection::caret(Pos::new(code, 4));
        assert!(c.insert_line(false));
        assert_eq!(text(&c, code), "  let x = 1;\n  ");
        assert_eq!(c.sel, Selection::caret(Pos::new(code, 15)));
        assert!(c.undo());
        assert_eq!(text(&c, code), "  let x = 1;");
    }

    #[test]
    fn code_lines_select_widens_one_line_at_a_time() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.select_line());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 7),
            }
        );
        assert!(c.select_line());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 13),
            }
        );
        assert!(!c.select_line());
        // At the block's last line it reaches the next block's first line.
        let mut c = doc("<title>t</title><p></p><p>next</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.text_mut(a)
            .unwrap()
            .insert_plain(0, "one\ntwo", Marks::default());
        c.sel = Selection {
            anchor: Pos::new(a, 4),
            head: Pos::new(a, 7),
        };
        assert!(c.select_line());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(b, 4),
            }
        );
    }

    #[test]
    fn code_lines_join_takes_a_space_or_none_between_cjk() {
        let (mut c, a) = multiline("one\ntwo\nthree");
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.join_lines());
        assert_eq!(text(&c, a), "one two\nthree");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 3)));
        assert!(c.undo());
        // A two-line selection joins both.
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 7),
        };
        assert!(c.join_lines());
        assert_eq!(text(&c, a), "one two three");
        assert!(c.undo());
        // CJK takes no space.
        let (mut c, a) = multiline("汉字\n字母");
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.join_lines());
        assert_eq!(text(&c, a), "汉字字母");
        // The next block joins in at the block's last line.
        let mut c = doc("<title>t</title><p>one</p><p>two</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 3));
        assert!(c.join_lines());
        assert_eq!(text(&c, a), "one two");
        assert_eq!(c.units().len(), 2);
        assert!(c.undo());
        assert_eq!(c.units().len(), 3);
        assert_eq!(c.text_of(b).unwrap().text, "two");
        // A code block's lines are not joined into prose.
        let mut c = doc("<title>t</title><pre><code>a\nb</code></pre>");
        let code = id(&c, 1);
        c.sel = Selection::caret(Pos::new(code, 0));
        assert!(!c.join_lines());
    }

    #[test]
    fn code_lines_indent_and_outdent_inside_a_block() {
        let (mut c, a) = multiline("aa\nbb");
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 5),
        };
        assert!(c.indent_lines());
        assert_eq!(text(&c, a), "  aa\n  bb");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 2),
                head: Pos::new(a, 9),
            }
        );
        assert!(c.outdent_lines());
        assert_eq!(text(&c, a), "aa\nbb");
        assert!(c.undo());
        assert_eq!(text(&c, a), "  aa\n  bb");
        assert!(c.undo());
        assert_eq!(text(&c, a), "aa\nbb");
        assert!(!c.outdent_lines());
        // A one-line block keeps the standard nesting indent.
        let mut c = doc("<title>t</title><p>a</p><p>b</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(b, 0));
        assert!(c.indent_lines());
        assert!(c.block(a).unwrap().children.iter().any(|x| x.id == b));
        assert!(c.undo());
        assert!(!c.block(a).unwrap().children.iter().any(|x| x.id == b));
    }

    #[test]
    fn code_lines_toggle_case_once() {
        let mut c = doc("<title>t</title><p>aBc</p>");
        let a = id(&c, 1);
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 2),
        };
        assert!(c.toggle_case());
        assert_eq!(text(&c, a), "Abc");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 2),
            }
        );
        assert!(c.undo());
        assert_eq!(text(&c, a), "aBc");
        // Across blocks, each block's part is transformed; one undo restores both.
        let mut c = doc("<title>t</title><p>ab</p><p>cd</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(b, 2),
        };
        assert!(c.toggle_case());
        assert_eq!(text(&c, a), "AB");
        assert_eq!(text(&c, b), "CD");
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(b, 2),
            }
        );
        assert!(c.undo());
        assert_eq!(text(&c, a), "ab");
        assert_eq!(text(&c, b), "cd");
        // A caret has nothing to transform.
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(!c.toggle_case());
    }

    #[test]
    fn code_lines_refuse_title_tables_and_code_boundaries() {
        let mut c = doc("<title>title</title><p>a</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        assert!(!c.move_lines(true));
        assert!(!c.duplicate_lines(true));
        assert!(!c.delete_lines());
        assert!(!c.insert_line(false));
        assert!(!c.insert_line(true));
        assert!(!c.join_lines());
        assert!(!c.toggle_case());
        // A table cell is not a line the commands edit.
        let mut c = doc("<title>t</title><table><tr><td><p>ab</p></td></tr></table><p>cd</p>");
        let cell = id(&c, 1);
        c.sel = Selection::caret(Pos::new(cell, 0));
        assert!(!c.move_lines(true));
        assert!(!c.delete_lines());
        assert!(!c.insert_line(false));
        // A code block's first line does not move out into prose.
        let mut c = doc("<title>t</title><p>a</p><pre><code>b\nc</code></pre>");
        let code = id(&c, 2);
        c.sel = Selection::caret(Pos::new(code, 0));
        assert!(!c.move_lines(false));
        // Inside the code block a line can still be inserted.
        assert!(c.insert_line(true));
        assert_eq!(text(&c, code), "\nb\nc");
        assert_eq!(c.sel, Selection::caret(Pos::new(code, 0)));
    }

    // ---- several selections (code editor mode)

    #[test]
    fn code_carets_select_next_occurrence_and_undo_it() {
        let mut c = doc("<title>t</title><p>alpha beta alpha gamma alpha</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(c.select_next_occurrence());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 5),
            }
        );
        assert!(c.extras().is_empty());
        assert!(c.select_next_occurrence());
        assert_eq!(
            c.extras(),
            &[Selection {
                anchor: Pos::new(a, 11),
                head: Pos::new(a, 16),
            }]
        );
        assert!(c.select_next_occurrence());
        assert_eq!(c.extras().len(), 2);
        // ⌘U walks the selection commands back, not the document.
        assert!(c.undo_last_selection());
        assert_eq!(c.extras().len(), 1);
        assert!(c.undo_last_selection());
        assert!(c.extras().is_empty());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 5),
            }
        );
        assert!(c.undo_last_selection());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 2)));
        assert!(!c.undo_last_selection());
    }

    /// Chinese words touch: ⌘D must still read each one as a whole word.
    #[test]
    fn occurrences_of_a_chinese_word_are_found_among_touching_words() {
        // 我|喜欢|写作|，|他|喜欢|画画
        let mut c = doc("<title>T</title><p>我喜欢写作，他喜欢画画</p>");
        let p = id(&c, 1);
        c.sel = Selection::caret(Pos::new(p, 6));
        assert!(c.select_next_occurrence());
        assert_eq!((c.sel.anchor.offset, c.sel.head.offset), (3, 9));
        assert!(c.select_next_occurrence());
        assert_eq!(c.extras.len(), 1);
    }

    #[test]
    fn code_carets_select_all_occurrences_across_blocks() {
        let mut c = doc("<title>t</title><p>alpha beta alpha gamma alpha</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(c.select_all_occurrences());
        assert_eq!(c.sel.anchor, Pos::new(a, 0));
        assert_eq!(c.sel.head, Pos::new(a, 5));
        assert_eq!(c.extras().len(), 2);
        assert_eq!(c.extras()[0].anchor, Pos::new(a, 11));
        assert_eq!(c.extras()[1].anchor, Pos::new(a, 23));
        // Two paragraphs, the same word twice: both are selected.
        let mut c = doc("<title>t</title><p>word one</p><p>word two</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.select_all_occurrences());
        assert_eq!(c.sel.anchor, Pos::new(a, 0));
        assert_eq!(c.extras().len(), 1);
        assert_eq!(c.extras()[0].anchor, Pos::new(b, 0));
        assert_eq!(c.extras()[0].head, Pos::new(b, 4));
    }

    #[test]
    fn code_carets_skip_one_occurrence() {
        let mut c = doc("<title>t</title><p>alpha beta alpha gamma alpha</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(c.skip_occurrence());
        assert_eq!(c.sel.anchor, Pos::new(a, 0));
        assert_eq!(c.sel.head, Pos::new(a, 5));
        // The second occurrence is skipped; the third is added.
        assert_eq!(c.extras().len(), 1);
        assert_eq!(c.extras()[0].anchor, Pos::new(a, 23));
        assert!(c.undo_last_selection());
        assert_eq!(
            c.sel,
            Selection::caret(Pos::new(a, 2)),
            "⌘U undoes the skip's selection too"
        );
        // Two occurrences: there is nothing after the skipped one.
        let mut c = doc("<title>t</title><p>word one word</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(!c.skip_occurrence());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
    }

    #[test]
    fn code_carets_type_at_every_caret_in_one_undo() {
        let mut c = doc("<title>t</title><p>one two</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.add_caret(Pos::new(a, 4)));
        c.insert_text("X");
        assert_eq!(text(&c, a), "Xone Xtwo");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 6))]);
        assert!(c.undo());
        assert_eq!(text(&c, a), "one two");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 0)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 4))]);
        // One step per command: there is no older state to undo to.
        assert!(!c.undo());
    }

    #[test]
    fn code_carets_backspace_and_forward_delete_at_every_caret() {
        let mut c = doc("<title>t</title><p>ab cd</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.add_caret(Pos::new(a, 4)));
        c.backspace();
        assert_eq!(text(&c, a), "b d");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 0)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 2))]);
        assert!(c.undo());
        assert_eq!(text(&c, a), "ab cd");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 4))]);
        // Forward delete: the first character and the third one go, one step.
        let mut c = doc("<title>t</title><p>ab cd</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.add_caret(Pos::new(a, 3)));
        c.delete_forward();
        assert_eq!(text(&c, a), "b d");
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 0)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 2))]);
        assert!(c.undo());
        assert_eq!(text(&c, a), "ab cd");
    }

    #[test]
    fn code_carets_add_above_and_below_at_the_same_column() {
        let (mut c, a) = multiline("aa\nbb\ncc");
        c.sel = Selection::caret(Pos::new(a, 4));
        assert!(c.add_caret_above());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 1))]);
        assert!(c.add_caret_below());
        assert_eq!(c.extras().len(), 2);
        assert_eq!(c.extras()[1], Selection::caret(Pos::new(a, 7)));
        // Across a block edge the column is kept in the neighbouring block.
        let mut c = doc("<title>t</title><p>ab</p><p>cd</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.add_caret_below());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(b, 1))]);
    }

    /// C07-01: the column is counted in characters, so a caret added over
    /// CJK text lands on a character edge, and Backspace or Delete at it
    /// does not slice inside a character.
    #[test]
    fn code_carets_added_over_cjk_land_on_character_edges() {
        // "中文字中文字" starts at byte 7; four characters in is byte 7 + 12.
        let (mut c, a) = multiline("abcdef\n中文字中文字");
        c.sel = Selection::caret(Pos::new(a, 4));
        assert!(c.add_caret_below());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 19))]);
        c.backspace();
        assert_eq!(text(&c, a), "abcef\n中文字文字");
        // Back up from CJK to ASCII: four characters in is byte 4.
        let (mut c, a) = multiline("abcdef\n中文字中文字");
        c.sel = Selection::caret(Pos::new(a, 19));
        assert!(c.add_caret_above());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(a, 4))]);
        // Across a block edge into a CJK paragraph.
        let mut c = doc("<title>t</title><p>abcdef</p><p>中文字</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 4));
        assert!(c.add_caret_below());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(b, 9))]);
        c.sel = Selection::caret(Pos::new(a, 2));
        c.clear_extras();
        assert!(c.add_caret_below());
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(b, 6))]);
        c.delete_forward();
        assert_eq!(text(&c, a), "abdef");
        assert_eq!(text(&c, b), "中文");
        // A caret asked for mid-character lands on the character's start.
        let mut c = doc("<title>t</title><p>ab</p><p>中文</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(c.add_caret(Pos::new(b, 4)));
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(b, 3))]);
        c.backspace();
        assert_eq!(text(&c, b), "文");
    }

    fn undo_len(c: &Core) -> usize {
        c.undo.len()
    }

    /// C07-03: Tab or Shift+Tab that can move nothing opens no undo step and
    /// leaves the note clean.
    #[test]
    fn a_tab_that_moves_nothing_opens_no_undo_step() {
        let mut c = doc("<title>t</title><p>one</p><p>two</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        c.dirty = false;
        for _ in 0..5 {
            c.outdent();
            c.indent();
        }
        assert_eq!(undo_len(&c), 0);
        assert!(!c.dirty);
        // A Tab that moves something is still one step.
        let b = id(&c, 2);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.indent();
        assert_eq!(undo_len(&c), 1);
        assert!(c.dirty);
    }

    /// C07-04: the divider shortcut's undo step holds the text after the caret.
    #[test]
    fn one_undo_of_the_divider_shortcut_brings_the_tail_back() {
        let mut c = doc("<title>t</title><p>---text</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 3));
        assert!(c.markdown_divider());
        assert!(c.undo());
        assert_eq!(text(&c, a), "---text");
    }

    /// C07-05: ⌘⇧U swaps case run by run; bold and links inside keep their marks.
    #[test]
    fn toggle_case_keeps_the_marks_inside_the_range() {
        let mut c = doc("<title>t</title><p>ab<b>cd</b>ef</p>");
        let a = id(&c, 1);
        let before: Vec<_> = c.text_of(a).unwrap().runs.clone();
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 6),
        };
        assert!(c.toggle_case());
        let t = c.text_of(a).unwrap();
        assert_eq!(t.text, "ABCDEF");
        assert_eq!(t.runs, before);
    }

    /// C07-08: text that reaches the title from a deletion or a merge is one
    /// plain line.
    #[test]
    fn text_merged_into_the_title_is_one_plain_line() {
        let mut c = doc("<title>T</title><p>x</p>");
        let a = id(&c, 1);
        if let Some(t) = c.text_mut(a) {
            *t = RichText::default();
            t.push("a\nb", Marks::default());
            t.push(
                "c",
                Marks {
                    bold: true,
                    ..Marks::default()
                },
            );
        }
        c.sel = Selection {
            anchor: Pos::new(TITLE, 1),
            head: Pos::new(a, 1),
        };
        c.delete_forward();
        assert_eq!(c.doc.title.text, "T bc");
        assert!(!c.doc.title.text.contains('\n'));
        assert!(c.doc.title.runs.iter().all(|r| r.marks == Marks::default()));
        // Backspace at the body's start into the title, when allowed.
        let mut c = doc("<title>T</title><p>x</p>");
        let a = id(&c, 1);
        if let Some(t) = c.text_mut(a) {
            *t = RichText::default();
            t.push(
                "a\nb",
                Marks {
                    bold: true,
                    ..Marks::default()
                },
            );
        }
        c.backspace_to_title = true;
        c.sel = Selection::caret(Pos::new(a, 0));
        c.backspace();
        assert_eq!(c.doc.title.text, "Ta b");
        assert!(c.doc.title.runs.iter().all(|r| r.marks == Marks::default()));
    }

    /// Things a paragraph holds and code cannot, the title only in part.
    const CARRIED: [&str; 4] = [
        "<a href=\"https://a.com\">link</a>",
        "<time expire-time=\"1761200000000\" notify-time=\"1761199700000\" should-notify=\"false\">x</time>",
        "<source path=\"/a/c.pdf\" name=\"c.pdf\"/>",
        "<latex>x^2</latex>",
    ];
    const STYLED: [&str; 3] = [
        "<b>bold</b>",
        "<del>struck</del>",
        "<span text-color=\"red\">red</span>",
    ];

    /// The words after a selection were never chosen: when code cannot hold them whole they stay
    /// a line of their own, whichever command took the selection.
    #[test]
    fn a_selection_from_code_leaves_a_styled_or_chipped_rest_on_its_own_line() {
        let ops: [(&str, fn(&mut Core), &str); 4] = [
            ("delete", Core::delete_selection, "co"),
            ("backspace", Core::backspace, "co"),
            ("type over", |c| c.insert_text("y"), "coy"),
            ("paste over", |c| c.paste_text("1\n2"), "co1\n2"),
        ];
        for rest in CARRIED.iter().chain(&STYLED) {
            for (name, op, code_after) in ops {
                let mut c = doc(&format!(
                    "<title>T</title><pre lang=\"plaintext\"><code>code</code></pre><p>gone {rest}</p>"
                ));
                let before = xml(&c);
                let (code, p) = (id(&c, 1), id(&c, 2));
                let kept = c.text_of(p).unwrap().slice(5..c.len_of(p));
                c.sel = Selection {
                    anchor: Pos::new(code, 2),
                    head: Pos::new(p, 5),
                };
                op(&mut c);
                assert_eq!(c.text_of(code).unwrap().text, code_after, "{name} {rest}");
                assert_eq!(c.text_of(p), Some(&kept), "{name} {rest}");
                assert!(c.undo());
                assert_eq!(xml(&c), before, "{name} {rest}");
            }
        }
    }

    /// Plain words, and inline code (which says nothing more inside code), still join.
    #[test]
    fn a_selection_from_code_joins_a_plain_rest() {
        for rest in ["plain", "<code>mono</code>"] {
            let mut c = doc(&format!(
                "<title>T</title><pre lang=\"plaintext\"><code>code</code></pre><p>gone {rest}</p>"
            ));
            let (code, p) = (id(&c, 1), id(&c, 2));
            c.sel = Selection {
                anchor: Pos::new(code, 2),
                head: Pos::new(p, 5),
            };
            c.delete_selection();
            let words = if rest == "plain" { "coplain" } else { "comono" };
            assert_eq!(c.text_of(code).unwrap(), &RichText::plain(words));
            assert!(c.block(p).is_none());
        }
    }

    /// The title takes words and lets their styles go, but a link, an object or a commented
    /// word keeps them in the body: from a selection, Delete at its end and Backspace into it.
    #[test]
    fn the_title_never_takes_what_it_would_lose() {
        let body = |rest: &str| doc(&format!("<title>T</title><p>{rest}</p>"));
        let commented = |c: &mut Core, p: BlockId| c.anchored = vec![(p, c.len_of(p))];
        for (rest, comment) in CARRIED.iter().map(|r| (*r, false)).chain([("noted", true)]) {
            let mut c = body(rest);
            let p = id(&c, 1);
            if comment {
                commented(&mut c, p);
            }
            let before = xml(&c);
            let text = c.text_of(p).cloned();

            c.sel = Selection::caret(Pos::new(TITLE, 1));
            c.delete_forward();
            assert_eq!(xml(&c), before, "Delete {rest}");
            assert_eq!(c.sel, Selection::caret(Pos::new(TITLE, 1)));
            assert!(!c.undo(), "Delete {rest} left an undo step");

            c.backspace_to_title = true;
            c.sel = Selection::caret(Pos::new(p, 0));
            c.backspace();
            assert_eq!(xml(&c), before, "Backspace {rest}");
            assert_eq!(c.sel, Selection::caret(Pos::new(TITLE, 1)));

            c.sel = Selection {
                anchor: Pos::new(TITLE, 0),
                head: Pos::new(p, 0),
            };
            c.delete_selection();
            assert_eq!(c.doc.title.text, "", "selection {rest}");
            assert_eq!(c.text_of(p), text.as_ref(), "selection {rest}");
        }
        for rest in STYLED {
            let mut c = body(rest);
            let words = format!("T{}", c.text_of(id(&c, 1)).unwrap().text);
            c.sel = Selection::caret(Pos::new(TITLE, 1));
            c.delete_forward();
            assert_eq!(c.doc.title.text, words, "{rest}");
        }
        // A comment on words the selection takes does not hold back the rest.
        let mut c = body("noted tail");
        let p = id(&c, 1);
        c.anchored = vec![(p, 5)];
        c.sel = Selection {
            anchor: Pos::new(TITLE, 1),
            head: Pos::new(p, 5),
        };
        c.delete_selection();
        assert_eq!(c.doc.title.text, "T tail");
    }

    /// Undo brings the other cursors back; the next command may be one that acts at one only
    /// (a soft keyboard's Return, Vim's `o`). The others would be left past their text.
    #[test]
    fn an_edit_at_one_cursor_drops_the_others() {
        fn vim_open_line(c: &mut Core) {
            use crate::editor::vim::{VimKey, VimState};
            let mut vim = VimState::default();
            vim.enter_normal(c);
            vim.handle_key(c, VimKey::char('O'));
        }
        let ops: [(&str, fn(&mut Core)); 4] = [
            ("vim O", vim_open_line),
            ("enter", Core::enter),
            ("paste lines", |c| c.paste_text("1\n2")),
            ("paste blocks", |c| c.paste_blocks(vec![Block::text("😀")])),
        ];
        for (name, op) in ops {
            let mut c = doc("<title>T</title><p>ab cd</p>");
            let p = id(&c, 1);
            c.sel = Selection::caret(Pos::new(p, 1));
            assert!(c.add_caret(Pos::new(p, 5)));
            c.insert_text("x");
            assert!(c.undo());
            assert_eq!(c.extras().len(), 1);
            op(&mut c);
            assert!(c.extras().is_empty(), "{name}");
            // Undo of that command brings both back.
            assert!(c.undo());
            assert_eq!(c.extras().len(), 1, "{name}");
        }
    }

    /// C07-11: a selection whose ends are both gone deletes nothing instead
    /// of slicing a reversed range.
    #[test]
    fn deleting_a_selection_whose_ends_are_gone_does_not_panic() {
        let mut c = doc("<title>t</title><p>one</p><p>two</p>");
        let before = xml(&c);
        c.sel = Selection {
            anchor: Pos::new(BlockId(9_000), 0),
            head: Pos::new(BlockId(9_001), 0),
        };
        c.delete_selection_inner();
        assert_eq!(xml(&c), before);
    }

    /// A03-15: a caller that checkpoints and then makes an edit that
    /// checkpoints again (a link's new text) gets one undo step, not two.
    #[test]
    fn a_second_checkpoint_before_any_change_opens_no_step() {
        let mut c = doc("<title>t</title><p>one</p>");
        let a = id(&c, 1);
        c.checkpoint(EditKind::Other);
        c.break_coalescing();
        c.replace_in_block(a, 0..3, "two");
        assert_eq!(undo_len(&c), 1);
        assert!(c.undo());
        assert_eq!(text(&c, a), "one");
        assert!(!c.undo());
    }

    /// C07-09: Core itself drops a secondary caret an edit left out of range,
    /// and copying with one does not panic.
    #[test]
    fn fix_selection_drops_carets_left_out_of_range() {
        let mut c = doc("<title>t</title><p>abcdef</p><p>中文</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 0));
        c.extras = vec![
            Selection::caret(Pos::new(a, 99)),
            Selection::caret(Pos::new(b, 4)),
            Selection::caret(Pos::new(b, 3)),
        ];
        assert_eq!(c.selection_text(c.extras[0]), "");
        c.fix_selection();
        assert_eq!(c.extras(), &[Selection::caret(Pos::new(b, 3))]);
    }

    #[test]
    fn grapheme_steps_are_total_off_a_character_edge() {
        assert_eq!(prev_grapheme("中文", 4), 0);
        assert_eq!(next_grapheme("中文", 4), 6);
        assert_eq!(prev_grapheme("ab", 9), 1);
        assert_eq!(next_grapheme("ab", 9), 2);
    }

    #[test]
    fn code_carets_refuse_the_title_overlaps_and_switch_modes() {
        let mut c = doc("<title>title</title><p>one two</p>");
        let a = id(&c, 1);
        assert!(!c.add_caret(Pos::new(TITLE, 0)));
        c.sel = Selection::caret(Pos::new(a, 0));
        assert!(!c.add_caret(Pos::new(a, 0)), "the primary's own place");
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(a, 3),
        };
        assert!(!c.add_caret(Pos::new(a, 1)), "inside the selection");
        assert!(c.add_caret(Pos::new(a, 4)));
        assert_eq!(c.selections().len(), 2);
        // A block selection is a single-caret mode.
        c.select_block(a);
        assert!(c.extras().is_empty());
    }

    // ---- growing selections (code editor mode, phase 3)

    #[test]
    fn code_grow_selection_word_line_block_and_back() {
        let (mut c, a) = multiline("one two\nthree four");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 7),
            }
        );
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 7),
            }
        );
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 18),
            }
        );
        assert!(c.expand_selection());
        assert_eq!(c.block_sel, Some(BlockSel { anchor: a, head: a }));
        assert!(!c.expand_selection(), "a root block has no parent");
        assert!(c.shrink_selection());
        assert_eq!(c.block_sel, None);
        assert_eq!(c.sel.head, Pos::new(a, 18));
        assert!(c.shrink_selection());
        assert_eq!(c.sel.head, Pos::new(a, 7));
        assert!(c.shrink_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 4),
                head: Pos::new(a, 7),
            }
        );
        assert!(c.shrink_selection());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 5)));
        assert!(!c.shrink_selection());
    }

    #[test]
    fn code_grow_selection_climbs_to_the_parent_block() {
        // A quote is a container block; list items are flat siblings here.
        let mut c = doc("<title>t</title><blockquote><p>one</p></blockquote>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(a, 3),
            }
        );
        // The word is the whole item's line and text: the next step is the block.
        assert!(c.expand_selection());
        let item = c.block_sel.expect("the item is block-selected");
        assert_eq!(item.anchor, a);
        assert!(c.expand_selection());
        let parent = c.block_sel.expect("the list is block-selected");
        assert_ne!(parent.anchor, a);
        assert_eq!(parent.head, parent.anchor);
        assert!(c.shrink_selection());
        assert_eq!(c.block_sel, Some(item));
    }

    #[test]
    fn code_grow_selection_crosses_to_block_selection_and_refuses_tables() {
        let mut c = doc("<title>t</title><p>a</p><p>b</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection {
            anchor: Pos::new(a, 0),
            head: Pos::new(b, 1),
        };
        assert!(c.expand_selection());
        assert_eq!(c.block_sel, Some(BlockSel { anchor: a, head: b }));
        assert!(c.shrink_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(a, 0),
                head: Pos::new(b, 1),
            }
        );
        let mut c = doc("<title>t</title><table><tr><td><p>ab</p></td></tr></table>");
        let cell = id(&c, 1);
        c.sel = Selection::caret(Pos::new(cell, 1));
        assert!(!c.expand_selection());
    }

    #[test]
    fn code_grow_selection_in_the_title_and_after_an_edit() {
        let mut c = doc("<title>hello world</title><p>x</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(TITLE, 0),
                head: Pos::new(TITLE, 5),
            }
        );
        assert!(c.expand_selection());
        assert_eq!(
            c.sel,
            Selection {
                anchor: Pos::new(TITLE, 0),
                head: Pos::new(TITLE, 11),
            }
        );
        assert!(!c.expand_selection());
        assert!(c.shrink_selection());
        assert_eq!(c.sel.head, Pos::new(TITLE, 5));
        // An edit ends the growth history.
        let (mut c, a) = multiline("one two");
        c.sel = Selection::caret(Pos::new(a, 5));
        assert!(c.expand_selection());
        c.insert_text("X");
        assert!(!c.shrink_selection());
    }

    #[test]
    fn code_carets_copy_and_cut_every_selection() {
        let mut c = doc("<title>t</title><p>alpha beta alpha</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(c.select_all_occurrences());
        let (copied, blocks) = c.copied().expect("both occurrences copy");
        assert_eq!(copied, "alpha\nalpha");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].text.text, "alpha");
        assert_eq!(blocks[1].text.text, "alpha");
        // Cut is copy plus deleting every selection.
        c.delete_selection();
        assert_eq!(text(&c, a), " beta ");
        assert_eq!(c.selections().len(), 2);
    }

    /// Slice 4 step 1: the held frame is the stored value the drop commits,
    /// not a second computation. The affected blocks keep their real ids.
    #[test]
    fn move_frame_is_the_value_the_drop_commits() {
        let base = doc("<title>t</title><p>alpha beta gamma</p><p>one two three</p>");
        let (a, b) = (id(&base, 1), id(&base, 2));
        let source = (Pos::new(a, 6), Pos::new(a, 10));
        let to = Pos::new(b, 4);
        let plan = base.clone();
        let frame = plan
            .plan_move_frame(source, to)
            .expect("a planned cross-block move");
        let texts: Vec<_> = frame
            .blocks
            .iter()
            .map(|b| (b.id, b.text.plain_text()))
            .collect();
        assert_eq!(texts[0], (a, "alpha gamma".into()));
        assert_eq!(texts[1], (b, "one beta two three".into()));
        let mut committed = base.clone();
        let sel = committed
            .commit_move_frame(&frame)
            .expect("the stored frame commits");
        assert_eq!(sel, frame.selection);
        assert_eq!(text(&committed, a), "alpha gamma");
        assert_eq!(text(&committed, b), "one beta two three");
        assert_eq!(base.doc, plan.doc, "planning never edits the document");
    }

    /// The app's QA 75 N36 drop: a run from a paragraph's start into the next
    /// paragraph moves whole; the stored frame commits.
    #[test]
    fn a_whole_paragraph_move_frame_commits() {
        let mut c = doc(
            "<title>t</title><h1>N</h1><p>When an adult says</p><p>Nobody is born</p><p>I am my own</p><p>Can anyone really learn?</p>",
        );
        let (a, b, t) = (id(&c, 2), id(&c, 3), id(&c, 5));
        let frame = c
            .plan_move_frame((Pos::new(a, 0), Pos::new(b, 1)), Pos::new(t, 24))
            .expect("a planned move");
        assert!(c.commit_move_frame(&frame).is_some());
        let mut seen = HashSet::default();
        c.doc
            .for_each_block(|b| assert!(seen.insert(b.id), "{:?} twice", b.id));
        // It left its place and is still the same block.
        assert_ne!(id(&c, 2), a);
        assert_eq!(c.text_of(a).unwrap().text, "When an adult says");
    }

    /// A frame that would leave a block twice commits nothing (found by the
    /// fuzzer, seed 27: a source that starts in a child and ends in its parent).
    #[test]
    fn a_move_frame_never_duplicates_a_block() {
        let mut c = doc("<title>t</title><p>中</p><p>éxy字1字1中<p>中文</p><p></p></p>");
        let (p, k1, k2) = (id(&c, 2), id(&c, 3), id(&c, 4));
        let Some(frame) = c.plan_move_frame((Pos::new(k1, 0), Pos::new(p, 12)), Pos::new(k2, 0))
        else {
            return;
        };
        let _ = c.commit_move_frame(&frame);
        let mut seen = HashSet::default();
        c.doc
            .for_each_block(|b| assert!(seen.insert(b.id), "{:?} twice", b.id));
    }

    /// A02-01: an edit made while the drag is held makes the stored frame
    /// stale; the drop commits nothing and the edit stays.
    #[test]
    fn a_stale_move_frame_commits_nothing() {
        let mut c = doc("<title>t</title><p>alpha beta gamma</p><p>one two three</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        let frame = c
            .plan_move_frame((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(b, 4))
            .expect("a planned move");
        c.sel = Selection::caret(Pos::new(b, 13));
        c.insert_text("!");
        assert_eq!(c.commit_move_frame(&frame), None);
        assert_eq!(text(&c, a), "alpha beta gamma");
        assert_eq!(text(&c, b), "one two three!");
    }

    /// A plan costs the same however far the run goes: it holds the run and the destination,
    /// never the paragraphs between, which only shift.
    #[test]
    fn a_move_plan_holds_the_run_and_the_destination_only() {
        let body: String = (0..200).map(|i| format!("<p>words {i}</p>")).collect();
        let base = doc(&format!("<title>t</title>{body}"));
        let (a, b, far) = (id(&base, 2), id(&base, 3), id(&base, 190));
        let plan = |from: Pos, to: Pos, at: Pos| {
            let frame = base
                .plan_move_frame((from, to), at)
                .expect("a planned move");
            let mut committed = base.clone();
            committed
                .commit_move_frame(&frame)
                .expect("the frame commits");
            assert_eq!(committed.units().len(), base.units().len());
            frame.blocks.len()
        };
        assert_eq!(plan(Pos::new(a, 0), Pos::new(a, 5), Pos::new(far, 0)), 2);
        assert_eq!(plan(Pos::new(a, 0), Pos::new(b, 7), Pos::new(far, 9)), 3);
    }

    /// Slice 4 step 1: a multi-block frame is a list of edits, not a `\n`
    /// splice. The carried blocks keep their ids through plan and commit.
    #[test]
    fn move_frame_multi_block_keeps_paragraphs_and_ids() {
        let base = doc("<title>t</title><p>alpha beta</p><p>gamma delta</p><p>one two</p>");
        let (a, b, c) = (id(&base, 1), id(&base, 2), id(&base, 3));
        let source = (Pos::new(a, 6), Pos::new(b, 5));
        let to = Pos::new(c, 7);
        let frame = base
            .plan_move_frame(source, to)
            .expect("a planned multi-block move");
        let ids: Vec<_> = frame.blocks.iter().map(|b| b.id).collect();
        assert!(ids.contains(&a), "the source head keeps its id");
        assert!(ids.contains(&b), "the source tail keeps its id");
        let mut committed = base.clone();
        committed
            .commit_move_frame(&frame)
            .expect("the frame commits");
        assert_eq!(text(&committed, a), "alpha");
        assert_eq!(text(&committed, b), "delta");
        assert_eq!(text(&committed, c), "one two");
        let after: Vec<_> = committed
            .units()
            .into_iter()
            .filter(|u| u.text)
            .map(|u| (u.id, text(&committed, u.id)))
            .collect();
        assert!(after.contains(&(a, "alpha".into())));
        assert!(after.contains(&(b, "delta".into())));
        assert!(
            after.iter().any(|(_, t)| t == "beta") && after.iter().any(|(_, t)| t == "gamma"),
            "the carried run keeps its paragraph break"
        );
        let texts: Vec<_> = committed
            .doc
            .blocks
            .iter()
            .map(|b| b.text.plain_text())
            .collect();
        assert_eq!(
            texts,
            ["alpha", "delta", "one two", "beta", "gamma"],
            "every paragraph survives the move in order"
        );
    }

    /// Slice 4 step 3: the run landed strictly inside the mark. The new quote
    /// is one hull covering both surviving sides and the run, not a shrink.
    #[test]
    fn move_map_run_inside_a_mark_is_one_hull() {
        let base = doc("<title>t</title><p>alpha beta gamma delta</p>");
        let a = id(&base, 1);
        let frame = base
            .plan_move_frame((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(a, 16))
            .expect("a planned same-block move");
        let (_, range) = frame.map.mark_range(a, 0..16).expect("the mark maps");
        let new = &frame.blocks[0].text.plain_text();
        assert_eq!(&new[range], "alpha gamma beta");
    }

    /// Slice 4 step 3: the insertion at a mark's edges excludes the run; an
    /// end at the slot stays before, a start at the slot follows it.
    #[test]
    fn move_map_edges_exclude_the_run() {
        let base = doc("<title>t</title><p>alpha beta gamma</p><p>six seven eight</p>");
        let (a, b) = (id(&base, 1), id(&base, 2));
        let frame = base
            .plan_move_frame((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(b, 4))
            .expect("a planned cross-block move");
        let new = frame.blocks[1].text.plain_text();
        let (_, before) = frame.map.mark_range(b, 0..4).expect("the end edge");
        let (_, after) = frame.map.mark_range(b, 4..9).expect("the start edge");
        assert_eq!(&new[before], "six ");
        assert_eq!(&new[after], "seven");
    }

    /// Slice 4 step 3: a mark wholly on the run is re-homed to the carried
    /// words in the target block; it never stays on the source seam.
    #[test]
    fn move_map_rehomes_a_mark_on_the_run() {
        let base = doc("<title>t</title><p>alpha beta gamma</p><p>six seven eight</p>");
        let (a, b) = (id(&base, 1), id(&base, 2));
        let frame = base
            .plan_move_frame((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(b, 4))
            .expect("a planned cross-block move");
        let (block, range) = frame
            .map
            .mark_range(a, 6..10)
            .expect("the mark follows the run");
        assert_eq!(block, b);
        let target = frame.blocks[1].text.plain_text();
        assert_eq!(&target[range], "beta");
    }

    /// The tester's Congestion case: a selection ending mid-word, dropped
    /// later in the same paragraph. One undo must give the exact text back
    /// and redo the exact moved text, through both the keyboard move and
    /// the drag's stored frame.
    #[test]
    fn undo_after_a_mid_word_move_is_exact() {
        let para = "Stockholm and London show that a central zone cuts traffic quickly. Extending the zone is harder, but the same logic applies: a fee that is clear and predictable works better than a patchwork of exemptions.";
        let run_at = para.find("Extending").expect("the run");
        let run_end = run_at + "Extending the z".len();
        let targets = [
            para.find("same").expect("same"),
            para.find("logic").expect("logic") - 1,
            para.find("applies").expect("applies") + 2,
            para.find("exemptions").expect("exemptions"),
            0,
        ];
        for (case, to) in targets.iter().enumerate() {
            for use_frame in [false, true] {
                let mut c = doc(&format!("<title>T</title><p>{para}</p>"));
                let a = id(&c, 1);
                let source = (Pos::new(a, run_at), Pos::new(a, run_end));
                let dest = Pos::new(a, *to);
                let before_doc = c.doc.clone();
                let moved = if use_frame {
                    let frame = c.plan_move_frame(source, dest).expect("the frame");
                    c.commit_move_frame(&frame)
                } else {
                    c.move_range(source, dest)
                };
                assert!(moved.is_some(), "case {case} frame={use_frame}: refused");
                let moved_doc = c.doc.clone();
                let moved_sel = c.sel;
                assert!(c.undo(), "case {case} frame={use_frame}: undo refused");
                assert_eq!(
                    c.doc, before_doc,
                    "case {case} frame={use_frame}: undo text"
                );
                assert!(c.redo(), "case {case} frame={use_frame}: redo refused");
                assert_eq!(c.doc, moved_doc, "case {case} frame={use_frame}: redo text");
                assert_eq!(
                    c.sel, moved_sel,
                    "case {case} frame={use_frame}: redo caret"
                );
                assert!(
                    c.undo(),
                    "case {case} frame={use_frame}: second undo refused"
                );
                assert_eq!(
                    c.doc, before_doc,
                    "case {case} frame={use_frame}: second undo text"
                );
            }
        }
    }

    /// Property sweep: every accepted move, through every path (the
    /// keyboard move, the multi-block inline move and the drag's stored
    /// frame), undoes to the exact document and redoes to the exact moved
    /// one — random texts (marks, a link, emoji, a list), random sources
    /// (mid-word, over punctuation) and random drops (inside the source,
    /// at its edges, anywhere else).
    #[test]
    fn move_undo_redo_property_sweep() {
        let samples = [
            "<title>T</title><p>alpha beta gamma delta epsilon zeta</p><p>one two, three! four? five: six; seven.</p><p>last para here now</p>",
            "<title>T</title><p>bold <b>bold words</b> and <i>italic</i> plus <a href=\"https://x.test\">a link</a> end</p><p>emoji \u{1f600} works fine here too ok</p>",
            "<title>T</title><ul><li>first item here</li><li>second <b>bold</b> item</li></ul><p>after the list goes on</p>",
            "<title>T</title><p>one</p><p>two</p><p>three</p><p>four</p><p>five</p>",
        ];
        let mut rng = 0x1234_5678_9ABC_DEF0u64;
        let mut next = move || {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (rng >> 33) as usize
        };
        fn boundary(c: &Core, b: BlockId, n: &mut dyn FnMut() -> usize) -> usize {
            let text = c.text_of(b).map(|t| t.text.clone()).unwrap_or_default();
            let offs: Vec<usize> = text
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .collect();
            offs[n() % offs.len()]
        }
        let mut accepted = 0usize;
        for case in 0..4000 {
            let xml = samples[next() % samples.len()];
            let base = doc(xml);
            let units: Vec<BlockId> = base
                .units()
                .into_iter()
                .filter(|u| u.text && u.id != TITLE)
                .map(|u| u.id)
                .collect();
            if units.len() < 2 {
                continue;
            }
            let sb = units[next() % units.len()];
            let eb = units[next() % units.len()];
            let tb = units[next() % units.len()];
            let (a, b) = if units.iter().position(|u| *u == sb).unwrap()
                <= units.iter().position(|u| *u == eb).unwrap()
            {
                (sb, eb)
            } else {
                (eb, sb)
            };
            let (so, eo) = (boundary(&base, a, &mut next), boundary(&base, b, &mut next));
            let (s, e) = if a == b {
                (so.min(eo), so.max(eo))
            } else {
                (so, eo)
            };
            let source = (Pos::new(a, s), Pos::new(b, e));
            // Several paragraphs go only to a paragraph's start or end.
            let offset = if a == b {
                boundary(&base, tb, &mut next)
            } else {
                base.len_of(tb) * (next() % 2)
            };
            let dest = Pos::new(tb, offset);
            let path = next() % 3;
            let mut c = Core::new(base.doc.clone());
            let before = c.doc.clone();
            let moved = match path {
                0 => c.move_range(source, dest),
                1 => c.move_range_inline(source, dest),
                _ => match c.plan_move_frame(source, dest) {
                    Some(f) => c.commit_move_frame(&f),
                    None => None,
                },
            };
            let Some(_) = moved else { continue };
            accepted += 1;
            let moved_doc = c.doc.clone();
            let moved_sel = c.sel;
            assert!(
                c.undo(),
                "case {case} path{path} {xml:?} {source:?}->{dest:?}: undo refused"
            );
            assert_eq!(
                c.doc, before,
                "case {case} path{path} {xml:?} {source:?}->{dest:?}: UNDO MISMATCH"
            );
            assert!(c.redo(), "case {case} path{path}: redo refused");
            assert_eq!(
                c.doc, moved_doc,
                "case {case} path{path} {xml:?} {source:?}->{dest:?}: REDO MISMATCH"
            );
            assert_eq!(c.sel, moved_sel, "case {case} path{path}: redo sel");
            assert!(c.undo(), "case {case} path{path}: undo2 refused");
            assert_eq!(c.doc, before, "case {case} path{path}: UNDO2 MISMATCH");
        }
        assert!(
            accepted > 200,
            "the sweep accepted too few moves: {accepted}"
        );
    }

    /// Slice 4 step 3: a mark the run leaves closes up around its surviving
    /// bytes, and keeps them in one range.
    #[test]
    fn move_map_a_mark_the_run_leaves_closes_up() {
        let base = doc("<title>t</title><p>alpha beta gamma delta</p>");
        let a = id(&base, 1);
        let frame = base
            .plan_move_frame((Pos::new(a, 6), Pos::new(a, 10)), Pos::new(a, 16))
            .expect("a planned same-block move");
        let (_, range) = frame.map.mark_range(a, 11..22).expect("the mark maps");
        let new = frame.blocks[0].text.plain_text();
        assert_eq!(&new[range], "gamma beta delta");
    }

    fn block_with(c: &Core, words: &str) -> Block {
        let mut found = None;
        c.doc.for_each_block(|b| {
            if b.text.text == words {
                found = Some(b.clone());
            }
        });
        found.unwrap_or_else(|| panic!("no block reads {words:?}"))
    }

    /// A paragraph dragged whole is the same block where it lands: its `^id`
    /// (what links to it name) and its alignment go with it. A part of one is a
    /// new block that looks the same, and the id stays with what is left.
    #[test]
    fn a_dragged_paragraph_keeps_its_block() {
        for held in [false, true] {
            let mut c = doc(
                "<title>t</title><p align=\"center\">zz zz</p><p>aa aa</p><p align=\"center\">bb</p><p align=\"right\">cc cc</p>",
            );
            for (i, b) in c.doc.blocks.iter_mut().enumerate() {
                b.md_id = Some(format!("id{i}"));
            }
            let (z, a, bb, cc) = (
                block_with(&c, "zz zz"),
                block_with(&c, "aa aa"),
                block_with(&c, "bb"),
                block_with(&c, "cc cc"),
            );
            let source = (Pos::new(a.id, 0), Pos::new(cc.id, 2));
            let to = Pos::new(z.id, 0);
            let before = c.doc.clone();
            let moved = if held {
                let frame = c.plan_move_frame(source, to).expect("a frame");
                c.commit_move_frame(&frame)
            } else {
                c.move_range_inline(source, to)
            };
            assert!(moved.is_some(), "held {held}");
            assert_eq!(text_blocks(&c), ["aa aa", "bb", "cc", "zz zz", "cc"]);
            assert_eq!(block_with(&c, "aa aa"), a, "held {held}");
            assert_eq!(block_with(&c, "bb"), bb, "held {held}");
            let blocks = &c.doc.blocks;
            let (part, rest) = (&blocks[2], &blocks[4]);
            assert_eq!((part.align, &part.md_id), (Align::Right, &None));
            assert_eq!((rest.id, &rest.md_id), (cc.id, &cc.md_id));
            assert!(c.undo());
            assert_eq!(c.doc, before, "held {held}");
        }
    }

    /// A mark on a paragraph that travels whole stays on the same words.
    #[test]
    fn move_map_a_mark_on_a_paragraph_moved_whole_stays() {
        let c = doc("<title>t</title><p>zz zz</p><p>alpha one</p><p>beta two</p>");
        let [z, a, b] = [1, 2, 3].map(|i| id(&c, i));
        let frame = c
            .plan_move_frame((Pos::new(a, 0), Pos::new(b, 8)), Pos::new(z, 0))
            .expect("a frame");
        for block in [a, b] {
            assert_eq!(frame.map.mark_range(block, 0..4), Some((block, 0..4)));
        }
    }

    const FOLDED: &str = "<title>t</title><p>aa</p><ul><li folded=\"true\">two<ul><li>hid</li></ul></li></ul><p>cc</p><p>dd</p>";

    /// Cut, then paste, over any selection that touches a folded item: every
    /// word is there once. Paste over the same selection too (copy, then paste).
    #[test]
    fn cut_or_copy_across_a_folded_item_has_every_word_once() {
        let base = doc(FOLDED);
        let want = solid(&base);
        let ends: Vec<Pos> = ["aa", "two", "cc"]
            .iter()
            .map(|t| block_with(&base, t))
            .flat_map(|b| [0, 1, b.text.len()].map(|o| Pos::new(b.id, o)))
            .collect();
        for from in &ends {
            for till in ends.iter().filter(|t| t.block != from.block) {
                for cut in [true, false] {
                    let mut c = base.clone();
                    c.sel = Selection {
                        anchor: *from,
                        head: *till,
                    };
                    let (_, blocks) = c.copied().expect("a selection");
                    if cut {
                        c.delete_selection();
                        let dd = block_with(&c, "dd").id;
                        c.sel = Selection::caret(Pos::new(dd, 2));
                    }
                    c.paste_blocks(blocks);
                    assert_eq!(solid(&c), want, "cut {cut}: {from:?} {till:?}\n{}", xml(&c));
                }
            }
        }
    }

    /// An item the selection takes whole leaves with what it hides, and the
    /// plain text on the clipboard has it too; one it takes in part keeps it.
    #[test]
    fn a_cut_takes_what_a_fold_hides_only_with_its_whole_item() {
        for (from, till, taken) in [
            (("aa", 1), ("cc", 1), true),
            (("two", 0), ("cc", 1), true),
            (("aa", 1), ("two", 3), true),
            (("two", 1), ("cc", 1), false),
            (("aa", 1), ("two", 1), false),
        ] {
            let mut c = doc(FOLDED);
            c.sel = Selection {
                anchor: Pos::new(block_with(&c, from.0).id, from.1),
                head: Pos::new(block_with(&c, till.0).id, till.1),
            };
            let (text, _) = c.copied().expect("a selection");
            c.delete_selection();
            assert_eq!(text.contains("hid"), taken, "{from:?} {till:?}: {text:?}");
            assert_eq!(
                xml(&c).contains("hid"),
                !taken,
                "{from:?} {till:?}: {}",
                xml(&c)
            );
        }
    }

    /// Moving a folded heading without its section would hide whatever follows
    /// it where it lands.
    #[test]
    fn a_run_across_a_folded_heading_does_not_move() {
        let mut c = doc(
            "<title>t</title><p>aa</p><h2 folded=\"true\">two</h2><p>hid</p><h2>cc</h2><p>dd</p>",
        );
        let source = (
            Pos::new(block_with(&c, "two").id, 0),
            Pos::new(block_with(&c, "cc").id, 1),
        );
        let to = Pos::new(block_with(&c, "dd").id, 2);
        let before = c.doc.clone();
        assert!(c.plan_move_frame(source, to).is_none());
        assert!(c.move_range_inline(source, to).is_none());
        assert!(c.move_range(source, to).is_none());
        assert_eq!(c.doc, before);
    }

    /// A table nested under an item, after where the selection ends, stays
    /// where it is: it used to be copied too.
    #[test]
    fn a_table_after_the_selection_is_not_copied() {
        let mut c = doc(
            "<title>t</title><p>aa</p><p>bb<table><tbody><tr><td><p>cell</p></td></tr></tbody></table></p><p>dd</p>",
        );
        let want = solid(&c);
        c.sel = Selection {
            anchor: Pos::new(block_with(&c, "aa").id, 1),
            head: Pos::new(block_with(&c, "bb").id, 1),
        };
        let (_, blocks) = c.copied().expect("a selection");
        c.delete_selection();
        c.sel = Selection::caret(Pos::new(block_with(&c, "dd").id, 2));
        c.paste_blocks(blocks);
        assert_eq!(solid(&c), want, "{}", xml(&c));
    }

    /// Paragraphs dropped into a folded section used to vanish from view.
    #[test]
    fn a_drop_into_a_folded_section_opens_it() {
        {
            let offset = 3;
            for held in [false, true] {
                let mut c = doc(
                    "<title>t</title><h2 folded=\"true\">two</h2><p>hid</p><h2>cc</h2><p>ee</p><p>ff</p>",
                );
                let source = (
                    Pos::new(block_with(&c, "ee").id, 0),
                    Pos::new(block_with(&c, "ff").id, 2),
                );
                let to = Pos::new(block_with(&c, "two").id, offset);
                let moved = if held {
                    let frame = c.plan_move_frame(source, to).expect("a frame");
                    c.commit_move_frame(&frame)
                } else {
                    c.move_range_inline(source, to)
                };
                let (from, till) = moved.expect("moved");
                for at in [from, till] {
                    assert!(
                        c.units().iter().any(|u| u.id == at.block),
                        "offset {offset} held {held}: the moved words are hidden"
                    );
                }
            }
        }
    }
}
