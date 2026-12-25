//! A change that arrives in an open note (docs/spec/sync-clash-and-caret.md §4.2): the note as it
//! is to stand, with the live ids on the blocks that are the same ones, and where each position in
//! the note as it was goes.
//!
//! The document that arrived is taken whole, so what the editor holds afterwards is what arrived
//! whatever this module makes of the difference. Working the difference out only decides ids and
//! positions. Blocks are paired first (equal ones in order, then equal ones that moved), and the
//! words of the rest are compared, so a place follows its words through an edit, a paragraph split
//! in two or two joined.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use similar::{Algorithm, DiffOp, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::{Block, BlockId, BlockKind, Document, RichText, Table};

use super::core::{Pos, TITLE};

/// Which neighbour a position stays with when words arrive exactly there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The words before it: a caret, and the end of a selection.
    Left,
    /// The words after it: the start of a selection.
    Right,
}

/// One change from a live note to another reading of it, worked out once and given to every
/// window that shows the note ([`Core::arrive`](super::core::Core::arrive)).
///
/// ```
/// use delu_doc::editor::arrive::{Arrival, Side};
/// use delu_doc::editor::core::Pos;
/// use delu_doc::markdown::parse_file;
///
/// let live = parse_file("Sat on the mat.\n", "Cat", None);
/// let id = live.blocks[0].id;
/// let new = parse_file("The cat.\n\nIt sat on the mat.\n", "Cat", None);
/// let arrival = Arrival::between(&live, new);
/// let to = arrival.map(Pos::new(id, "Sat ".len()), Side::Left);
/// assert_eq!((to.block, to.offset), (id, "It sat ".len()));
/// ```
#[derive(Clone, Debug)]
pub struct Arrival {
    doc: Document,
    /// The blocks that are not as they were: changed or gone.
    moved: HashMap<BlockId, Moved>,
    owes_save: bool,
}

/// Where the positions of one changed block go.
#[derive(Clone, Debug)]
struct Moved {
    /// The stretches of its words that are still there, in order.
    spans: Vec<Span>,
    /// Where a caret before all of them goes.
    front: Option<Pos>,
    /// With none of its words left: where a position inside it goes, and one at its end.
    ends: (Pos, Pos),
    len: usize,
}

#[derive(Clone, Debug)]
struct Span {
    from: Range<usize>,
    to: Pos,
    /// The words are in a block that has no offsets (a clash): every position goes to `to`.
    flat: bool,
}

impl Span {
    fn at(&self, offset: usize) -> Pos {
        let past = if self.flat {
            0
        } else {
            offset - self.from.start
        };
        Pos::new(self.to.block, self.to.offset + past)
    }
}

impl Arrival {
    /// The change from `live` to `new`. What the file does not keep (which blocks are folded,
    /// the empty lines at the end) stays as `live` has it.
    pub fn between(live: &Document, mut new: Document) -> Arrival {
        let mut old = leaves(live);
        // Empty lines at the end are not in the file, so no reading of it has them. They are the
        // writer's (Enter, and then a change from elsewhere): they are not compared, and stay
        // after the line they followed.
        let (ours, theirs) = (empty_end(&live.blocks), empty_end(&new.blocks));
        let kept_end = (ours > theirs && ours < live.blocks.len()).then(|| {
            let (body, end) = live.blocks.split_at(live.blocks.len() - ours);
            old.truncate(old.len() - end.iter().map(leaf_count).sum::<usize>());
            new.blocks.truncate(new.blocks.len() - theirs);
            (body, end)
        });
        let pairing = Pairing::of(&old, &leaves(&new));
        let moved = {
            let next = leaves(&new);
            pairing.moved(&old, &next)
        };
        let keep: Vec<Option<(BlockId, bool)>> = pairing
            .new_old
            .iter()
            .map(|i| i.and_then(|i| old[i].block.map(|b| (b.id, b.folded))))
            .collect();
        // The title is the first leaf and has no block.
        let mut at = 1;
        give_ids(&mut new.blocks, &keep, &mut at);
        let mut owes_save = false;
        if let Some((body, end)) = kept_end {
            // The top-level block that now holds the line they followed.
            let followed = body.last().and_then(|line| {
                let ids = new.blocks.iter();
                ids.enumerate()
                    .find(|(_, b)| b.id == line.id)
                    .map(|(i, _)| i + 1)
            });
            let at = followed.unwrap_or(new.blocks.len());
            owes_save = at < new.blocks.len();
            new.blocks.splice(at..at, end.iter().cloned());
        }
        Arrival {
            doc: new,
            moved,
            owes_save,
        }
    }

    /// Whether the note as it is to stand holds more than was read, and more than the file keeps
    /// by leaving it alone: empty lines of the writer's that now have words after them. They are to
    /// be saved, or the next reading takes them for removed.
    pub fn owes_save(&self) -> bool {
        self.owes_save
    }

    /// The note as it is to stand.
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Where `pos`, a position in the note as it was, is now.
    pub fn map(&self, pos: Pos, side: Side) -> Pos {
        let Some(m) = self.moved.get(&pos.block) else {
            return pos;
        };
        let o = pos.offset;
        let found = match side {
            Side::Left => m
                .spans
                .iter()
                .find(|s| s.from.start < o && o <= s.from.end)
                .map(|s| s.at(o))
                .or_else(|| {
                    // The words round it are gone: where they were, after those that stayed.
                    let before = m.spans.iter().rev().find(|s| s.from.end <= o);
                    before.map(|s| s.at(s.from.end))
                })
                .or(m.front),
            Side::Right => m
                .spans
                .iter()
                .find(|s| s.from.start <= o && o < s.from.end)
                .map(|s| s.at(o))
                .or_else(|| {
                    let after = m.spans.iter().find(|s| s.from.start >= o);
                    after.map(|s| s.at(s.from.start))
                })
                .or_else(|| m.spans.last().map(|s| s.at(s.from.end))),
        };
        found.unwrap_or(if o < m.len { m.ends.0 } else { m.ends.1 })
    }

    /// Where the words of `range` in `block` are now, when they are still together.
    pub fn map_range(
        &self,
        block: BlockId,
        range: Range<usize>,
    ) -> Option<(BlockId, Range<usize>)> {
        let start = self.map(Pos::new(block, range.start), Side::Right);
        let end = self.map(Pos::new(block, range.end), Side::Left);
        (start.block == end.block && start.offset <= end.offset)
            .then_some((start.block, start.offset..end.offset))
    }

    /// Whether `block` (or [`TITLE`]) is not as it was: its words or its kind changed, or it is
    /// gone.
    pub fn touches(&self, block: BlockId) -> bool {
        self.moved.contains_key(&block)
    }
}

/// Gives the blocks of `new`, another reading of `live`, the ids of those they are.
pub(super) fn keep_ids(live: &Document, new: &mut Document) {
    let old = leaves(live);
    let pairing = Pairing::of(&old, &leaves(new));
    let keep: Vec<Option<(BlockId, bool)>> = pairing
        .new_old
        .iter()
        .map(|i| i.and_then(|i| old[i].block.map(|b| (b.id, b.folded))))
        .collect();
    // A block with no partner gets an id no other holds: `new` may be a copy of an older note.
    for b in &mut new.blocks {
        *b = b.fresh_ids();
    }
    let mut at = 1;
    give_ids(&mut new.blocks, &keep, &mut at);
}

/// Which of the texts `old` is which of `new`: at least half the words of the shorter shared.
pub(super) fn alike_words(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let mut best = Vec::new();
    for (i, a) in old.iter().enumerate() {
        let words: HashSet<&str> = a.unicode_words().collect();
        for (j, b) in new.iter().enumerate() {
            let shared = b.unicode_words().filter(|w| words.contains(w)).count();
            let short = words.len().min(b.unicode_words().count());
            if shared > 0 && shared * 2 >= short {
                best.push((shared, i, j));
            }
        }
    }
    best.sort_unstable_by_key(|&(shared, i, j)| (std::cmp::Reverse(shared), i, j));
    let mut taken = (HashSet::default(), HashSet::default());
    best.into_iter()
        .filter_map(|(_, i, j)| {
            let free = !taken.0.contains(&i) && !taken.1.contains(&j);
            free.then(|| {
                taken.0.insert(i);
                taken.1.insert(j);
                (i, j)
            })
        })
        .collect()
}

/// Where a place in `old`, a text on its own (a picture's caption being typed), is in `new`: the
/// same way a place in a paragraph goes with its words.
///
/// ```
/// use delu_doc::editor::arrive::{Side, map_in_text};
///
/// let at = map_in_text("a dog", "a small dog", "a ".len(), Side::Right);
/// assert_eq!(at, "a small ".len());
/// ```
pub fn map_in_text(old: &str, new: &str, offset: usize, side: Side) -> usize {
    let note = |text: &str| Document {
        blocks: vec![Block::new(BlockKind::Text, RichText::plain(text))],
        ..Document::default()
    };
    let live = note(old);
    let id = live.blocks[0].id;
    let to = Arrival::between(&live, note(new)).map(Pos::new(id, offset), side);
    if to.block == id {
        to.offset
    } else {
        offset.min(new.len())
    }
}

/// An empty paragraph with nothing in or under it: at the end of a note, the file does not keep
/// it ([`write_file_with`](crate::markdown::write_file_with)).
fn empty_line(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Text) && b.text.text.is_empty() && b.children.iter().all(empty_line)
}

/// How many empty lines `blocks` ends with.
fn empty_end(blocks: &[Block]) -> usize {
    blocks.iter().rev().take_while(|b| empty_line(b)).count()
}

/// A block, or the title, as the comparison sees it.
struct Leaf<'a> {
    id: BlockId,
    /// `None`: the title.
    block: Option<&'a Block>,
    /// What it says. A clash has no offsets of its own, but its words are compared, so a
    /// paragraph that becomes one is found in it.
    words: Cow<'a, str>,
    /// Whether a position in it has no offset (a picture, a divider, a clash).
    atomic: bool,
}

/// The title, then every block in reading order, containers and table cells included.
fn leaves(doc: &Document) -> Vec<Leaf<'_>> {
    fn walk<'a>(blocks: &'a [Block], out: &mut Vec<Leaf<'a>>) {
        for b in blocks {
            let atomic = !b.kind.has_text();
            let words = match &b.kind {
                BlockKind::Clash(c) => {
                    let kept: Vec<String> = c.blocks().into_iter().map(|b| b.text.text).collect();
                    Cow::Owned(kept.join("\n"))
                }
                _ if atomic => Cow::Borrowed(""),
                _ => Cow::Borrowed(b.text.text.as_str()),
            };
            out.push(Leaf {
                id: b.id,
                block: Some(b),
                words,
                atomic,
            });
            walk(&b.children, out);
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    walk(&cell.blocks, out);
                }
            }
        }
    }
    let mut out = vec![Leaf {
        id: TITLE,
        block: None,
        words: Cow::Borrowed(doc.title.text.as_str()),
        atomic: false,
    }];
    walk(&doc.blocks, &mut out);
    out
}

/// How many leaves `b` is in [`leaves`].
fn leaf_count(b: &Block) -> usize {
    let cells = match &b.kind {
        BlockKind::Table(t) => t
            .rows
            .iter()
            .flatten()
            .flat_map(|c| &c.blocks)
            .map(leaf_count)
            .sum(),
        _ => 0,
    };
    1 + b.children.iter().map(leaf_count).sum::<usize>() + cells
}

/// Gives the blocks of `blocks`, walked as [`leaves`] walks them, the ids they had.
fn give_ids(blocks: &mut [Block], keep: &[Option<(BlockId, bool)>], at: &mut usize) {
    for b in blocks {
        if let Some(&Some((id, folded))) = keep.get(*at) {
            b.id = id;
            b.folded = folded;
        }
        *at += 1;
        give_ids(&mut b.children, keep, at);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                give_ids(&mut cell.blocks, keep, at);
            }
        }
    }
}

/// A block's own content: not its id, its fold or the blocks inside it.
struct Own<'a>(&'a Block);

impl PartialEq for Own<'_> {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0, other.0);
        a.text == b.text
            && a.align == b.align
            && a.bg == b.bg
            && a.md_id == b.md_id
            && match (&a.kind, &b.kind) {
                (BlockKind::Table(a), BlockKind::Table(b)) => same_shape(a, b),
                (a, b) => a == b,
            }
    }
}

impl Eq for Own<'_> {}

impl Hash for Own<'_> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        std::mem::discriminant(&self.0.kind).hash(h);
        self.0.text.text.hash(h);
    }
}

/// Whether two tables differ only in what their cells hold.
fn same_shape(a: &Table, b: &Table) -> bool {
    a.col_widths == b.col_widths
        && a.header_rows == b.header_rows
        && a.header_col == b.header_col
        && a.caption == b.caption
        && a.rows.len() == b.rows.len()
        && a.rows.iter().zip(&b.rows).all(|(a, b)| {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    (&a.bg, &a.valign, a.colspan, a.rowspan)
                        == (&b.bg, &b.valign, b.colspan, b.rowspan)
                })
        })
}

/// A stretch of words found in both notes.
#[derive(Clone, Debug)]
struct Piece {
    old: usize,
    from: Range<usize>,
    new: usize,
    at: usize,
}

/// Which leaf of one note is which of the other.
struct Pairing {
    old_new: Vec<Option<usize>>,
    new_old: Vec<Option<usize>>,
    /// The leaves that are word for word as they were.
    same: Vec<bool>,
    /// The words the changed leaves still share.
    pieces: Vec<Piece>,
}

/// The most pairs of unmatched blocks compared to find one that moved and changed.
const MOVED_AND_CHANGED: usize = 4096;

impl Pairing {
    fn of<'a>(old: &[Leaf<'a>], new: &[Leaf<'a>]) -> Pairing {
        let mut p = Pairing {
            old_new: vec![None; old.len()],
            new_old: vec![None; new.len()],
            same: vec![false; old.len()],
            pieces: Vec::new(),
        };
        // The titles are each other's.
        if old[0].words == new[0].words {
            p.pair_same(0, 0);
        } else {
            p.pair(0, 0);
            p.compare(old, new, &[0], &[0]);
        }

        // Each block's content as a number, equal for equal content.
        let mut seen: HashMap<Own<'_>, usize> = HashMap::default();
        let mut number = |b| {
            let next = seen.len();
            *seen.entry(Own(b)).or_insert(next)
        };
        let a: Vec<usize> = old
            .iter()
            .filter_map(|l| l.block)
            .map(&mut number)
            .collect();
        let b: Vec<usize> = new
            .iter()
            .filter_map(|l| l.block)
            .map(&mut number)
            .collect();
        let ops = equal_runs(&a, &b, seen.len());
        for op in &ops {
            if let DiffOp::Equal {
                old_index,
                new_index,
                len,
            } = *op
            {
                for k in 0..len {
                    p.pair_same(old_index + k + 1, new_index + k + 1);
                }
            }
        }

        // Equal blocks that changed places. Empty lines are all alike, so they do not move.
        let mut spare: HashMap<usize, VecDeque<usize>> = HashMap::default();
        for j in 1..new.len() {
            if p.new_old[j].is_none() && !new[j].words.trim().is_empty() {
                spare.entry(b[j - 1]).or_default().push_back(j);
            }
        }
        for i in 1..old.len() {
            if p.old_new[i].is_none()
                && let Some(j) = spare.get_mut(&a[i - 1]).and_then(VecDeque::pop_front)
            {
                p.pair_same(i, j);
            }
        }

        // What is left of each stretch between equal blocks is compared word by word.
        for (dels, inses) in gaps(a.len(), b.len(), &ops) {
            let olds: Vec<usize> = dels
                .map(|k| k + 1)
                .filter(|&i| p.old_new[i].is_none())
                .collect();
            let news: Vec<usize> = inses
                .map(|k| k + 1)
                .filter(|&j| p.new_old[j].is_none())
                .collect();
            p.compare(old, new, &olds, &news);
        }
        p.moved_and_changed(old, new);
        p
    }

    fn pair(&mut self, old: usize, new: usize) {
        self.old_new[old] = Some(new);
        self.new_old[new] = Some(old);
    }

    fn pair_same(&mut self, old: usize, new: usize) {
        self.pair(old, new);
        self.same[old] = true;
    }

    /// Pairs `olds` with `news` by the words they share, and keeps where those words went.
    fn compare(&mut self, old: &[Leaf<'_>], new: &[Leaf<'_>], olds: &[usize], news: &[usize]) {
        if olds.is_empty() || news.is_empty() {
            return;
        }
        // Comparing word by word costs the square of what differs, so a large stretch (a note
        // another program rewrote) is compared a pair of blocks at a time.
        let large = bytes(old, olds).max(bytes(new, news)) > MOST_AT_ONCE;
        let pieces = if large && olds.len().max(news.len()) > 1 {
            alike(old, new, olds, news)
                .into_iter()
                .flat_map(|(i, j)| shared_words(old, new, &[i], &[j]))
                .collect()
        } else {
            shared_words(old, new, olds, news)
        };
        let mut shared: HashMap<(usize, usize), usize> = HashMap::default();
        for piece in &pieces {
            let words = old[piece.old]
                .words
                .get(piece.from.clone())
                .unwrap_or_default();
            *shared.entry((piece.old, piece.new)).or_default() +=
                words.chars().filter(|c| !c.is_whitespace()).count();
        }
        let mut best: Vec<((usize, usize), usize)> =
            shared.into_iter().filter(|(_, n)| *n > 0).collect();
        best.sort_unstable_by_key(|&(pair, n)| (std::cmp::Reverse(n), pair));
        for ((i, j), _) in best {
            if self.old_new[i].is_none() && self.new_old[j].is_none() {
                self.pair(i, j);
            }
        }
        // As many blocks left on each side, sharing no word: written over where they stand.
        let with_words: (HashSet<usize>, HashSet<usize>) =
            pieces.iter().map(|p| (p.old, p.new)).unzip();
        for atomic in [false, true] {
            let left: Vec<usize> = olds
                .iter()
                .copied()
                .filter(|&i| {
                    old[i].atomic == atomic
                        && self.old_new[i].is_none()
                        && !with_words.0.contains(&i)
                })
                .collect();
            let right: Vec<usize> = news
                .iter()
                .copied()
                .filter(|&j| {
                    new[j].atomic == atomic
                        && self.new_old[j].is_none()
                        && !with_words.1.contains(&j)
                })
                .collect();
            if left.len() == right.len() {
                for (i, j) in left.into_iter().zip(right) {
                    self.pair(i, j);
                }
            }
        }
        self.pieces.extend(pieces);
    }

    /// A block that moved and changed at once is in no stretch with what it became: the ones
    /// still unmatched are paired where most of the words are the same.
    fn moved_and_changed(&mut self, old: &[Leaf<'_>], new: &[Leaf<'_>]) {
        let with_words: (HashSet<usize>, HashSet<usize>) =
            self.pieces.iter().map(|p| (p.old, p.new)).unzip();
        let olds: Vec<usize> = (1..old.len())
            .filter(|&i| self.old_new[i].is_none() && !with_words.0.contains(&i))
            .collect();
        let news: Vec<usize> = (1..new.len())
            .filter(|&j| self.new_old[j].is_none() && !with_words.1.contains(&j))
            .collect();
        if olds.len().saturating_mul(news.len()) > MOVED_AND_CHANGED {
            return;
        }
        for i in olds {
            let mine: Vec<&str> = old[i].words.unicode_words().collect();
            if mine.len() < 3 {
                continue;
            }
            let found = news.iter().copied().find(|&j| {
                if self.new_old[j].is_some() {
                    return false;
                }
                let theirs: Vec<&str> = new[j].words.unicode_words().collect();
                let both = mine.iter().filter(|w| theirs.contains(w)).count();
                both * 3 >= mine.len().max(theirs.len()) * 2
            });
            if let Some(j) = found {
                self.compare(old, new, &[i], &[j]);
            }
        }
    }

    /// Where the positions of every block that is not as it was go.
    fn moved(&self, old: &[Leaf<'_>], new: &[Leaf<'_>]) -> HashMap<BlockId, Moved> {
        // The id a new leaf will have.
        let id = |j: usize| self.new_old[j].map_or(new[j].id, |i| old[i].id);
        let place = |j: usize, at: usize| Pos::new(id(j), if new[j].atomic { 0 } else { at });
        let end = |j: usize| place(j, new[j].words.len());

        let mut pieces: Vec<Vec<&Piece>> = vec![Vec::new(); old.len()];
        // How far into each new block the first words that were there before begin.
        let mut first_kept: Vec<usize> = vec![usize::MAX; new.len()];
        for p in &self.pieces {
            pieces[p.old].push(p);
            first_kept[p.new] = first_kept[p.new].min(p.at);
        }
        // For each old leaf, the end of the text paragraph before it that is still there.
        let mut before = Vec::with_capacity(old.len());
        let mut last: Option<Pos> = None;
        for i in 0..old.len() {
            before.push(last);
            if i == 0 || old[i].atomic {
                continue;
            }
            let here = pieces[i]
                .last()
                .map(|p| place(p.new, p.at + p.from.len()))
                .or_else(|| self.old_new[i].map(end));
            last = here.or(last);
        }
        // With none before: the start of the next one that is.
        let mut after: Option<Pos> = (1..new.len())
            .find(|&j| !new[j].atomic)
            .map(|j| place(j, 0));
        let mut moved = HashMap::default();
        for i in (0..old.len()).rev() {
            if self.same[i] {
                if !old[i].atomic && i > 0 {
                    after = self.old_new[i].map(|j| place(j, 0));
                }
                continue;
            }
            let pair = self.old_new[i];
            let mut spans: Vec<Span> = pieces[i]
                .iter()
                .map(|p| Span {
                    from: p.from.clone(),
                    to: place(p.new, p.at),
                    flat: new[p.new].atomic,
                })
                .collect();
            let gone = before[i]
                .or(after)
                .unwrap_or_else(|| Pos::new(TITLE, new[0].words.len()));
            let ends = match pair {
                Some(j) => (place(j, 0), end(j)),
                None => (gone, gone),
            };
            let entry = if old[i].atomic {
                // A clash settled elsewhere: after the words that were kept.
                let kept = pieces[i]
                    .last()
                    .map(|p| place(p.new, p.at + p.from.len()))
                    .unwrap_or(ends.0);
                spans.clear();
                Moved {
                    spans,
                    front: None,
                    ends: (kept, kept),
                    len: 0,
                }
            } else {
                let front = pieces[i].first().map(|p| {
                    let words_before = first_kept[p.new] < p.at;
                    place(p.new, if words_before { p.at } else { 0 })
                });
                Moved {
                    spans,
                    front,
                    ends,
                    len: old[i].words.len(),
                }
            };
            if !old[i].atomic && i > 0 {
                after = entry
                    .spans
                    .first()
                    .map(|s| s.to)
                    .or(pair.map(|j| place(j, 0)))
                    .or(after);
            }
            moved.insert(old[i].id, entry);
        }
        moved
    }
}

/// The most text compared word by word in one go, in bytes (about 1,500 words).
const MOST_AT_ONCE: usize = 8 << 10;

fn bytes(leaves: &[Leaf<'_>], which: &[usize]) -> usize {
    which.iter().map(|&i| leaves[i].words.len()).sum()
}

/// Which of the blocks `olds` is which of `news`, by the words that few blocks have.
fn alike(
    old: &[Leaf<'_>],
    new: &[Leaf<'_>],
    olds: &[usize],
    news: &[usize],
) -> Vec<(usize, usize)> {
    /// A word in more blocks than this says nothing about which block is which.
    const RARE: usize = 4;
    let mut holds: HashMap<&str, Vec<usize>> = HashMap::default();
    for &j in news {
        for word in new[j].words.unicode_words() {
            let blocks = holds.entry(word).or_default();
            if blocks.len() <= RARE && blocks.last() != Some(&j) {
                blocks.push(j);
            }
        }
    }
    let mut shared: HashMap<(usize, usize), usize> = HashMap::default();
    for &i in olds {
        for word in old[i].words.unicode_words() {
            for &j in holds
                .get(word)
                .filter(|b| b.len() <= RARE)
                .into_iter()
                .flatten()
            {
                *shared.entry((i, j)).or_default() += word.len();
            }
        }
    }
    let mut best: Vec<((usize, usize), usize)> = shared.into_iter().collect();
    best.sort_unstable_by_key(|&(pair, n)| (std::cmp::Reverse(n), pair));
    let mut taken = (HashSet::default(), HashSet::default());
    best.into_iter()
        .filter_map(|((i, j), _)| {
            let free = !taken.0.contains(&i) && !taken.1.contains(&j);
            free.then(|| {
                taken.0.insert(i);
                taken.1.insert(j);
                (i, j)
            })
        })
        .collect()
}

/// The words the blocks `olds` share with the blocks `news`, in order. Blocks too long for
/// that (one of thousands of words) are compared sentence by sentence.
fn shared_words(old: &[Leaf<'_>], new: &[Leaf<'_>], olds: &[usize], news: &[usize]) -> Vec<Piece> {
    /// Between two blocks: a word of its own, so a split or a join is a change of it.
    const BREAK: &str = "\0";
    fn tokens<'a>(
        leaves: &'a [Leaf<'_>],
        which: &[usize],
        fine: bool,
    ) -> (Vec<&'a str>, Vec<(usize, usize)>) {
        let mut words = Vec::new();
        let mut at = Vec::new();
        let mut push = |i: usize, (offset, word): (usize, &'a str)| {
            words.push(word);
            at.push((i, offset));
        };
        for &i in which {
            let text: &str = &leaves[i].words;
            if fine {
                text.split_word_bound_indices().for_each(|w| push(i, w));
            } else {
                text.split_sentence_bound_indices().for_each(|w| push(i, w));
            }
            push(i, (text.len(), BREAK));
        }
        (words, at)
    }
    let fine = bytes(old, olds).max(bytes(new, news)) <= MOST_AT_ONCE;
    let (a, a_at) = tokens(old, olds, fine);
    let (b, b_at) = tokens(new, news, fine);
    let changes = cleaned(&a, &b, &capture_diff_slices(Algorithm::Patience, &a, &b));

    let mut pieces: Vec<Piece> = Vec::new();
    let mut push = |i: usize, j: usize, skip: (usize, usize), len: usize| {
        let ((old, from), (new, at)) = (a_at[i], b_at[j]);
        let (from, at) = (from + skip.0, at + skip.1);
        if len == 0 {
            return;
        }
        match pieces.last_mut() {
            Some(p)
                if p.old == old
                    && p.new == new
                    && p.from.end == from
                    && p.at + p.from.len() == at =>
            {
                p.from.end += len;
            }
            _ => pieces.push(Piece {
                old,
                from: from..from + len,
                new,
                at,
            }),
        }
    };
    let (mut i, mut j) = (0, 0);
    for (dels, inses) in changes
        .into_iter()
        .chain([(a.len()..a.len(), b.len()..b.len())])
    {
        for k in 0..dels.start.saturating_sub(i) {
            if a[i + k] != BREAK {
                push(i + k, j + k, (0, 0), a[i + k].len());
            }
        }
        // A word that grew or lost its end ("cat", "cats") keeps the letters it still has.
        if !dels.is_empty() && !inses.is_empty() {
            let (x, y) = (a[dels.start], b[inses.start]);
            if x != BREAK && y != BREAK {
                push(dels.start, inses.start, (0, 0), common_start(x, y));
            }
            let (x, y) = (a[dels.end - 1], b[inses.end - 1]);
            let same_word = dels.len() == 1 && inses.len() == 1;
            if x != BREAK && y != BREAK {
                let taken = if same_word { common_start(x, y) } else { 0 };
                let n = common_end(&x[taken..], &y[taken..]);
                push(dels.end - 1, inses.end - 1, (x.len() - n, y.len() - n), n);
            }
        }
        (i, j) = (dels.end, inses.end);
    }
    pieces
}

fn common_start(a: &str, b: &str) -> usize {
    a.graphemes(true)
        .zip(b.graphemes(true))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum()
}

fn common_end(a: &str, b: &str) -> usize {
    a.graphemes(true)
        .rev()
        .zip(b.graphemes(true).rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum()
}

/// The items of `a` and `b` (numbers below `kinds`) that are the same, in order. An item with no
/// equal on the other side is left out of the comparison first, as GNU diff does: a comparison
/// costs the square of what differs, which is the whole note when another program rewrote it.
fn equal_runs(a: &[usize], b: &[usize], kinds: usize) -> Vec<DiffOp> {
    let mut sides = vec![0u8; kinds];
    a.iter().for_each(|&n| sides[n] |= 1);
    b.iter().for_each(|&n| sides[n] |= 2);
    let common = |v: &[usize]| -> (Vec<usize>, Vec<usize>) {
        v.iter()
            .copied()
            .enumerate()
            .filter(|&(_, n)| sides[n] == 3)
            .unzip()
    };
    let ((a_at, a), (b_at, b)) = (common(a), common(b));
    let mut out = Vec::new();
    for op in capture_diff_slices(Algorithm::Patience, &a, &b) {
        if let DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        {
            out.extend((0..len).map(|k| DiffOp::Equal {
                old_index: a_at[old_index + k],
                new_index: b_at[new_index + k],
                len: 1,
            }));
        }
    }
    out
}

/// What differs between two lists, as (old, new) ranges: what lies between the runs `ops` calls
/// equal. Only those runs are read, which is all `similar`'s Patience ranges can be trusted for.
fn gaps(
    old: usize,
    new: usize,
    ops: &[DiffOp],
) -> impl Iterator<Item = (Range<usize>, Range<usize>)> + '_ {
    let equal = ops.iter().filter_map(|op| match *op {
        DiffOp::Equal {
            old_index,
            new_index,
            len,
        } => Some((old_index, new_index, len)),
        _ => None,
    });
    let mut at = (0, 0);
    equal.chain([(old, new, 0)]).filter_map(move |(i, j, len)| {
        let gap = (at.0..i.max(at.0), at.1..j.max(at.1));
        at = (i + len, j + len);
        (!gap.0.is_empty() || !gap.1.is_empty()).then_some(gap)
    })
}

/// The changes of `ops` as (old words, new words). A lone word both happen to have between two
/// rewrites ("the") is taken into them, so a place is not carried off to another sentence by it
/// (diff-match-patch's semantic cleanup). Between words that were only added or only removed,
/// what was kept is certainly the writer's and stays.
fn cleaned(a: &[&str], b: &[&str], ops: &[DiffOp]) -> Vec<(Range<usize>, Range<usize>)> {
    let size = |words: &[&str]| words.iter().map(|w| w.len()).sum::<usize>();
    let rewrite = |(x, y): &(Range<usize>, Range<usize>)| {
        (!x.is_empty() && !y.is_empty()).then(|| size(&a[x.clone()]).max(size(&b[y.clone()])))
    };
    let mut out: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for mut next in gaps(a.len(), b.len(), ops) {
        while let Some(last) = out.last() {
            let kept = &a[last.0.end..next.0.start];
            let words = kept
                .iter()
                .filter(|w| w.chars().any(char::is_alphanumeric))
                .count();
            let (Some(before), Some(after)) = (rewrite(last), rewrite(&next)) else {
                break;
            };
            if words > 1 || size(kept) > before || size(kept) > after {
                break;
            }
            next = (last.0.start..next.0.end, last.1.start..next.1.end);
            out.pop();
        }
        out.push(next);
    }
    out
}
