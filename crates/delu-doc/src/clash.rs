//! A sync clash as one block (docs/spec/sync-clash-and-caret.md §4.1): the bytes the merge wrote
//! and where each version lies in them. The editor holds it as it holds a picture: it has no words
//! of its own, so it is never split, joined or typed in.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

use delu_sync::{
    CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN, ClashAction, ClashConflict, apply_clash_action,
    find_clashes, has_one_divider, is_property_shaped,
};

use crate::model::{Block, BlockKind, Document, RichText};

/// One stretch of a clash's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Part {
    /// What both sides have, outside every pair.
    Shared(Range<usize>),
    /// Two versions, the file's first and second. A property pair has no second.
    Pair {
        /// Between the open mark and the divider.
        first: Range<usize>,
        /// Between the divider and the close mark.
        second: Range<usize>,
    },
}

/// A clash as a page shows it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Reading {
    /// The note's own words: what both sides have, and one version of each pair. Empty when that
    /// version says nothing.
    pub words: Vec<Block>,
    /// Each pair's other version, with the pair's place among the pairs here.
    pub others: Vec<(usize, Vec<Block>)>,
}

/// The blocks a note holds one clash in, as the file has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    /// The bytes in the file, its line breaks all `\n`: written back as they are.
    raw: Box<str>,
    parts: Vec<Part>,
    property: bool,
    /// Every pair in it, the ones inside another too: what a pair's place in the note counts.
    pairs: usize,
}

impl Clash {
    /// `raw` as a clash, or `None` when it holds no whole pair.
    ///
    /// ```
    /// use delu_doc::clash::Clash;
    ///
    /// let raw = "<!-- delu-clash -->Ours.<!-- delu-clash-also -->Theirs.<!-- /delu-clash -->";
    /// let clash = Clash::read(raw, false).unwrap();
    /// assert_eq!(clash.side(false), "Ours.");
    /// assert_eq!(clash.side(true), "Theirs.");
    /// assert_eq!(clash.kept(), "Ours.\n\nTheirs.");
    /// assert_eq!(clash.raw(), raw);
    /// assert!(Clash::read("Ours.<!-- delu-clash -->", false).is_none());
    /// ```
    pub fn read(raw: &str, property: bool) -> Option<Self> {
        let found = whole(raw, property);
        // Past the line breaks the pair puts round a version.
        let past = |at: usize| {
            raw.get(at..).map_or(at, |rest| {
                at + rest.len() - rest.trim_start_matches(['\r', '\n']).len()
            })
        };
        let mut parts = Vec::new();
        let mut at = 0;
        for pair in &found {
            if pair.range.start < at {
                continue;
            }
            if pair.range.start > at {
                parts.push(Part::Shared(at..pair.range.start));
            }
            let first = past(pair.range.start + CLASH_OPEN.len());
            let first = first..first + pair.first.len();
            let second = raw
                .get(first.end..pair.range.end)
                .and_then(|rest| rest.find(CLASH_ALSO))
                .map_or(first.end..first.end, |k| {
                    let from = past(first.end + k + CLASH_ALSO.len());
                    from..from + pair.second.len()
                });
            parts.push(Part::Pair { first, second });
            at = pair.range.end;
        }
        if parts.is_empty() {
            return None;
        }
        if at < raw.len() {
            parts.push(Part::Shared(at..raw.len()));
        }
        Some(Clash {
            raw: raw.into(),
            parts,
            property,
            pairs: found.len(),
        })
    }

    /// The bytes in the file, every line break a `\n`.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// The stretches of [`raw`](Self::raw), in order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Whether it is a front matter property's, drawn among the properties.
    pub fn is_property(&self) -> bool {
        self.property
    }

    /// How many pairs it holds, nested ones counted: a pair's place among the note's pairs is the
    /// sum of these before it.
    pub fn pair_count(&self) -> usize {
        self.pairs
    }

    /// Each outer pair's two versions, in the order of the file.
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        let words = |r: &Range<usize>| self.raw.get(r.clone()).unwrap_or_default();
        self.parts.iter().filter_map(move |p| match p {
            Part::Pair { first, second } => Some((words(first), words(second))),
            Part::Shared(_) => None,
        })
    }

    /// What a page draws. `second` says of the pair at a place whether the note's own words are
    /// the file's second version.
    ///
    /// ```
    /// use delu_doc::clash::Clash;
    ///
    /// let raw = "Both. <!-- delu-clash -->Ours.<!-- delu-clash-also -->Theirs.<!-- /delu-clash -->";
    /// let reading = Clash::read(raw, false).unwrap().reading(&|_| false);
    /// assert_eq!(reading.words[0].text.text, "Both. Ours.");
    /// assert_eq!(reading.others[0].1[0].text.text, "Theirs.");
    /// ```
    pub fn reading(&self, second: &dyn Fn(usize) -> bool) -> Reading {
        // The place of each outer pair: a nested one is counted, and read with the one round it.
        let mut end = 0;
        let mut places = whole(&self.raw, self.property)
            .into_iter()
            .enumerate()
            .filter(|(_, pair)| {
                let outer = pair.range.start >= end;
                if outer {
                    end = pair.range.end;
                }
                outer
            })
            .map(|(place, _)| place);
        let text = |r: &Range<usize>| self.raw.get(r.clone()).unwrap_or_default();
        let blocks = |words: &str| {
            let words = words.trim_matches('\n');
            if words.trim().is_empty() {
                Vec::new()
            } else {
                read_blocks(words)
            }
        };
        let mut words = String::new();
        let mut others = Vec::new();
        for part in &self.parts {
            match part {
                Part::Shared(r) => words.push_str(text(r)),
                Part::Pair {
                    first,
                    second: other,
                } => {
                    let place = places.next().unwrap_or_default();
                    let take_second = second(place);
                    let action = action(take_second);
                    let (mine, theirs) = if take_second {
                        (other, first)
                    } else {
                        (first, other)
                    };
                    words.push_str(&reduce(text(mine), action));
                    others.push((place, blocks(&reduce(text(theirs), action))));
                }
            }
        }
        Reading {
            words: blocks(&words),
            others,
        }
    }

    /// The whole of it as it reads with one version of every pair.
    pub fn side(&self, second: bool) -> String {
        reduce(&self.raw, action(second))
    }

    /// Every version and no mark, as "Keep both" writes it: what a copy takes, and what links,
    /// pictures and words are read from.
    pub fn kept(&self) -> String {
        reduce(&self.raw, ClashAction::KeepBoth)
    }

    /// [`kept`](Self::kept) as blocks.
    pub fn blocks(&self) -> Vec<Block> {
        read_blocks(&self.kept())
    }

    /// What it says, as [`Document::plain_text`] counts it.
    pub(crate) fn words(&self, words: &dyn Fn(&RichText) -> String) -> String {
        Document {
            blocks: self.blocks(),
            ..Default::default()
        }
        .text_with(words)
    }

    /// Gives each `[[…]]` link and embed the name `to` answers for it, in the clash's own bytes:
    /// as a rename rewrites the file (`retarget_text`), so the editor and the file stay the same.
    /// A version is never printed again because a link changed. Whether any changed.
    pub(crate) fn retarget_wikis(&mut self, to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
        match crate::store::retarget_text(&self.raw, to) {
            Some((raw, _)) => self.rewritten(&raw),
            None => false,
        }
    }

    /// Writes `to`'s answer over the destinations `what` names, where it gives one. Not another
    /// byte changes. Whether any did.
    pub(crate) fn map_dests(
        &mut self,
        what: Dests,
        to: &mut dyn FnMut(&str) -> Option<String>,
    ) -> bool {
        let sources = what == Dests::Sources;
        let mut edits: Vec<(Range<usize>, String)> = vec![];
        for (event, range) in Parser::new_ext(&self.raw, Options::all()).into_offset_iter() {
            let dest = match &event {
                Event::Start(Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url,
                    ..
                }) if !(sources && dest_url.contains("://")) => dest_url,
                Event::Start(Tag::Image {
                    link_type: LinkType::Inline,
                    dest_url,
                    ..
                }) if sources => dest_url,
                _ => continue,
            };
            let Some(new) = to(dest) else {
                continue;
            };
            let Some((at, angled)) = dest_at(&self.raw, range, dest) else {
                continue;
            };
            let bare = !angled && new.contains([' ', '\n']);
            edits.push((at, if bare { format!("<{new}>") } else { new }));
        }
        // A `[[…]]` link given a page of another kind (a shared page's jump) is written as a link
        // to that; a rename's new name is [`retarget_wikis`](Self::retarget_wikis).
        for link in delu_md::links(&self.raw) {
            if sources || link.kind != delu_md::LinkKind::Wiki || link.embed {
                continue;
            }
            let Some(inner) = self
                .raw
                .get(link.range.clone())
                .and_then(|l| l.strip_prefix("[[")?.strip_suffix("]]"))
            else {
                continue;
            };
            if let Some(new) = to(&format!("delu-wiki:{inner}"))
                && !new.starts_with("delu-wiki:")
            {
                let shown = link.alias.as_deref().unwrap_or(inner);
                edits.push((link.range, format!("[{shown}]({new})")));
            }
        }
        if edits.is_empty() {
            return false;
        }
        edits.sort_by_key(|(at, _)| at.start);
        let mut raw = self.raw.to_string();
        for (at, new) in edits.into_iter().rev() {
            raw.replace_range(at, &new);
        }
        self.rewritten(&raw)
    }

    /// Takes `raw`, this clash with a link's bytes changed.
    fn rewritten(&mut self, raw: &str) -> bool {
        let Some(new) = Self::read(raw, self.property) else {
            return false;
        };
        let changed = new.raw != self.raw;
        *self = new;
        changed
    }
}

/// Where the destination `dest` of the inline link at `link` is written in `raw`, and whether
/// between angle brackets. None where it is written with escapes.
fn dest_at(raw: &str, link: Range<usize>, dest: &str) -> Option<(Range<usize>, bool)> {
    let text = raw.get(link.clone())?;
    text.rmatch_indices("](").find_map(|(found, mark)| {
        let after = text.get(found + mark.len()..)?;
        let trimmed = after.trim_start();
        let angled = trimmed.starts_with('<');
        let written = trimmed.strip_prefix('<').unwrap_or(trimmed);
        written.starts_with(dest).then(|| {
            let start = link.start + text.len() - written.len();
            (start..start + dest.len(), angled)
        })
    })
}

/// Which destinations [`Clash::map_dests`] asks about.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dests {
    /// Where links go.
    Links,
    /// The files it keeps: pictures, and links to local files.
    Sources,
}

/// The action that keeps the file's first or second version of a pair.
fn action(second: bool) -> ClashAction {
    if second {
        ClashAction::UseOther
    } else {
        ClashAction::KeepMine
    }
}

/// The pairs of `raw` a choice can settle, the ones delu-sync's `find_whole_clashes` numbers in
/// the file. A property's bytes are its lines alone, with no front matter to place them.
fn whole(raw: &str, property: bool) -> Vec<ClashConflict> {
    find_clashes(raw)
        .into_iter()
        .filter(|p| {
            has_one_divider(raw, p)
                || property
                    && !raw
                        .get(p.range.clone())
                        .is_some_and(|pair| pair.contains(CLASH_ALSO))
        })
        .collect()
}

/// `text` with `action` done to every pair in it.
fn reduce(text: &str, action: ClashAction) -> String {
    let mut out = text.to_string();
    while let Some(pair) = find_clashes(&out).into_iter().next() {
        let mut next = apply_clash_action(&out, &pair, action, true);
        if next.len() >= out.len() {
            // A damaged pair takes no choice: only its marks go.
            next = apply_clash_action(&out, &pair, ClashAction::KeepBoth, true);
        }
        if next.len() >= out.len() {
            break;
        }
        out = next;
    }
    out.trim_matches('\n').to_string()
}

/// A version's text as the file reader reads it.
fn read_blocks(text: &str) -> Vec<Block> {
    crate::paste::markdown_to_blocks(
        text,
        crate::paste::Off {
            file: true,
            alt: true,
            ..Default::default()
        },
    )
}

/// Whether a line of words in `b`, or under it, still shows a mark: one the reading below did not
/// take into a clash of its own.
fn shows_marks(b: &Block) -> bool {
    let here = b.kind.has_text()
        && !matches!(b.kind, BlockKind::Code { .. })
        && [CLASH_OPEN, CLASH_CLOSE]
            .iter()
            .any(|mark| b.text.text.contains(mark));
    here || b.children.iter().any(shows_marks)
}

/// Widens every whole pair in `lines` to whole blocks of this level: `blocks`, each read from
/// the lines its span names. A marker with no partner is left as the words it is, and so is a pair
/// whose divider is gone: only the front matter's properties (`props`: these lines follow it)
/// are written with one version, at the head, each as [`is_property_shaped`] says.
pub(crate) fn gather(
    lines: &[&str],
    blocks: &mut Vec<Block>,
    spans: &mut Vec<(usize, usize)>,
    props: bool,
) {
    let text = lines.join("\n");
    // Counted once, so that a note of many pairs is not read from the top for every one.
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_of = |at: usize| {
        starts
            .partition_point(|&start| start <= at)
            .saturating_sub(1)
    };
    let mut groups: Vec<(usize, usize, bool)> = vec![];
    let (mut end, mut only_props) = (0, true);
    for pair in find_clashes(&text) {
        if pair.range.start < end {
            continue;
        }
        let Some(marked) = text.get(pair.range.clone()) else {
            continue;
        };
        let one_version = !marked.contains(CLASH_ALSO);
        // Only blank lines and other properties stand between the front matter and a property's.
        let property = props
            && only_props
            && text
                .get(end..pair.range.start)
                .is_some_and(|between| between.trim().is_empty())
            && is_property_shaped(&text, &pair);
        if !(has_one_divider(&text, &pair) || property) {
            continue;
        }
        end = pair.range.end;
        only_props &= one_version;
        let (open, close) = (line_of(pair.range.start), line_of(pair.range.end - 1));
        let holds = |line: usize| {
            let at = spans.partition_point(|s| s.1 <= line);
            spans.get(at).filter(|s| s.0 <= line).map(|_| at)
        };
        let (Some(i), Some(j)) = (holds(open), holds(close)) else {
            continue;
        };
        // A pair wholly inside a quote, a callout or an item's lines was read there.
        let inside = i == j
            && blocks.get(i).zip(spans.get(i)).is_some_and(|(b, span)| {
                matches!(b.kind, BlockKind::Code { .. })
                    || (b.kind.is_container() || open > span.0 && !b.children.is_empty())
                        && !shows_marks(b)
            });
        if inside {
            continue;
        }
        match groups.last_mut() {
            Some(last) if i <= last.1 => last.1 = last.1.max(j),
            _ => groups.push((i, j, one_version)),
        }
    }
    if groups.is_empty() {
        return;
    }
    let mut rest = std::mem::take(blocks).into_iter();
    let mut rest_spans = std::mem::take(spans).into_iter();
    let mut next = 0;
    for (i, j, property) in groups {
        blocks.extend(rest.by_ref().take(i - next));
        spans.extend(rest_spans.by_ref().take(i - next));
        let held: Vec<Block> = rest.by_ref().take(j + 1 - i).collect();
        let held_spans: Vec<(usize, usize)> = rest_spans.by_ref().take(j + 1 - i).collect();
        next = j + 1;
        let clash = held_spans
            .first()
            .zip(held_spans.last())
            .and_then(|(&(from, _), &(_, to))| {
                let raw = lines.get(from..to).unwrap_or_default().join("\n");
                Some((
                    (from, to),
                    Clash::read(raw.trim_end_matches('\n'), property)?,
                ))
            });
        match clash {
            Some((span, clash)) => {
                blocks.push(Block::new(
                    BlockKind::Clash(Box::new(clash)),
                    RichText::default(),
                ));
                spans.push(span);
            }
            None => {
                blocks.extend(held);
                spans.extend(held_spans);
            }
        }
    }
    blocks.extend(rest);
    spans.extend(rest_spans);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(blocks: &[Block]) -> Vec<&str> {
        blocks.iter().map(|b| b.text.text.as_str()).collect()
    }

    #[test]
    fn a_reading_keeps_the_shared_words_round_each_pair() {
        let raw = "A. <!-- delu-clash -->Mine one.<!-- delu-clash-also -->Theirs one.<!-- /delu-clash --> \
                   B. <!-- delu-clash -->Theirs two.<!-- delu-clash-also -->Mine two.<!-- /delu-clash -->";
        let clash = Clash::read(raw, false).unwrap();
        // The second pair was written the other way round.
        let reading = clash.reading(&|place| place == 1);
        assert_eq!(texts(&reading.words), ["A. Mine one. B. Mine two."]);
        assert_eq!(reading.others.len(), 2);
        assert_eq!(
            (reading.others[0].0, texts(&reading.others[0].1)),
            (0, vec!["Theirs one."])
        );
        assert_eq!(
            (reading.others[1].0, texts(&reading.others[1].1)),
            (1, vec!["Theirs two."])
        );
    }

    #[test]
    fn a_deleted_version_reads_as_no_words() {
        let raw = "<!-- delu-clash -->\n<!-- delu-clash-also -->\nTheirs.\n<!-- /delu-clash -->";
        let reading = Clash::read(raw, false).unwrap().reading(&|_| false);
        assert!(reading.words.is_empty());
        assert_eq!(texts(&reading.others[0].1), ["Theirs."]);
    }
}
