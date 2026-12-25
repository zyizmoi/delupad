//! A save that changes only the words of a list, a tick, or one plain item keeps every other byte
//! of the list (docs/spec/list-saves.md).
//!
//! Three texts are compared: the file's lines, the list as the writer says it before the edit, and
//! the same after it. The file's lines pair one to one with the writer's, and only the edit is made
//! in them: an edited line keeps the file's own characters around the new ones. The result is kept
//! only where both readings agree: Delupad reads the whole file as the note, and a strict CommonMark
//! reading finds each line's words where it finds them in the writer's layout. What the words
//! themselves say to other apps is the file's, so that reading never judges them. Every other edit
//! is left to the writer as before (`markdown::write_file_with_layout`).

use crate::markdown::{
    DiskBlock, Options, Piece, body_of, escapes, front_eol, joined, lcs_segment, reads_as,
    without_escapes,
};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::HashSet;
use std::ops::Range;

/// A line of a list: what stands before its marker, the marker with the spaces after it, a
/// to-do's box, its words and its ending. A line without a marker has an empty `mark`.
#[derive(Clone, Copy)]
struct Row<'a> {
    lead: &'a str,
    mark: &'a str,
    tick: &'a str,
    words: &'a str,
    eol: &'a str,
}

impl<'a> Row<'a> {
    fn new(line: &'a str) -> Self {
        let body = line.trim_end_matches(['\n', '\r']);
        let (body, eol) = line.split_at(body.len());
        let at = body.len() - body.trim_start_matches([' ', '\t', '>']).len();
        let (lead, rest) = body.split_at(at);
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let sign = match rest.as_bytes().get(digits) {
            Some(b'-' | b'*' | b'+') if digits == 0 => 1,
            Some(b'.' | b')') if (1..=9).contains(&digits) => digits + 1,
            _ => 0,
        };
        let after = &rest[sign..];
        let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
        let marked = sign > 0 && (gap > 0 || after.is_empty());
        let (mark, rest) = rest.split_at(if marked { sign + gap } else { 0 });
        let boxed = marked
            && ["[ ]", "[x]", "[X]"].iter().any(|b| rest.starts_with(b))
            && (rest.len() == 3 || rest[3..].starts_with([' ', '\t']));
        let (tick, words) = rest.split_at(if boxed { rest.len().min(4) } else { 0 });
        Row {
            lead,
            mark,
            tick,
            words,
            eol,
        }
    }

    fn blank(&self) -> bool {
        self.mark.is_empty() && self.words.is_empty()
    }

    /// What may not differ between a line of the file and the writer's: an item or not,
    /// numbered or not, a to-do or not. Which bullet and which number may.
    fn kind(&self) -> (bool, bool, bool) {
        let numbered = !self.number().is_empty();
        (!self.mark.is_empty(), numbered, !self.tick.is_empty())
    }

    /// The same level of the same kind of list.
    fn beside(&self, other: &Row) -> bool {
        self.lead == other.lead && self.kind() == other.kind()
    }

    /// The same level and sort of list, a to-do or not.
    fn level(&self, other: &Row) -> bool {
        let sort = |r: &Row| (r.mark.is_empty(), r.number().is_empty());
        self.lead == other.lead && sort(self) == sort(other)
    }

    fn same(&self, other: &Row) -> bool {
        self.beside(other) && self.words == other.words && self.tick == other.tick
    }

    fn quotes(&self) -> usize {
        self.lead.matches('>').count()
    }

    fn number(&self) -> &'a str {
        &self.mark[..self.mark.bytes().take_while(u8::is_ascii_digit).count()]
    }

    /// An item with nothing on its line.
    fn bare(&self) -> bool {
        !self.mark.is_empty() && self.tick.is_empty() && self.words.is_empty()
    }

    /// Whether CommonMark opens no list with this line right under words.
    fn cannot_follow_words(&self) -> bool {
        self.bare() || !matches!(self.number(), "" | "1")
    }

    fn write(&self, out: &mut String) {
        for s in [self.lead, self.mark, self.tick, self.words, self.eol] {
            out.push_str(s);
        }
    }
}

/// The lines that say something, each with the blank lines above it.
fn rows(text: &str) -> Vec<(String, Row<'_>)> {
    let mut out = vec![];
    let mut above = String::new();
    for line in text.split_inclusive('\n') {
        let row = Row::new(line);
        if row.blank() {
            above.push_str(line);
        } else {
            out.push((std::mem::take(&mut above), row));
        }
    }
    out
}

/// The characters of `s`, and where each ends. `_` is `*`: the writer says `__bold__` with those.
fn letters(s: &str) -> (Vec<&str>, Vec<usize>) {
    s.char_indices()
        .map(|(i, c)| (i, i + c.len_utf8()))
        .map(|(start, end)| match &s[start..end] {
            "_" => ("*", end),
            c => (c, end),
        })
        .unzip()
}

/// `was` (words of the file, which the writer says as `old`) edited to what the writer says as
/// `new`, and where the new characters are in it: every other character is the file's own.
/// `came`: `new` is a line of its own now. None where the two spellings differ too much to tell
/// where the edit goes.
fn spliced(old: &str, was: &str, new: &str, came: bool) -> Option<(String, Range<usize>)> {
    // How much two texts have in common at their start, and at their end.
    fn common(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
        (a.zip(b).take_while(|(a, b)| a == b))
            .map(|(a, _)| a.len_utf8())
            .sum()
    }
    let same = |a: &str, b: &str| common(a.chars(), b.chars());
    let same_end = |a: &str, b: &str| common(a.chars().rev(), b.chars().rev());
    // (a line that came is the end of the one Enter split)
    let ends = if came { same_end(old, new) } else { 0 };
    let mut head = same(&old[..old.len() - ends], &new[..new.len() - ends]);
    // (an escape goes with the character after it)
    let slashes = head - old[..head].trim_end_matches('\\').len();
    head -= slashes % 2;
    let tail = same_end(&old[head..], &new[head..]);
    // Where the file has what ends at `at` in `old`.
    let (from, to) = (head, old.len() - tail);
    let (start, end) = if old == was {
        (from, to)
    } else {
        // Each character of `old` and its place in `was`, but for the ends that are alike.
        let first = same(old, was);
        let last = same_end(&old[first..], &was[first..]);
        let (o, w) = (&old[first..old.len() - last], &was[first..was.len() - last]);
        let ((oc, o_ends), (wc, w_ends)) = (letters(o), letters(w));
        if oc.len() * wc.len() > 1_000_000 {
            return None;
        }
        let mut pairs = vec![None; oc.len()];
        lcs_segment(&wc, &oc, &mut pairs, 0, 0);
        let place = |at: usize| -> usize {
            if at <= first {
                at
            } else if at >= old.len() - last {
                at + was.len() - old.len()
            } else {
                // (after the nearest character before it that both have)
                (o_ends.iter().zip(&pairs).rev())
                    .filter(|(end, _)| first + *end <= at)
                    .find_map(|(_, pair)| pair.and_then(|k: usize| w_ends.get(k)))
                    .map(|end| first + end)
                    .unwrap_or(first)
            }
        };
        (place(from), place(to))
    };
    let typed = &new[head..new.len() - tail];
    let words = format!("{}{typed}{}", &was[..start], &was[end..]);
    Some((words, start..start + typed.len()))
}

/// A line that was edited: which one, and where its new characters are in the list.
type Edit = (usize, Range<usize>);

/// `was` (the file's lines of a list) with the edit between `old` and `new` (the list as the
/// writer says it before and after): new words and ticks in their item's own line, and one plain
/// item more, fewer or at another level, in the shape of the item beside it. `own`: an edited line
/// keeps the file's characters, or else it is all as the writer says it. None for any other
/// edit, or where the file's lines do not pair with `old`'s.
fn relined(old: &str, new: &str, was: &str, eol: &str, own: bool) -> Option<(String, Vec<Edit>)> {
    let (o, n, w) = (rows(old), rows(new), rows(was));
    let paired = o.len() == w.len()
        && o.iter()
            .zip(&w)
            .all(|((_, o), (_, w))| o.kind() == w.kind() && o.quotes() == w.quotes());
    if !paired {
        return None;
    }
    // The edit is what differs, seen from both ends.
    let head = o.iter().zip(&n).take_while(|(o, n)| o.1.same(&n.1)).count();
    let tail = (o[head..].iter().rev())
        .zip(n[head..].iter().rev())
        .take_while(|(o, n)| o.1.same(&n.1))
        .count();
    let (gone, come) = (&o[head..o.len() - tail], &n[head..n.len() - tail]);
    // Lines that stay where they are keep theirs; one that changes level goes and comes.
    let stay = if gone.iter().zip(come).all(|(o, n)| o.1.level(&n.1)) {
        gone.len().min(come.len())
    } else if gone.len() == 1 {
        0
    } else {
        return None;
    };
    let plain =
        |rows: &[(String, Row)]| rows.len() <= 1 && rows.iter().all(|(_, r)| !r.mark.is_empty());
    // (an item moved past others is not new words in theirs)
    let moved = gone.iter().enumerate().any(|(i, (_, o))| {
        !o.words.is_empty()
            && (come.iter().enumerate()).any(|(j, (_, n))| i != j && n.words == o.words)
    });
    if moved || !plain(&gone[stay..]) || !plain(&come[stay..]) {
        return None;
    }
    // The first line of the list each line is an item of, and the lists whose items the file does
    // not count as the writer does (`1. 1. 1.`).
    let (mut list_of, mut uncounted) = (Vec::with_capacity(o.len()), HashSet::new());
    let mut open: Vec<(usize, usize)> = vec![];
    for (i, ((_, o), (_, w))) in o.iter().zip(&w).enumerate() {
        let deep = o.lead.len();
        open.retain(|l| l.0 <= deep);
        if !o.mark.is_empty() && open.last().is_none_or(|l| l.0 < deep) {
            open.push((deep, i));
        }
        let list = open.last().map_or(i, |l| l.1);
        list_of.push(list);
        if o.number() != w.number() {
            uncounted.insert(list);
        }
    }
    // What the edit took away, to find its characters in again: a line's own words, or all of
    // them where lines came or went (Enter in the middle of an item).
    let source = |i: Option<usize>| -> (String, String) {
        let lines = match i {
            Some(i) if gone.len() == come.len() => i..i + 1,
            _ => head..head + gone.len(),
        };
        let words = |r: &Row| r.words.trim_end_matches(' ').to_string();
        (
            o[lines.clone()].iter().map(|r| words(&r.1)).collect(),
            w[lines].iter().map(|r| words(&r.1)).collect(),
        )
    };
    // The line of the file that `n[at]` was.
    let from = |at: usize| -> Option<usize> {
        if at < head + stay {
            Some(at)
        } else {
            (at + tail >= n.len()).then(|| at + o.len() - n.len())
        }
    };
    // The line of the file of the nearest item of the same list as `n[at]`, up or down.
    let beside = |at: usize, up: bool| -> Option<usize> {
        let mut next = at;
        loop {
            next = if up { next.checked_sub(1)? } else { next + 1 };
            let row = &n.get(next)?.1;
            if row.lead.len() < n[at].1.lead.len() {
                return None;
            }
            if row.lead == n[at].1.lead {
                if !row.beside(&n[at].1) {
                    return None;
                }
                if let Some(i) = from(next) {
                    return Some(i);
                }
            }
        }
    };
    let edited = |at: usize| from(at).is_none_or(|i| !o[i].1.same(&n[at].1));
    let mut out = String::with_capacity(was.len() + 64);
    let mut edits = vec![];
    let mut ended = true;
    for (at, (gap, new)) in n.iter().enumerate() {
        let line = from(at);
        let (above, mut row, like) = match line {
            Some(i) => (w[i].0.as_str(), w[i].1, i),
            None => {
                let (up, down) = (beside(at, true), beside(at, false));
                let like = up.or(down)?;
                let row = w[like].1;
                // As far apart as the items beside it are.
                let above = down.or(up.filter(|&i| {
                    (o[..i].iter().rev())
                        .find(|k| k.1.lead.len() <= o[i].1.lead.len())
                        .is_some_and(|k| k.1.beside(&o[i].1))
                }));
                (
                    above.map_or("", |i| w[i].0.as_str()),
                    Row { eol, ..row },
                    like,
                )
            }
        };
        if !ended {
            out.push_str(eol);
        }
        let up = at.checked_sub(1).map(|i| &n[i].1);
        // (what an item without words holds is right below it, or it is not the item's)
        let held = up.is_some_and(|up| {
            edited(at - 1)
                && !up.mark.is_empty()
                && up.words.is_empty()
                && up.lead.len() < new.lead.len()
                && up.quotes() == new.quotes()
        });
        // (one without words right under other words of its parent is no item without a blank line)
        let under = up.is_some_and(|up| up.mark.is_empty() || up.lead.len() < new.lead.len());
        if new.bare() && edited(at) && above.is_empty() && under && !gap.is_empty() {
            out.push_str(row.lead.trim_end_matches([' ', '\t']));
            out.push_str(eol);
        } else if !out.is_empty() && !held {
            out.push_str(above);
        }
        let number;
        if !uncounted.contains(&list_of[like]) && row.number() != new.number() {
            number = format!("{}{}", new.number(), &row.mark[row.number().len()..]);
            row.mark = &number;
        }
        let (words, tick, mark);
        if edited(at) {
            // (two spaces at a line's end are a line break to other apps)
            let end = &row.words[row.words.trim_end_matches(' ').len()..];
            // (a table's row keeps its cells, not its letters)
            let table = new.mark.is_empty()
                && new.words.starts_with('|')
                && new.words.trim_end().ends_with('|');
            let (mut said, typed) = if table {
                let i = line?;
                let row = crate::table_lines::row(o[i].1.words, w[i].1.words, new.words)?;
                (row, 0..0)
            } else {
                own.then(|| source(line))
                    .and_then(|(old, was)| spliced(&old, &was, new.words, line.is_none()))
                    .unwrap_or_else(|| (new.words.to_string(), 0..new.words.len()))
            };
            if line.is_some() && end.len() >= 2 && !said.is_empty() && !said.ends_with([' ', '\\'])
            {
                said.push_str(end);
            }
            words = said;
            row.words = &words;
            if line.is_none_or(|i| o[i].1.tick.trim_end() != new.tick.trim_end()) {
                row.tick = new.tick;
            }
            // (an item emptied to its block id stands a space further off, and comes back)
            if line.is_some_and(|i| o[i].1.words.starts_with('^')) && !new.words.starts_with('^') {
                mark = format!("{} ", row.mark.trim_end());
                row.mark = &mark;
            }
            if row.words.is_empty() {
                row.tick = row.tick.trim_end();
            } else if !row.tick.is_empty() && !row.tick.ends_with([' ', '\t']) {
                tick = format!("{} ", row.tick);
                row.tick = &tick;
            }
            if line.is_none() && new.bare() {
                row.mark = row.mark.trim_end();
            }
            let joined = !row.mark.is_empty() && !row.mark.ends_with([' ', '\t']);
            if !row.words.is_empty() && joined {
                return None;
            }
            let start = out.len() + row.lead.len() + row.mark.len() + row.tick.len();
            edits.push((at, start + typed.start..start + typed.end));
        }
        row.write(&mut out);
        ended = !row.eol.is_empty();
    }
    Some((out, edits))
}

/// The escape at `i` with what it stands before, by which it is known again.
fn escape_at(line: &str, i: usize) -> &str {
    let mut end = (i + 12).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    // (a line break's own backslash is not of the words)
    line[i..end].trim_end_matches(['\\', ' '])
}

/// `list` without the escapes among its new characters that Delupad reads it the same without,
/// but for those the file's lines (`was`) have before the same words: the author wrote them.
/// `new` is the list as the writer says it.
fn least_typed(list: &str, edits: &[Edit], new: &str, was: &str, opts: &Options) -> String {
    let mut out = list.to_string();
    let n = rows(new);
    // (from the last, so that the places before it hold)
    for (line, typed) in edits.iter().rev() {
        let start = out[..typed.start].rfind('\n').map_or(0, |i| i + 1);
        let text = out[start..].split_inclusive('\n').next().unwrap_or("");
        let text = text.trim_end_matches(['\n', '\r']);
        let at: Vec<usize> = (escapes(text).into_iter())
            .filter(|i| typed.contains(&(start + i)))
            .filter(|&i| {
                let author = |l: &str| {
                    (escapes(l).into_iter()).any(|j| escape_at(l, j) == escape_at(text, i))
                };
                !was.lines().any(author)
            })
            .collect();
        let (Some((_, says)), false) = (n.get(*line), at.is_empty()) else {
            continue;
        };
        // The line read alone, as a list of its own; or in its list, where it means nothing alone
        // (a table's row).
        let row = Row::new(text);
        let mark = match (row.mark, row.number()) {
            ("", _) => "",
            (_, "") => "- ",
            _ => "1. ",
        };
        let own = row.lead.len() + row.mark.len();
        let alone = format!("{mark}{}{}", row.tick, row.words);
        let says = format!("{mark}{}{}", says.tick, says.words);
        let says = format!("{}\n", says.trim_end());
        out = if reads_as(&alone, &says, opts) {
            let at: Vec<usize> = at.iter().map(|i| i - own + mark.len()).collect();
            let bare = without_escapes(&alone, &at, &says, opts);
            let end = start + own + row.tick.len() + row.words.len();
            format!(
                "{}{}{}",
                &out[..start + own],
                &bare[mark.len()..],
                &out[end..]
            )
        } else {
            let at: Vec<usize> = at.iter().map(|i| start + i).collect();
            without_escapes(&out, &at, new, opts)
        };
    }
    out
}

/// `list`'s words in the markers, indents and spacing of `new`, the list as the writer says it.
/// None where a line of the one is not that line of the other.
fn laid_out(list: &str, new: &str) -> Option<String> {
    let (l, n) = (rows(list), rows(new));
    let mut out = String::with_capacity(new.len());
    for ((_, l), (above, n)) in l.iter().zip(&n) {
        if l.kind() != n.kind() {
            return None;
        }
        out.push_str(above);
        Row {
            words: l.words,
            ..*n
        }
        .write(&mut out);
    }
    (l.len() == n.len()).then_some(out)
}

/// `written` with a blank line above each item that CommonMark opens a list with right under
/// words only so.
fn spaced(written: &str) -> String {
    let mut out = String::with_capacity(written.len());
    let mut fenced = false;
    for line in written.split_inclusive('\n') {
        let row = Row::new(line);
        fenced ^= row.words.starts_with("```") || row.words.starts_with("~~~");
        if !fenced && row.cannot_follow_words() && !out.is_empty() {
            out.push_str(row.lead.trim_end_matches([' ', '\t']));
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

/// How CommonMark reads `text`: which list items, quotes, headings and code its words are in.
/// (A paragraph's own end is not said: Delupad's paragraphs are lines.)
fn outline(text: &str) -> String {
    use pulldown_cmark::Options as Ext;
    let ext = Ext::ENABLE_TABLES
        | Ext::ENABLE_TASKLISTS
        | Ext::ENABLE_STRIKETHROUGH
        | Ext::ENABLE_FOOTNOTES
        | Ext::ENABLE_MATH;
    let mut out = String::with_capacity(text.len());
    // Whether each list being read is numbered.
    let mut lists = vec![];
    for event in Parser::new_ext(text, ext) {
        let mark = match event {
            Event::Start(Tag::List(first)) => {
                lists.push(first.is_some());
                continue;
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                continue;
            }
            Event::Start(Tag::Item) if lists.last() == Some(&true) => "\u{1}n",
            Event::Start(Tag::Item) => "\u{1}b",
            Event::Start(Tag::BlockQuote(_)) => "\u{1}q",
            Event::Start(Tag::CodeBlock(_)) => "\u{1}c",
            Event::Start(Tag::Heading { level, .. }) => {
                out.push_str("\u{1}h");
                out.push(char::from(b'0' + level as u8));
                continue;
            }
            Event::End(
                TagEnd::Item | TagEnd::BlockQuote(_) | TagEnd::CodeBlock | TagEnd::Heading(_),
            ) => "\u{2}",
            Event::Rule => "\u{1}r",
            Event::TaskListMarker(true) => "\u{1}x",
            Event::TaskListMarker(false) => "\u{1}o",
            Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => {
                out.extend(s.chars().filter(|c| !c.is_whitespace()));
                continue;
            }
            _ => continue,
        };
        out.push_str(mark);
    }
    out
}

/// The file's body with the edit made in its own lines. `file` is the file's blocks as written
/// now, `pieces` the note's, `canonical` the note written fresh. None where the edit is more
/// than lines can take, or a reading of the result is not the note: the list is written as before.
pub(crate) fn save(
    layout: &delu_md::NoteLayout<'_>,
    file: &[DiskBlock],
    pieces: &[Piece],
    canonical: &str,
    opts: &Options,
) -> Option<String> {
    if !pieces
        .iter()
        .any(|p| p.list_group != 0 || p.text.starts_with('>'))
    {
        return None;
    }
    let body = body_of(layout);
    // (a picture to be written another way; a line ended by a lone CR)
    if file.iter().any(|b| b.0.ends_with('\0')) || body.split("\r\n").any(|s| s.contains('\r')) {
        return None;
    }
    // The blocks that changed, and the whole list they are in.
    let unchanged = |(o, n): &(&DiskBlock, &Piece)| o.0 == n.text && o.3 == n.list_group;
    let mut head = file.iter().zip(pieces).take_while(unchanged).count();
    let mut tail = (file[head..].iter().rev())
        .zip(pieces[head..].iter().rev())
        .take_while(unchanged)
        .count();
    while head > 0 && file[head - 1].3 != 0 {
        head -= 1;
    }
    while tail > 0 && file[file.len() - tail].3 != 0 {
        tail -= 1;
    }
    let (old, new) = (
        &file[head..file.len() - tail],
        &pieces[head..pieces.len() - tail],
    );
    let listed = |text: &str, group: u8| group != 0 || text.starts_with('>');
    if !old.iter().all(|b| listed(&b.0, b.3)) || !new.iter().all(|p| listed(&p.text, p.list_group))
    {
        return None;
    }
    let (first, last) = (old.first()?.1.0, old.last()?.1.1);
    if new.is_empty() {
        return None;
    }
    let offset =
        |line: usize| -> usize { body.split_inclusive('\n').take(line).map(str::len).sum() };
    let (start, end) = (offset(first), offset(last));
    let was = body.get(start..end)?;
    let eol = if was.contains("\r\n") {
        "\r\n"
    } else if was.contains('\n') {
        "\n"
    } else {
        front_eol(layout)
    };
    let old: Vec<&str> = old.iter().map(|b| b.0.as_str()).collect();
    // (ended as `joined` ends the new text, or a last line's trailing space would read as an edit)
    let old = format!("{}\n", old.join("\n").trim_end());
    // (without the gap above a list that is not first in the note)
    let new = joined(new);
    let new = new.trim_start_matches('\n');
    let says = |line: Option<&str>| line.is_some_and(|l| !Row::new(l).blank());
    // (words right under the last item would go on in a new one)
    if says(body[end..].lines().next()) && rows(new).len() != rows(was).len() {
        return None;
    }
    let whole = |list: &str| format!("{}{list}{}", &body[..start], &body[end..]);
    let read = |list: &String| reads_as(&whole(list), canonical, opts);
    // An edited line keeps the file's characters, or else is all as the writer says it; its new
    // ones have the escapes Delupad needs, or else all the writer gives them.
    let list = [true, false].into_iter().find_map(|own| {
        let (mut list, edits) = relined(&old, new, was, eol, own)?;
        // (the last line ends as the file's did)
        if !was.ends_with('\n') {
            list.truncate(list.trim_end_matches(['\n', '\r']).len());
        } else if !list.ends_with('\n') {
            list.push_str(eol);
        }
        let bare = least_typed(&list, &edits, new, was, opts);
        let all = (bare != list).then_some(list);
        [Some(bare), all].into_iter().flatten().find(read)
    })?;
    // (right under words, some items open no list)
    if says(body[..start].lines().last())
        && (list.lines().next()).is_some_and(|l| Row::new(l).cannot_follow_words())
    {
        return None;
    }
    // The strict reading says whether the layout is kept. It never picks between two ways to say
    // the words: it would take the one whose escapes make them words to other apps too.
    let placed = outline(&spaced(&list)) == outline(&spaced(&laid_out(&list, new)?));
    placed.then(|| whole(&list))
}

#[cfg(test)]
mod tests {
    use crate::editor::core::{Core, Pos, Selection};
    use crate::markdown::{Options, front_matter, list_lines_seam, parse_file, write_file_with};
    use crate::model::{Block, BlockId};
    use std::path::Path;

    /// `original` saved as the app saves it.
    fn save(original: &str, core: &Core) -> String {
        let opts = Options {
            base: Some(Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" })),
            original: Some(original),
            ..Default::default()
        };
        let out = write_file_with(&core.doc, front_matter(original).0, &opts);
        assert_eq!(out.refusal, None, "{original:?}");
        out.text
    }

    /// The first block that holds `word`, and the length of its words.
    fn holding(core: &Core, word: &str) -> (BlockId, usize) {
        fn find<'a>(bs: &'a [Block], word: &str) -> Option<&'a Block> {
            bs.iter().find_map(|b| {
                let holds = b
                    .text
                    .text
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == word);
                if holds {
                    Some(b)
                } else {
                    find(&b.children, word)
                }
            })
        }
        let b = find(&core.doc.blocks, word).unwrap_or_else(|| panic!("no block holds {word:?}"));
        (b.id, b.text.text.len())
    }

    fn after(core: &mut Core, word: &str) {
        let (id, len) = holding(core, word);
        core.break_coalescing();
        core.sel = Selection::caret(Pos::new(id, len));
    }

    fn type_after(core: &mut Core, word: &str) {
        after(core, word);
        core.insert_text(" new");
    }

    fn enter_after(core: &mut Core, word: &str) {
        after(core, word);
        core.enter();
        core.insert_text("new");
    }

    fn empty(core: &mut Core, word: &str) {
        let (id, len) = holding(core, word);
        core.break_coalescing();
        core.sel = Selection::caret(Pos::new(id, 0));
        core.sel.head = Pos::new(id, len);
        core.delete_selection();
    }

    /// `src` opened, edited and saved.
    fn saved(src: &str, edit: impl FnOnce(&mut Core)) -> String {
        let mut core = Core::new(parse_file(src, "t", None));
        edit(&mut core);
        save(src, &core)
    }

    /// As `saved`, with the list written as a save without the rule writes it.
    fn as_before(src: &str, edit: impl FnOnce(&mut Core)) -> String {
        list_lines_seam::OFF.set(true);
        let out = saved(src, edit);
        list_lines_seam::OFF.set(false);
        out
    }

    #[test]
    fn typing_in_an_item_keeps_every_other_byte() {
        let bullets = ["-", "*", "+", "- [ ]", "* [x]"]
            .into_iter()
            .flat_map(|mark| ["  ", "   ", "    ", "\t"].map(|pad| (mark, pad)));
        // (two spaces do not hold what is under a number)
        let numbers = ["1.", "1)"]
            .into_iter()
            .flat_map(|mark| ["   ", "    ", "\t"].map(|pad| (mark, pad)));
        for (mark, pad) in bullets.chain(numbers) {
            for gap in ["\n", "\n\n"] {
                let next = mark.replace('1', "2");
                let list = [
                    format!("{mark} one"),
                    format!("{pad}{mark} two"),
                    format!("{pad}{pad}{mark} three"),
                    format!("{next} four"),
                ]
                .join(gap)
                    + "\n";
                let quoted: String = list
                    .lines()
                    .map(|l| {
                        if l.is_empty() {
                            ">\n".into()
                        } else {
                            format!("> {l}\n")
                        }
                    })
                    .collect();
                // (in a quote a tab stops at the line's fourth column, too near to hold
                // what is under a number)
                let quotes = if pad == "\t" && mark.starts_with('1') {
                    vec![]
                } else {
                    vec![
                        format!("{quoted}\nafter\n"),
                        format!("> [!note] title\n{quoted}"),
                    ]
                };
                let plain = [
                    format!("intro\n\n{list}\nafter\n"),
                    list.replace('\n', "\r\n"),
                    list.trim_end().to_string(),
                ];
                for src in plain.into_iter().chain(quotes) {
                    for word in ["one", "two", "three", "four"] {
                        let out = saved(&src, |c| type_after(c, word));
                        let want = src.replacen(word, &format!("{word} new"), 1);
                        assert_eq!(out, want, "{src:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_tick_changes_only_its_box() {
        let src = "* [ ] one\n  * [X] two\n  * [ ] three\n";
        let tick = |c: &mut Core| {
            let id = holding(c, "three").0;
            c.toggle_todo(id);
        };
        assert_eq!(saved(src, tick), "* [ ] one\n  * [X] two\n  * [x] three\n");
    }

    #[test]
    fn enter_takes_the_shape_of_the_item_beside_it() {
        assert_eq!(
            saved("* one\n  + two\n  + three\n* four\n", |c| enter_after(
                c, "two"
            )),
            "* one\n  + two\n  + new\n  + three\n* four\n"
        );
        // Loose, in a quote: as far apart as the items beside it.
        assert_eq!(
            saved("> - a\n>\n> - b\n>\n> - c\n", |c| enter_after(c, "b")),
            "> - a\n>\n> - b\n>\n> - new\n>\n> - c\n"
        );
        // One item a level further in takes the shape of those there.
        assert_eq!(
            saved("- one\n  * two\n- three\n- four\n", |c| {
                after(c, "three");
                c.indent();
            }),
            "- one\n  * two\n  * three\n- four\n"
        );
    }

    #[test]
    fn a_new_item_counts_the_numbers_on() {
        assert_eq!(
            saved("1) one\n2) two\n3) three\n", |c| enter_after(c, "one")),
            "1) one\n2) new\n3) two\n4) three\n"
        );
    }

    #[test]
    fn a_list_of_only_ones_stays_so() {
        assert_eq!(
            saved("1. one\n1. two\n", |c| enter_after(c, "one")),
            "1. one\n1. new\n1. two\n"
        );
    }

    #[test]
    fn nine_to_ten_with_a_quote_inside_is_written_new() {
        let src = "1. one\n2. two\n3. three\n4. four\n5. five\n6. six\n7. seven\n8. eight\n9. nine\n   > quoted words\n";
        let out = saved(src, |c| enter_after(c, "one"));
        assert_eq!(out, as_before(src, |c| enter_after(c, "one")));
        // (three spaces no longer hold the quote under "10.")
        assert!(!out.contains("10. nine\n   >"), "{out:?}");
    }

    #[test]
    fn an_emptied_item_keeps_what_it_holds() {
        assert_eq!(
            saved("- alpha\n\n  more words\n\n- beta\n", |c| empty(c, "alpha")),
            "- \n  more words\n\n- beta\n"
        );
        assert_eq!(
            saved("* alpha\n\n  * child\n\n* beta\n", |c| empty(c, "alpha")),
            "* \n  * child\n\n* beta\n"
        );
    }

    /// The blank line that keeps the words above an emptied item from being a heading is written
    /// where the writer has one, and nowhere else: Undo could not tell it from the author's.
    #[test]
    fn an_emptied_sub_item_gets_a_blank_line_only_under_a_paragraph() {
        assert_eq!(
            saved("* one\n  * two\n", |c| empty(c, "two")),
            "* one\n  * \n"
        );
        assert_eq!(
            saved("- one\n\n  more\n  - two\n", |c| empty(c, "two")),
            "- one\n\n  more\n\n  - \n"
        );
        assert_eq!(
            saved("- one\n1. two\n", |c| empty(c, "two")),
            "- one\n1. \n"
        );
    }

    #[test]
    fn an_item_moved_past_another_is_written_new() {
        let src = "- a\n  * b\n  + c\n";
        let down = |c: &mut Core| {
            after(c, "b");
            c.move_lines(true);
        };
        let out = saved(src, down);
        assert_eq!(out, as_before(src, down));
        assert_ne!(out, "- a\n  * c\n  + b\n");
    }

    #[test]
    fn a_list_right_above_other_text_gets_no_new_item() {
        let src = "* one\n* two\nafter\n";
        let out = saved(src, |c| enter_after(c, "two"));
        assert_eq!(out, as_before(src, |c| enter_after(c, "two")));
        assert_ne!(out, "* one\n* two\n* new\nafter\n");
    }

    #[test]
    fn an_emptied_item_right_under_words_is_written_new() {
        let src = "words\n* one\n  * sub\n* two\n";
        let out = saved(src, |c| empty(c, "one"));
        assert_eq!(out, as_before(src, |c| empty(c, "one")));
        assert_ne!(out, "words\n* \n  * sub\n* two\n");
    }

    #[test]
    fn two_new_items_at_once_are_written_new() {
        let src = "- a\n  * b\n- c\n";
        let twice = |c: &mut Core| {
            enter_after(c, "b");
            c.enter();
            c.insert_text("more");
        };
        let out = saved(src, twice);
        assert_eq!(out, as_before(src, twice));
        assert_ne!(out, "- a\n  * b\n  * new\n  * more\n- c\n");
    }

    #[test]
    fn a_new_line_loses_the_escapes_it_does_not_need() {
        let retype = |c: &mut Core| {
            empty(c, "one");
            c.insert_text("1. five");
        };
        assert_eq!(saved("* [ ] one\n", retype), "* [ ] 1. five\n");
    }

    #[test]
    fn a_new_line_in_an_item_that_is_no_item_is_written_new() {
        let src = "+ *w1*\n\n\t| w4 | w5 |\n\t|---|---|\n\t| w6 | w7 |\n\t+ w8\n+ w9\n";
        let back = |c: &mut Core| {
            after(c, "w8");
            c.sel.head.offset = 0;
            c.sel.anchor = c.sel.head;
            c.backspace();
        };
        assert_eq!(saved(src, back), as_before(src, back));
    }

    #[test]
    fn a_file_whose_lines_do_not_pair_is_written_new() {
        // (the writer says the first item on two lines)
        let src = "- <br>one\n- two\n";
        let edit = |c: &mut Core| type_after(c, "two");
        assert_eq!(saved(src, edit), as_before(src, edit));
    }

    #[test]
    fn a_list_under_other_text_gains_no_backslash() {
        for (src, line) in [
            ("# H\n\n- a [draft] note\n- two\n", "- a [draft] note"),
            ("# H\n\n- snake_case note\n- two\n", "- snake_case note"),
            ("# H\n\n* r [s][jp] note\n\n[jp]: u\n", "* r [s][jp] note"),
            ("> words\n>\n> - 2 * 3 note\n", "> - 2 * 3 note"),
        ] {
            let want = src.replacen(line, &format!("{line} new"), 1);
            assert_eq!(saved(src, |c| type_after(c, "note")), want);
        }
    }

    #[test]
    fn a_heading_in_an_item_stays_a_heading() {
        for (src, word) in [("- # Title\n", "Title"), ("- ~old~\n", "old")] {
            let want = format!("{} new\n", src.trim_end());
            assert_eq!(saved(src, |c| type_after(c, word)), want);
        }
    }

    #[test]
    fn a_ticked_item_keeps_its_link() {
        let tick = |c: &mut Core| {
            let id = holding(c, "see").0;
            c.toggle_todo(id);
        };
        assert_eq!(
            saved("- [ ] see <http://x.y>\n  - <a@b.c>\n", tick),
            "- [x] see <http://x.y>\n  - <a@b.c>\n"
        );
    }

    /// Bold, escapes and entities the file spells its own way, on the line that is edited.
    #[test]
    fn an_edited_line_keeps_its_own_characters() {
        let line = r"* [ ] __bold__ \<b> [x] a &amp; b";
        for (at, want) in [
            ("bold", r"* [ ] __bold__ \<b> [x] a &amp; b new"),
            ("tick", r"* [x] __bold__ \<b> [x] a &amp; b"),
        ] {
            let src = format!("words\n\n{line}\n  * two\n");
            let out = saved(&src, |c| {
                if at == "tick" {
                    let id = holding(c, "bold").0;
                    c.toggle_todo(id);
                } else {
                    type_after(c, at);
                }
            });
            assert_eq!(out, src.replacen(line, want, 1));
        }
    }

    #[test]
    fn new_words_take_only_the_escapes_they_need() {
        let typed = |c: &mut Core| {
            after(c, "one");
            c.insert_text(" [x] a_b 2 * 3 *c*");
        };
        let out = saved("# H\n\n* one\n  * two\n", typed);
        assert_eq!(out, "# H\n\n* one [x] a_b 2 * 3 *c\\*\n  * two\n");
    }

    #[test]
    fn undo_after_a_save_gives_the_bytes_back() {
        let src = "# H\n\n* __one__ [draft] \\<b> word\n   * two\n* three\n";
        let edits: [fn(&mut Core); 3] = [
            |c| type_after(c, "one"),
            |c| {
                let (id, _) = holding(c, "one");
                c.break_coalescing();
                c.sel = Selection::caret(Pos::new(id, 4));
                c.enter();
            },
            |c| enter_after(c, "three"),
        ];
        for edit in edits {
            let mut core = Core::new(parse_file(src, "t", None));
            edit(&mut core);
            let file = save(src, &core);
            assert_ne!(file, src);
            while core.undo() {}
            assert_eq!(save(&file, &core), src, "{file:?}");
        }
    }

    /// `[X]` emptied of its words and given them back; the one space before a block id.
    #[test]
    fn an_emptied_item_given_its_words_back_is_as_it_was() {
        for (src, word) in [
            ("# H\n\n+ [X] one\n+ two\n", "one"),
            ("+ one ^id\n+ two\n", "one"),
            ("+ one\n   + two\n+ three\n", "two"),
        ] {
            let mut core = Core::new(parse_file(src, "t", None));
            empty(&mut core, word);
            let file = save(src, &core);
            assert!(core.undo());
            assert_eq!(save(&file, &core), src, "{file:?}");
        }
    }

    /// An escape the author wrote before words that would open a list, moved to an item's start.
    #[test]
    fn a_moved_line_keeps_the_escape_the_file_gave_it() {
        let src = "- one\\\n  \\- two\n- four\n";
        let up = |c: &mut Core| {
            after(c, "two");
            c.move_lines(false);
        };
        assert!(saved(src, up).starts_with("- \\- two\\\n"));
    }

    #[test]
    fn an_item_made_a_to_do_and_back_keeps_its_bullet() {
        let src = "- a\n- b\n\n\n* c\n  + d\n";
        let mut core = Core::new(parse_file(src, "t", None));
        let id = holding(&core, "c").0;
        core.turn_into(&[id], crate::model::BlockKind::Todo { done: false });
        let file = save(src, &core);
        assert_eq!(file, src.replace("* c", "* [ ] c"));
        assert!(core.undo());
        assert_eq!(save(&file, &core), src);
    }

    #[test]
    fn a_list_counts_on_beside_a_list_of_only_ones() {
        assert_eq!(
            saved("1. a\n2. b\n   1. x\n   1. y\n3. c\n", |c| enter_after(
                c, "a"
            )),
            "1. a\n2. new\n3. b\n   1. x\n   1. y\n4. c\n"
        );
    }

    #[test]
    fn a_two_space_break_stays() {
        assert_eq!(
            saved("* one  \n  more\n* two\n", |c| type_after(c, "one")),
            "* one new  \n  more\n* two\n"
        );
    }

    #[test]
    fn a_line_that_was_not_edited_keeps_its_escapes_and_spaces() {
        // (a to-do's words need no escape here, but the file wrote one)
        let src = "* [x] 1\\. one\n* two\n* [X] \n";
        assert_eq!(
            saved(src, |c| empty(c, "two")),
            "* [x] 1\\. one\n* \n* [X] \n"
        );
    }

    #[test]
    fn a_list_other_apps_misread_is_written_new() {
        // Six spaces: other apps read "- two" as more of the words above.
        let src = "* one\n      * two\n";
        let out = saved(src, |c| type_after(c, "one"));
        assert_eq!(out, as_before(src, |c| type_after(c, "one")));
        assert_ne!(out, "* one new\n      * two\n");
    }
}
