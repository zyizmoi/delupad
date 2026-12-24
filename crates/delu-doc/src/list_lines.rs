//! A save that changes only the words of a list, a tick, or one plain item keeps every other byte
//! of the list (docs/spec/list-saves.md).
//!
//! Three texts are compared: the file's lines, the list as the writer says it before the edit, and
//! the same after it. The file's lines pair one to one with the writer's, and only the edit is made
//! in them. The result is kept only where both readings agree: Delupad reads the whole file as the
//! note, and a strict CommonMark reading of the list is that of the list written fresh. Every other
//! edit is left to the writer as before (`markdown::write_file_with_layout`).

use crate::markdown::{
    DiskBlock, Options, Piece, body_of, front_eol, joined, least_escaped, reads_as,
};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::collections::HashSet;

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

/// `was` (the file's lines of a list) with the edit between `old` and `new` (the list as the
/// writer says it before and after): new words and ticks in their item's own line, and one plain
/// item more, fewer or at another level, in the shape of the item beside it. None for any other
/// edit, or where the file's lines do not pair with `old`'s.
fn relined(old: &str, new: &str, was: &str, eol: &str) -> Option<String> {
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
    let stay = if gone.iter().zip(come).all(|(o, n)| o.1.beside(&n.1)) {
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
    // Whether the file counts its items as the writer does (`1. 1. 1.` does not).
    let counts = o.iter().zip(&w).all(|(o, w)| o.1.number() == w.1.number());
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
    let mut ended = true;
    for (at, (_, new)) in n.iter().enumerate() {
        let own = from(at);
        let (above, mut row) = match own {
            Some(i) => (w[i].0.as_str(), w[i].1),
            None => {
                let (up, down) = (beside(at, true), beside(at, false));
                let row = w[up.or(down)?].1;
                // As far apart as the items beside it are.
                let above = down.or(up.filter(|&i| {
                    (o[..i].iter().rev())
                        .find(|k| k.1.lead.len() <= o[i].1.lead.len())
                        .is_some_and(|k| k.1.beside(&o[i].1))
                }));
                (above.map_or("", |i| w[i].0.as_str()), Row { eol, ..row })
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
        // (one without words right under its parent's words is no item without a blank line)
        let apart = new.bare()
            && edited(at)
            && up.is_some_and(|up| !up.words.is_empty() && up.lead.len() < new.lead.len());
        if apart && above.is_empty() {
            out.push_str(row.lead.trim_end_matches([' ', '\t']));
            out.push_str(eol);
        } else if !out.is_empty() && !held {
            out.push_str(above);
        }
        let number;
        if counts && row.number() != new.number() {
            number = format!("{}{}", new.number(), &row.mark[row.number().len()..]);
            row.mark = &number;
        }
        let words;
        if edited(at) {
            // (two spaces at a line's end are a line break to other apps)
            let end = &row.words[row.words.trim_end_matches(' ').len()..];
            row.words = new.words;
            if own.is_some()
                && end.len() >= 2
                && !new.words.is_empty()
                && !new.words.ends_with([' ', '\\'])
            {
                words = format!("{}{end}", new.words);
                row.words = &words;
            }
            if own.is_none_or(|i| o[i].1.tick != new.tick) {
                row.tick = new.tick;
            }
            if row.words.is_empty() {
                row.tick = row.tick.trim_end();
            } else if !row.mark.is_empty() && !row.mark.ends_with([' ', '\t']) {
                return None;
            }
        }
        row.write(&mut out);
        ended = !row.eol.is_empty();
    }
    Some(out)
}

/// `written` with a blank line above each item that CommonMark opens a list with right under
/// words only so.
fn spaced(written: &str) -> String {
    let mut out = String::with_capacity(written.len());
    let mut fenced = false;
    for line in written.split_inclusive('\n') {
        let row = Row::new(line);
        fenced ^= row.words.starts_with("```");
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
    let new = joined(new);
    let mut list = relined(&old, &new, was, eol)?;
    // (the last line ends as the file's did)
    if !was.ends_with('\n') {
        list.truncate(list.trim_end_matches(['\n', '\r']).len());
    } else if !list.ends_with('\n') {
        list.push_str(eol);
    }
    let says = |line: Option<&str>| line.is_some_and(|l| !Row::new(l).blank());
    // (words right under the last item would go on in a new one)
    if says(body[end..].lines().next()) && rows(&list).len() != rows(was).len() {
        return None;
    }
    // (and right above the first, some items open no list)
    if says(body[..start].lines().last())
        && (list.lines().next()).is_some_and(|l| Row::new(l).cannot_follow_words())
    {
        return None;
    }
    let mut bare = least_escaped(&list, &new, was, opts);
    // (only lines written new may lose escapes: the file's own stay as they are)
    if bare != list {
        let file_lines: HashSet<&str> = was.split_inclusive('\n').collect();
        bare = (list.split_inclusive('\n'))
            .zip(bare.split_inclusive('\n'))
            .map(|(line, bare)| {
                if file_lines.contains(line) {
                    line
                } else {
                    bare
                }
            })
            .collect();
    }
    let meant = outline(&spaced(&new));
    let bare = (bare != list).then_some(bare);
    bare.into_iter().chain([list]).find_map(|list| {
        let whole = format!("{}{list}{}", &body[..start], &body[end..]);
        (outline(&list) == meant && reads_as(&whole, canonical, opts)).then_some(whole)
    })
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

    #[test]
    fn an_empty_first_sub_item_is_no_heading() {
        assert_eq!(
            saved("* one\n  * two\n", |c| empty(c, "two")),
            "* one\n\n  * \n"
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
