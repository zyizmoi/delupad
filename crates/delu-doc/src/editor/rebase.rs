//! An undo step carried across a change that arrived (docs/spec/sync-clash-and-caret.md §4.3).
//!
//! A step is the note one edit back. It is rewritten by a three-way merge with the note one edit
//! forward as the base: what arrived goes into the step, what the edit changed stays, and where
//! both touch the same words the arrived ones win. The next step back is then merged the same way
//! against this one, so a merge only ever spans one edit, and Undo takes back that edit and
//! nothing else.
//!
//! Blocks are matched by id, as one list in reading order with each block's depth, so nesting is
//! one more thing a block has. Only the stretches between blocks that all three agree on are
//! compared word by word, so a step costs what the change touched.

use std::ops::Range;

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use similar::{Algorithm, DiffOp, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::{Block, BlockId, BlockKind, Document, Marks, RichText, Table};

use super::arrive::alike_words;
use super::words::is_cj_writing;

/// A block without the blocks inside it, and how deep it sits.
#[derive(Clone, Debug)]
struct Item {
    depth: usize,
    block: Block,
}

impl Item {
    /// The title, merged as a block of its own.
    fn title(text: RichText) -> Item {
        Item {
            depth: 0,
            block: Block {
                id: super::core::TITLE,
                ..Block::new(BlockKind::Text, text)
            },
        }
    }

    /// Whether the two read the same. Not the id, and not the fold, which is outside Undo.
    fn same(&self, other: &Item) -> bool {
        let (a, b) = (&self.block, &other.block);
        self.depth == other.depth
            && a.text == b.text
            && a.align == b.align
            && a.bg == b.bg
            && a.md_id == b.md_id
            && a.kind == b.kind
    }
}

fn flatten(blocks: Vec<Block>, depth: usize, out: &mut Vec<Item>) {
    for mut block in blocks {
        let children = std::mem::take(&mut block.children);
        out.push(Item { depth, block });
        flatten(children, depth + 1, out);
    }
}

fn flat(blocks: &[Block]) -> Vec<Item> {
    let mut out = Vec::new();
    flatten(blocks.to_vec(), 0, &mut out);
    out
}

/// The tree `items` came from. A block whose parent is gone moves up to where there is one.
fn nest(items: Vec<Item>) -> Vec<Block> {
    fn close(open: &mut Vec<Block>, out: &mut Vec<Block>, depth: usize) {
        while open.len() > depth {
            let Some(block) = open.pop() else { break };
            match open.last_mut() {
                Some(parent) => parent.children.push(block),
                None => out.push(block),
            }
        }
    }
    let (mut out, mut open) = (Vec::new(), Vec::new());
    for Item { depth, block } in items {
        let under = open
            .iter()
            .rposition(|b: &Block| b.kind.nests())
            .map_or(0, |i| i + 1);
        close(&mut open, &mut out, depth.min(under));
        open.push(block);
    }
    close(&mut open, &mut out, 0);
    out
}

/// Where each block is in its list.
type Places = HashMap<BlockId, usize>;

fn places(items: &[Item]) -> Places {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| (item.block.id, i))
        .collect()
}

/// A change ready to be put into one step: `old` is the note one edit forward from the step, and
/// `new` is that note with the change in it.
pub(super) struct Rebase {
    old: Vec<Item>,
    new: Vec<Item>,
    old_at: Places,
    new_at: Places,
    /// The blocks the arrival moved.
    moved: HashSet<BlockId>,
    /// The blocks that words crossed between, and those between them.
    crossed: HashSet<BlockId>,
    /// The places in `new` of the blocks the arrival added with words the live note had not.
    fresh: Vec<usize>,
    old_title: RichText,
    new_title: RichText,
    old_cover: Option<crate::model::Cover>,
    new_cover: Option<crate::model::Cover>,
}

impl Rebase {
    pub(super) fn new(old: &Document, new: &Document) -> Rebase {
        let (old_title, new_title) = (old.title.clone(), new.title.clone());
        let (old_cover, new_cover) = (old.cover.clone(), new.cover.clone());
        let (old, new) = (flat(&old.blocks), flat(&new.blocks));
        let (old_at, new_at) = (places(&old), places(&new));
        // A block that shares no word with the one whose id it has only took that id: it is not
        // that block, moved.
        let same_block = |item: &&Item| {
            old_at.get(&item.block.id).is_some_and(|&i| {
                let (a, b) = (&old[i].block.text.text, &item.block.text.text);
                a == b || !alike_words(&[a], &[b]).is_empty()
            })
        };
        let crossed = crossed(&old, &old_at, &new, &new_at);
        let mut moved = out_of_order(new.iter().filter(same_block), &old_at, &crossed);
        moved.retain(|id| !crossed.contains(id));
        let fresh = fresh(&old, &old_at, &new);
        Rebase {
            crossed,
            fresh,
            old,
            new,
            old_at,
            new_at,
            moved,
            old_title,
            new_title,
            old_cover,
            new_cover,
        }
    }

    /// Puts the arrival into `doc`, a step's note.
    pub(super) fn step(&self, doc: &mut Document) {
        if self.old_title != self.new_title {
            let one = |text: &RichText| [Item::title(text.clone())];
            let merged = words(
                &one(&self.old_title),
                &one(&self.new_title),
                &one(&doc.title),
            );
            if let Some(title) = merged.into_iter().next() {
                doc.title = title.block.text;
            }
        }
        if self.old_cover != self.new_cover && doc.cover == self.old_cover {
            doc.cover.clone_from(&self.new_cover);
        }
        let mut step = Vec::with_capacity(self.old.len());
        flatten(std::mem::take(&mut doc.blocks), 0, &mut step);
        let mut step = self.blocks(step);
        self.one_of_each(&mut step);
        doc.blocks = nest(step);
    }

    /// A block the arrival split or joined can leave two of the step's under one id. The one
    /// that reads most like the note's keeps it.
    fn one_of_each(&self, step: &mut [Item]) {
        let mut seen: HashMap<BlockId, usize> = HashMap::default();
        seen.reserve(step.len());
        for i in 0..step.len() {
            let id = step[i].block.id;
            let Some(first) = seen.insert(id, i) else {
                continue;
            };
            let like = |item: &Item| {
                let Some(&j) = self.new_at.get(&id) else {
                    return 0;
                };
                let had: HashSet<&str> = self.new[j].block.text.text.unicode_words().collect();
                item.block
                    .text
                    .text
                    .unicode_words()
                    .filter(|w| had.contains(w))
                    .count()
            };
            let (keeps, other) = if like(&step[i]) > like(&step[first]) {
                (i, first)
            } else {
                (first, i)
            };
            step[other].block.id = BlockId::new();
            seen.insert(id, keeps);
        }
    }

    /// `step` with what changed between the two notes.
    fn blocks(&self, mut step: Vec<Item>) -> Vec<Item> {
        if self.old.len() == self.new.len()
            && self
                .old
                .iter()
                .zip(&self.new)
                .all(|(a, b)| a.block.id == b.block.id && a.same(b))
        {
            return step;
        }
        self.adopt(&mut step);
        let moved_here = out_of_order(step.iter(), &self.old_at, &self.crossed);
        if moved_here.is_empty() && self.moved.is_empty() {
            return in_order(
                (&self.old, &self.old_at),
                (&self.new, &self.new_at),
                step,
                &self.crossed,
            );
        }

        // Blocks that changed places, here or there, are merged by themselves and put back where
        // the one who moved them has them.
        let step_at = places(&step);
        // Those whose words the arrival, or the edit here, shared out among others.
        let mut tangled = self.crossed.clone();
        tangled.extend(crossed(&step, &step_at, &self.old, &self.old_at));
        tangled.extend(crossed(&self.old, &self.old_at, &step, &step_at));
        // Only one that all three hold can be merged by itself, and a tangled one cannot without
        // doubling words.
        let moved: HashSet<BlockId> = moved_here
            .union(&self.moved)
            .copied()
            .filter(|id| !tangled.contains(id))
            .filter(|id| {
                [&self.old_at, &self.new_at, &step_at]
                    .iter()
                    .all(|at| at.contains_key(id))
            })
            .collect();
        // Each with the ids before it, the nearest last.
        let mut put_back: Vec<(Vec<BlockId>, Item)> = Vec::new();
        let mut done = HashSet::default();
        for (source, which) in [(&step, &moved_here), (&self.new, &self.moved)] {
            for (i, item) in source.iter().enumerate() {
                let id = item.block.id;
                if which.contains(&id) && moved.contains(&id) && done.insert(id) {
                    let (o, n, s) = (self.old_at[&id], self.new_at[&id], step_at[&id]);
                    let before: Vec<BlockId> = source[..i].iter().map(|i| i.block.id).collect();
                    let merged = one(&self.old[o], &self.new[n], step[s].clone());
                    put_back.extend(merged.into_iter().map(|item| (before.clone(), item)));
                }
            }
        }
        let kept = |items: &[Item]| -> Vec<Item> {
            items
                .iter()
                .filter(|i| !moved.contains(&i.block.id))
                .cloned()
                .collect()
        };
        let (old, mut new) = (kept(&self.old), kept(&self.new));
        step.retain(|i| !moved.contains(&i.block.id));
        // The rest go back to where the note has them, or had them: of a block moved that was
        // removed or tangled, the move is not carried into the step.
        in_order_of(&self.old_at, &mut step);
        in_order_of(&self.old_at, &mut new);
        let mut out = in_order((&old, &places(&old)), (&new, &places(&new)), step, &tangled);
        for (before, item) in put_back {
            let at = before
                .iter()
                .rev()
                .find_map(|&id| out.iter().position(|i: &Item| i.block.id == id))
                .map_or(0, |i| i + 1);
            out.insert(at, item);
        }
        out
    }

    /// A block deleted here that the arrival brings back changed is the same block: the step's
    /// takes the new one's id, so Undo brings it back once, with their words.
    fn adopt(&self, step: &mut [Item]) {
        let gone: Vec<usize> = (0..step.len())
            .filter(|&i| {
                let id = step[i].block.id;
                !self.old_at.contains_key(&id) && !self.new_at.contains_key(&id)
            })
            .collect();
        if gone.is_empty() {
            return;
        }
        let here: HashSet<BlockId> = step.iter().map(|i| i.block.id).collect();
        let added: Vec<&Item> = self
            .fresh
            .iter()
            .map(|&j| &self.new[j])
            .filter(|i| !here.contains(&i.block.id))
            .collect();
        if added.is_empty() {
            return;
        }
        let words = |item: &Item| -> String { item.block.text.text.clone() };
        let was: Vec<String> = gone.iter().map(|&i| words(&step[i])).collect();
        let now: Vec<String> = added.iter().map(|i| words(i)).collect();
        let pairs = alike_words(
            &was.iter().map(String::as_str).collect::<Vec<_>>(),
            &now.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        for (i, j) in pairs {
            step[gone[i]].block.id = added[j].block.id;
        }
    }
}

/// Puts the blocks `step` shares with the note into the note's order, among the same places.
fn in_order_of(old_at: &Places, step: &mut [Item]) {
    let slots: Vec<usize> = (0..step.len())
        .filter(|&i| old_at.contains_key(&step[i].block.id))
        .collect();
    let mut shared: Vec<Item> = slots.iter().map(|&i| step[i].clone()).collect();
    shared.sort_by_key(|item| old_at.get(&item.block.id));
    for (slot, item) in slots.into_iter().zip(shared) {
        step[slot] = item;
    }
}

/// The blocks of `new` that are not in `old` and hold mostly words it did not.
fn fresh(old: &[Item], old_at: &Places, new: &[Item]) -> Vec<usize> {
    let added: Vec<usize> = (0..new.len())
        .filter(|&j| !old_at.contains_key(&new[j].block.id))
        .collect();
    if added.is_empty() {
        return added;
    }
    let had: HashSet<&str> = old
        .iter()
        .flat_map(|i| i.block.text.text.unicode_words())
        .collect();
    added
        .into_iter()
        .filter(|&j| {
            let (mut all, mut new_words) = (0, 0);
            for word in new[j].block.text.text.unicode_words() {
                all += 1;
                new_words += usize::from(!had.contains(word));
            }
            // A changed copy of a deleted paragraph has some of its words in other places.
            new_words > 0 || all == 0
        })
        .collect()
}

/// The blocks `other` shares with the live note (at `old_at` there) but has in another order:
/// those outside the longest run that is in order, the `crossed` ones counted as staying first.
fn out_of_order<'a>(
    other: impl Iterator<Item = &'a Item>,
    old_at: &Places,
    crossed: &HashSet<BlockId>,
) -> HashSet<BlockId> {
    let shared: Vec<(usize, BlockId)> = other
        .filter_map(|i| old_at.get(&i.block.id).map(|&at| (at, i.block.id)))
        .collect();
    if shared.windows(2).all(|w| w[0].0 < w[1].0) {
        return HashSet::default();
    }
    // For each, the heaviest run in order ending at it, and the one before it there.
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(shared.len());
    for (k, &(at, id)) in shared.iter().enumerate() {
        let weight = if crossed.contains(&id) {
            shared.len()
        } else {
            1
        };
        let back = (0..k)
            .filter(|&p| shared[p].0 < at)
            .max_by_key(|&p| best[p].0);
        best.push((weight + back.map_or(0, |p| best[p].0), back));
    }
    let mut stays = vec![false; shared.len()];
    let mut next = (0..shared.len()).max_by_key(|&k| best[k].0);
    while let Some(k) = next {
        stays[k] = true;
        next = best[k].1;
    }
    shared
        .iter()
        .zip(stays)
        .filter(|(_, stays)| !stays)
        .map(|((_, id), _)| *id)
        .collect()
}

/// The live blocks from one that lost a word to one that gained it, and all between them: their
/// words are followed across blocks, so they are merged together.
fn crossed(old: &[Item], old_at: &Places, new: &[Item], new_at: &Places) -> HashSet<BlockId> {
    fn words(item: &Item) -> HashSet<&str> {
        item.block.text.text.unicode_words().collect()
    }
    // Where each word turned up, as places in `old`.
    let mut gained: HashMap<&str, (usize, usize)> = HashMap::default();
    let mut after = 0;
    for item in new {
        let at = old_at.get(&item.block.id).copied();
        let here = at.unwrap_or(after);
        after = here;
        let was = at.map(|i| &old[i]);
        if was.is_some_and(|was| was.block.text.text == item.block.text.text) {
            continue;
        }
        let was = was.map(words).unwrap_or_default();
        for word in words(item).difference(&was) {
            let span = gained.entry(word).or_insert((here, here));
            *span = (span.0.min(here), span.1.max(here));
        }
    }
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (i, item) in old.iter().enumerate() {
        let now = new_at.get(&item.block.id).map(|&j| &new[j]);
        if now.is_some_and(|now| now.block.text.text == item.block.text.text) {
            continue;
        }
        let now = now.map(words).unwrap_or_default();
        for word in words(item).difference(&now) {
            if let Some(&(first, last)) = gained.get(word) {
                spans.push((i.min(first), i.max(last)));
            }
        }
    }
    spans.sort_unstable();
    let mut out = HashSet::default();
    let mut done = 0;
    for (from, to) in spans {
        out.extend(
            old[from.max(done)..(to + 1).max(done)]
                .iter()
                .map(|i| i.block.id),
        );
        done = done.max(to + 1);
    }
    out
}

/// The merge of three lists whose shared blocks are in the same order. A block with its
/// neighbours the same in all three is merged by itself; where blocks were added or removed
/// (a split, a join), or words crossed, the run round them is merged word by word.
fn in_order(
    (old, old_at): (&[Item], &Places),
    (new, new_at): (&[Item], &Places),
    step: Vec<Item>,
    crossed: &HashSet<BlockId>,
) -> Vec<Item> {
    // The blocks all three have: their places in each.
    let mut shared: Vec<[usize; 3]> = Vec::with_capacity(step.len());
    let (mut o, mut n) = (0, 0);
    for (s, item) in step.iter().enumerate() {
        if let (Some(&i), Some(&j)) = (old_at.get(&item.block.id), new_at.get(&item.block.id))
            && i >= o
            && j >= n
        {
            shared.push([i, j, s]);
            (o, n) = (i + 1, j + 1);
        }
    }
    // Whether something stands between shared block `k` and the one before it.
    let apart: Vec<bool> = (0..=shared.len())
        .map(|k| {
            let last = k
                .checked_sub(1)
                .map_or([0; 3], |p| shared[p].map(|i| i + 1));
            let here = shared
                .get(k)
                .copied()
                .unwrap_or([old.len(), new.len(), step.len()]);
            here != last
        })
        .collect();

    let mut out = Vec::with_capacity(step.len() + new.len().saturating_sub(old.len()));
    let mut step = step.into_iter();
    let mut taken = [0; 3];
    let mut k = 0;
    while k < shared.len() || taken != [old.len(), new.len(), step.len() + taken[2]] {
        // A run: everything up to the next shared block with nothing odd on either side.
        let alone = |k: usize| {
            k < shared.len()
                && !apart[k]
                && !apart[k + 1]
                && !crossed.contains(&old[shared[k][0]].block.id)
        };
        if alone(k) {
            let [i, j, _] = shared[k];
            if let Some(item) = step.next() {
                out.extend(one(&old[i], &new[j], item));
            }
            taken = shared[k].map(|i| i + 1);
            k += 1;
            continue;
        }
        while k < shared.len() && !alone(k) {
            k += 1;
        }
        let to = match k.checked_sub(1).map(|p| shared[p]) {
            _ if k == shared.len() => [old.len(), new.len(), taken[2] + step.len()],
            Some(last) => last.map(|i| i + 1),
            None => taken,
        };
        let here: Vec<Item> = step.by_ref().take(to[2] - taken[2]).collect();
        out.extend(run(&old[taken[0]..to[0]], &new[taken[1]..to[1]], here));
        taken = to;
    }
    out
}

/// One block that all three have.
fn one(old: &Item, new: &Item, step: Item) -> Vec<Item> {
    if old.same(new) {
        return vec![step];
    }
    if old.same(&step) {
        return vec![new.clone()];
    }
    words(
        std::slice::from_ref(old),
        std::slice::from_ref(new),
        std::slice::from_ref(&step),
    )
}

/// A run of blocks that are not one for one.
fn run(old: &[Item], new: &[Item], step: Vec<Item>) -> Vec<Item> {
    let alike = |a: &[Item], b: &[Item]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| a.block.id == b.block.id && a.same(b))
    };
    if alike(old, new) {
        return step;
    }
    if alike(old, &step) {
        return new.to_vec();
    }
    words(old, new, &step)
}

/// A word of a block, or the start of one.
#[derive(Clone, Copy)]
struct Token<'a> {
    /// The block's place in its list.
    item: usize,
    text: &'a str,
    /// `None`: the start of the block.
    marks: Option<&'a Marks>,
}

/// The first byte of the key of a block's start.
const HEAD: char = '\u{1}';

/// The words of `items`, and what each is compared by. Every block starts alike, as a paragraph
/// break: the words decide what is which, so one carried into another block is still the same.
fn tokens<'a>(items: &'a [Item], keys: &mut Vec<String>) -> Vec<Token<'a>> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        out.push(Token {
            item: i,
            text: "",
            marks: None,
        });
        keys.push(HEAD.to_string());
        let text = &item.block.text;
        for (range, marks) in text.spans() {
            for word in text.text.get(range).unwrap_or_default().split_word_bounds() {
                out.push(Token {
                    item: i,
                    text: word,
                    marks: Some(marks),
                });
                // Spacing of any width is the same, so it never wins over a word as a match.
                let spacing = word.chars().all(char::is_whitespace);
                keys.push(if spacing { " " } else { word }.to_owned());
            }
        }
    }
    out
}

/// What differs from the base, as (base, other) ranges. The words decide what is which: block
/// starts and spacing are matched only between words already matched, a start to the one of its
/// own block (`base_ids`, `ids`) first.
fn hunks(
    base: &[&str],
    other: &[&str],
    base_ids: &[Option<BlockId>],
    ids: &[Option<BlockId>],
) -> Vec<(Range<usize>, Range<usize>)> {
    let words = |keys: &[&str]| -> (Vec<usize>, Vec<String>) {
        keys.iter()
            .enumerate()
            .filter(|(_, k)| says(k))
            .map(|(i, k)| (i, (*k).to_owned()))
            .unzip()
    };
    let ((base_at, a), (other_at, b)) = (words(base), words(other));
    let mut anchors = Vec::new();
    // Only the equal runs are read, which is all `similar`'s Patience ranges can be trusted for,
    // and of those only what goes forward.
    let (mut after_a, mut after_b) = (0, 0);
    for op in capture_diff_slices(Algorithm::Patience, &a, &b) {
        let DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        else {
            continue;
        };
        for (i, j) in (old_index..old_index + len).zip(new_index..new_index + len) {
            if i >= after_a && j >= after_b && a.get(i).is_some() && a.get(i) == b.get(j) {
                anchors.push((base_at[i], other_at[j]));
                (after_a, after_b) = (i + 1, j + 1);
            }
        }
    }

    let mut matched = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y) in anchors.into_iter().chain([(base.len(), other.len())]) {
        between(base_ids, ids, base, other, i..x, j..y, &mut matched);
        matched.push((x, y));
        (i, j) = (x + 1, y + 1);
    }

    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y) in matched {
        if x > i || y > j {
            out.push((i..x, j..y));
        }
        (i, j) = (x + 1, y + 1);
    }
    out
}

/// Matches the block starts and spacing of two stretches that share no word: starts of the same
/// block, then the other starts in order, then the spacing at either end of what is left.
fn between(
    base_ids: &[Option<BlockId>],
    ids: &[Option<BlockId>],
    base: &[&str],
    other: &[&str],
    x: Range<usize>,
    y: Range<usize>,
    out: &mut Vec<(usize, usize)>,
) {
    let starts = |ids: &[Option<BlockId>], r: Range<usize>| -> Vec<usize> {
        r.filter(|&i| ids[i].is_some()).collect()
    };
    let (a, b) = (starts(base_ids, x.clone()), starts(ids, y.clone()));
    let mut own = Vec::new();
    let mut next = 0;
    for &i in &a {
        if let Some(k) = (next..b.len()).find(|&k| ids[b[k]] == base_ids[i]) {
            own.push((i, b[k]));
            next = k + 1;
        }
    }
    let (mut i, mut j) = (x.start, y.start);
    for (p, q) in own.into_iter().chain([(x.end, y.end)]) {
        let pairs = starts(base_ids, i..p)
            .into_iter()
            .zip(starts(ids, j..q))
            .chain([(p, q)]);
        for (s, t) in pairs {
            let spaces = |i: usize, j: usize| base[i] == " " && other[j] == " ";
            let front = (i..s).zip(j..t).take_while(|&(i, j)| spaces(i, j)).count();
            let back = (i + front..s)
                .rev()
                .zip((j + front..t).rev())
                .take_while(|&(i, j)| spaces(i, j))
                .count();
            out.extend((0..front).map(|k| (i + k, j + k)));
            out.extend((0..back).rev().map(|k| (s - 1 - k, t - 1 - k)));
            if s < x.end && t < y.end {
                out.push((s, t));
            }
            (i, j) = (s + 1, t + 1);
        }
    }
}

/// Whether a key is a word or a mark of punctuation: not a block's start, not spacing.
fn says(key: &&str) -> bool {
    !key.starts_with(HEAD) && !key.trim().is_empty()
}

fn is_word(key: &str) -> bool {
    !key.starts_with(HEAD) && key.chars().any(char::is_alphanumeric)
}

/// The three-way merge of a stretch, word by word, the arrived side winning.
fn words(old: &[Item], new: &[Item], step: &[Item]) -> Vec<Item> {
    let (mut ok, mut nk, mut sk) = (Vec::new(), Vec::new(), Vec::new());
    let (o, n, s) = (
        tokens(old, &mut ok),
        tokens(new, &mut nk),
        tokens(step, &mut sk),
    );
    let (ok, nk, sk): (Vec<&str>, Vec<&str>, Vec<&str>) = (
        ok.iter().map(String::as_str).collect(),
        nk.iter().map(String::as_str).collect(),
        sk.iter().map(String::as_str).collect(),
    );
    let id_of = |items: &[Item], t: &Token<'_>| t.marks.is_none().then(|| items[t.item].block.id);
    let heads = |items: &[Item], tokens: &[Token<'_>]| -> Vec<Option<BlockId>> {
        tokens.iter().map(|t| id_of(items, t)).collect()
    };
    let base = heads(old, &o);
    let theirs = hunks(&ok, &nk, &base, &heads(new, &n));
    let mine = hunks(&ok, &sk, &base, &heads(step, &s));

    // For each base token: the same one on each side, if kept.
    let kept = |changes: &[(Range<usize>, Range<usize>)]| {
        let mut at = vec![None; o.len()];
        let (mut i, mut j) = (0, 0);
        for (x, y) in changes
            .iter()
            .cloned()
            .chain([(o.len()..o.len(), usize::MAX..usize::MAX)])
        {
            while i < x.start {
                at[i] = Some(j);
                (i, j) = (i + 1, j + 1);
            }
            (i, j) = (x.end, y.end);
        }
        at
    };
    let (in_new, in_step) = (kept(&theirs), kept(&mine));

    // Their rewrites: words taken out and others put there. Spacing alone is not one.
    let rewritten: Vec<Range<usize>> = theirs
        .iter()
        .filter(|(x, y)| ok[x.clone()].iter().any(says) && nk[y.clone()].iter().any(says))
        .map(|(x, _)| x.clone())
        .collect();
    // Their removals of whole blocks: the start and every word after it.
    let removed_block: Vec<Range<usize>> = theirs
        .iter()
        .filter(|(x, y)| {
            x.clone().any(|i| {
                o[i].marks.is_none()
                    && x.end >= block_end(&o, i)
                    && !y
                        .clone()
                        .any(|j| new[n[j].item].block.id == old[o[i].item].block.id)
            })
        })
        .map(|(x, _)| x.clone())
        .collect();

    // What the step takes out of the base, and what it puts in before each base token.
    let mut deleted = vec![false; o.len()];
    let mut inserted: Vec<Range<usize>> = vec![0..0; o.len() + 1];
    // Where the step's words stand in for base ones: theirs added there come first.
    let mut swaps = vec![false; o.len() + 1];
    for (x, y) in &mine {
        let at_once = theirs.iter().any(|(a, b)| {
            a == x && !y.is_empty() && nk[b.clone()].windows(y.len()).any(|w| w == &sk[y.clone()])
        });
        if at_once {
            continue;
        }
        let over: Vec<&Range<usize>> = rewritten
            .iter()
            .filter(|r| {
                if x.is_empty() {
                    r.start < x.start && x.start < r.end
                } else {
                    r.start < x.end && x.start < r.end
                }
            })
            .collect();
        if over.is_empty() {
            x.clone().for_each(|i| deleted[i] = true);
            inserted[x.start] = y.clone();
            swaps[x.start] = !x.is_empty();
            continue;
        }
        // Theirs stay. The step still takes out its own words around theirs, and puts back
        // the blocks it had, though not words over theirs.
        if !sk[y.clone()].iter().any(says) {
            inserted[x.start] = y.clone();
        }
        let mut from = x.start;
        for r in over.iter().copied().chain([&(x.end..x.end)]) {
            let to = r.start.clamp(from, x.end);
            let (mut a, mut b) = (from, to);
            if from > x.start {
                while a < b && !is_word(ok[a]) {
                    a += 1;
                }
            }
            if to < x.end {
                while a < b && !is_word(ok[b - 1]) {
                    b -= 1;
                }
            }
            if ok[a..b].iter().any(|k| is_word(k)) {
                (a..b).for_each(|i| deleted[i] = true);
            }
            from = r.end.clamp(from, x.end);
        }
    }

    // Blocks the step would take out whole that have words of theirs in them now.
    for (_, y) in &theirs {
        if !y.clone().any(|j| is_word(nk[j])) {
            continue;
        }
        let id = new[n[head_of(&nk, y.start)].item].block.id;
        let Some(i) = o
            .iter()
            .position(|t| t.marks.is_none() && old[t.item].block.id == id)
        else {
            continue;
        };
        if (i..block_end(&o, i)).all(|k| deleted[k]) {
            deleted[i] = false;
        }
    }
    // A block joined to one they removed has nothing to join: it stays.
    for i in 0..o.len() {
        let lone = deleted[i]
            && o[i].marks.is_none()
            && (0..i)
                .rev()
                .find(|&p| o[p].marks.is_none())
                .is_none_or(|p| in_new[p].is_none())
            && ((i + 1..block_end(&o, i)).any(|k| !deleted[k] && in_new[k].is_some())
                || theirs.iter().any(|(x, y)| {
                    x.start > i && x.start < block_end(&o, i) && nk[y.clone()].iter().any(says)
                }));
        if lone {
            deleted[i] = false;
        }
    }

    let mut out = Out {
        old,
        new,
        step,
        items: Vec::new(),
        last: (None, None),
        heads: theirs
            .iter()
            .flat_map(|(_, y)| y.clone())
            .filter(|&j| n[j].marks.is_none())
            .map(|j| new[n[j].item].block.id)
            .collect(),
        skipping: false,
    };
    let mut next_theirs = theirs.iter().peekable();
    for i in 0..=o.len() {
        let mine = inserted[i].clone();
        // The step's words that end the block before come first, its blocks last.
        let block_from = mine
            .clone()
            .find(|&j| s[j].marks.is_none())
            .unwrap_or(mine.end);
        let gone = removed_block.iter().any(|r| r.start < i && i <= r.end);
        let mut add_theirs = |out: &mut Out<'_>| {
            while let Some((x, y)) = next_theirs.peek() {
                if x.start != i {
                    break;
                }
                for j in y.clone() {
                    out.put(&n[j], n[j].marks, (Some(j), None));
                }
                next_theirs.next();
            }
        };
        if swaps[i] {
            add_theirs(&mut out);
        }
        if !gone {
            for j in mine.start..block_from {
                out.put(&s[j], s[j].marks, (None, Some(j)));
            }
        }
        add_theirs(&mut out);
        for j in block_from..mine.end {
            out.put(&s[j], s[j].marks, (None, Some(j)));
        }
        // A block the step only reopens among words they removed has nothing to hold.
        if gone && block_from < mine.end && !mine.clone().any(|j| says(&sk[j])) {
            out.drop_empty();
        }
        let Some(token) = o.get(i) else { break };
        let (Some(j), false) = (in_new[i], deleted[i]) else {
            continue;
        };
        let marks = match (token.marks, n[j].marks, in_step[i]) {
            (Some(was), Some(now), Some(k)) if was == now => s[k].marks,
            (_, now, _) => now,
        };
        out.put(&n[j], marks, (Some(j), in_step[i]));
    }
    out.items
}

/// Where the block that starts at `head` ends.
fn block_end(tokens: &[Token<'_>], head: usize) -> usize {
    (head + 1..tokens.len())
        .find(|&i| tokens[i].marks.is_none())
        .unwrap_or(tokens.len())
}

/// The key index of the start of the block that `at` is in.
fn head_of(keys: &[&str], at: usize) -> usize {
    (0..=at.min(keys.len().saturating_sub(1)))
        .rev()
        .find(|&i| keys[i].starts_with(HEAD))
        .unwrap_or(0)
}

/// Where a token stands among the arrived ones and among the step's.
type At = (Option<usize>, Option<usize>);

struct Out<'a> {
    old: &'a [Item],
    new: &'a [Item],
    step: &'a [Item],
    items: Vec<Item>,
    /// The blocks the arrival adds here.
    heads: HashSet<BlockId>,
    /// Inside a block of the step that the arrival brings itself.
    skipping: bool,
    /// Where the token put last stands.
    last: At,
}

impl Out<'_> {
    fn put(&mut self, token: &Token<'_>, marks: Option<&Marks>, at: At) {
        let of_step = at.0.is_none();
        let from = if of_step { self.step } else { self.new };
        let Some(marks) = marks else {
            let id = from[token.item].block.id;
            self.skipping = of_step && self.heads.contains(&id);
            if !self.skipping {
                let item = self.head(id);
                self.items.push(item);
            }
            return;
        };
        if of_step && self.skipping {
            return;
        }
        // Words that stood apart on their own side do not run into each other here.
        let follows =
            |last: Option<usize>, now: Option<usize>| now.is_some_and(|i| last == i.checked_sub(1));
        let apart = !follows(self.last.0, at.0) && !follows(self.last.1, at.1);
        self.last = at;
        // Words are never let go for want of a block to stand in.
        if self.items.is_empty() {
            let item = self.head(from[token.item].block.id);
            self.items.push(item);
        }
        if let Some(item) = self.items.last_mut() {
            let text = &mut item.block.text;
            let spaced = |c: char| c.is_alphanumeric() && !is_cj_writing(c);
            if apart
                && text.text.chars().next_back().is_some_and(spaced)
                && token.text.chars().next().is_some_and(spaced)
            {
                text.push(" ", Marks::default());
            }
            text.push(token.text, marks.clone());
        }
    }

    /// Takes back the empty block put last.
    fn drop_empty(&mut self) {
        if self
            .items
            .last()
            .is_some_and(|i| i.block.text.is_empty() && i.block.kind == BlockKind::Text)
        {
            self.items.pop();
        }
    }

    /// The block `id` without its words: each thing about it as the arrival has it where the
    /// arrival changed it, else as the step has it.
    fn head(&self, id: BlockId) -> Item {
        let find = |items: &[Item]| items.iter().find(|i| i.block.id == id).cloned();
        let (old, new, step) = (find(self.old), find(self.new), find(self.step));
        let mut item = match (old, new, step) {
            (Some(old), Some(new), Some(step)) => {
                let mut item = step;
                let (a, b, to) = (&old.block, &new.block, &mut item.block);
                if a.align != b.align {
                    to.align = b.align;
                }
                if a.bg != b.bg {
                    to.bg.clone_from(&b.bg);
                }
                if a.md_id != b.md_id {
                    to.md_id.clone_from(&b.md_id);
                }
                if a.kind != b.kind {
                    to.kind = kind(&a.kind, &b.kind, &to.kind);
                }
                if old.depth != new.depth {
                    item.depth = new.depth;
                }
                item
            }
            (_, Some(new), _) => new,
            (old, None, step) => step.or(old).unwrap_or_else(|| Item {
                depth: 0,
                block: Block::new(BlockKind::Text, RichText::default()),
            }),
        };
        item.block.text = RichText::default();
        item
    }
}

/// A kind the arrival changed. A table of the same shape in all three is merged cell by cell.
fn kind(old: &BlockKind, new: &BlockKind, step: &BlockKind) -> BlockKind {
    let (BlockKind::Table(old), BlockKind::Table(new_t), BlockKind::Table(step_t)) =
        (old, new, step)
    else {
        return new.clone();
    };
    let shape = |t: &Table| -> Vec<usize> { t.rows.iter().map(Vec::len).collect() };
    if shape(old) != shape(new_t) || shape(old) != shape(step_t) {
        return new.clone();
    }
    let mut out = new_t.clone();
    let cells = out
        .rows
        .iter_mut()
        .flatten()
        .zip(old.rows.iter().flatten())
        .zip(step_t.rows.iter().flatten());
    for ((to, was), here) in cells {
        let cell = |blocks: &[Block]| Document {
            blocks: blocks.to_vec(),
            ..Document::default()
        };
        let mut merged = cell(&here.blocks);
        Rebase::new(&cell(&was.blocks), &cell(&to.blocks)).step(&mut merged);
        to.blocks = merged.blocks;
    }
    BlockKind::Table(out)
}
