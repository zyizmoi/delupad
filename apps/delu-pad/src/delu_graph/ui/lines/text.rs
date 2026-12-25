//! What the lines page shows of a note: its paragraphs as plain text, the words each line starts
//! or ends at, and which part of the note is worth showing round them. Nothing here draws.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use delu_graph::Evidence;
use delu_md::BlockKind;

use crate::delu_reader::anchor;

/// How a paragraph is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Body,
    Heading,
    Bullet,
    Number(u32),
    Todo(bool),
    Quote,
}

/// One paragraph, heading or list item: its words, and where it stands in the note's Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Para {
    pub(crate) look: Look,
    pub(crate) text: String,
    at: Range<usize>,
}

/// A part of a note as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    /// Some of paragraph `para`; `pre` and `cut` when words before or after it are left out.
    Words {
        para: usize,
        range: Range<usize>,
        pre: bool,
        cut: bool,
    },
    /// This many paragraphs are left out here.
    Fold(usize),
}

/// Words of one paragraph, as bytes of its text.
pub(crate) type Hit = (usize, Range<usize>);

/// A passage is shown with about this many characters of its paragraph.
const ROUND: usize = 250;
/// A note this short is shown whole.
const WHOLE: usize = 700;
/// The opening of a note whose title is all a line stands on.
const OPENING: (usize, usize) = (170, 150);

/// The note's paragraphs. Pictures, tables, code and rules are left out, and so is a first
/// heading that only repeats `title`.
pub(crate) fn paras(src: &str, title: &str) -> Vec<Para> {
    let doc = delu_md::parse(src);
    let mut out: Vec<Para> = Vec::new();
    let mut add = |look, text: &str, at: Range<usize>| {
        // one line for the reader; same length, so a place in it stays a place
        let text = text.replace('\n', " ");
        if !text.trim().is_empty() {
            out.push(Para { look, text, at });
        }
    };
    for b in doc.blocks().iter().filter(|b| !b.is_id_line) {
        match &b.kind {
            BlockKind::Heading { .. } => add(Look::Heading, &b.text, b.range.clone()),
            BlockKind::Paragraph => {
                let raw = b.slice(src).unwrap_or_default().trim();
                let picture =
                    raw.starts_with("![") && raw.ends_with([')', ']']) && !raw.contains('\n');
                if !picture {
                    add(Look::Body, &b.text, b.range.clone());
                }
            }
            BlockKind::Quote | BlockKind::Callout { .. } => {
                add(Look::Quote, &b.text, b.range.clone());
            }
            BlockKind::List { ordered, items } => {
                let mut n = 0;
                for (i, item) in items.iter().enumerate() {
                    if item.depth == 0 {
                        n += 1;
                    }
                    let look = match item.task {
                        Some(done) => Look::Todo(done),
                        None if *ordered && item.depth == 0 => Look::Number(n),
                        None => Look::Bullet,
                    };
                    // an item's range holds the items under it: it ends where the next begins
                    let end = items.get(i + 1).map_or(item.range.end, |next| {
                        next.range.start.min(item.range.end).max(item.range.start)
                    });
                    add(look, &item.text, item.range.start..end);
                }
            }
            _ => {}
        }
    }
    if let Some(p) = out.first()
        && p.look == Look::Heading
        && p.text.trim().eq_ignore_ascii_case(title.trim())
    {
        out.remove(0);
    }
    out
}

/// Where the words of `ev` stand among `paras`; more than one place when they run on over a
/// paragraph's end. Empty when they are in no paragraph that is shown.
pub(crate) fn find(src: &str, paras: &[Para], ev: &Evidence) -> Vec<Hit> {
    let byte = |char: usize| src.char_indices().nth(char).map_or(src.len(), |c| c.0);
    let at = byte(ev.anchor.start)..byte(ev.anchor.end);
    // the paragraphs the quote is written in; all of them when the note has changed under it
    let inside: Vec<usize> = (0..paras.len())
        .filter(|&i| paras[i].at.start < at.end.max(at.start + 1) && at.start < paras[i].at.end)
        .collect();
    let all: Vec<usize> = (0..paras.len()).collect();
    let link = delu_md::links(&ev.anchor.exact).into_iter().next();
    let mut needles: Vec<String> = Vec::new();
    if let Some(l) = &link {
        needles.extend(l.alias.clone());
        if let Some(h) = &l.heading {
            needles.push(format!("{}#{h}", l.target));
        }
        // `[words](note.md)` reads as its words
        if let Some((words, _)) = ev
            .anchor
            .exact
            .trim_start_matches('!')
            .strip_prefix('[')
            .filter(|t| !t.starts_with('['))
            .and_then(|t| t.split_once("]("))
        {
            needles.push(words.to_owned());
        }
        needles.push(l.target.clone());
    }
    needles.push(ev.anchor.exact.replace('\n', " "));
    for among in [&inside, &all] {
        let texts: Vec<&str> = among.iter().map(|&i| paras[i].text.as_str()).collect();
        for needle in needles.iter().filter(|n| !n.trim().is_empty()) {
            // the words of a link are short and may stand elsewhere: only where it is written
            if link.is_some() && among.len() != inside.len() {
                break;
            }
            if let Some((_, found)) =
                anchor::locate_multi(&texts, needle.trim(), &ev.anchor.prefix, &ev.anchor.suffix)
            {
                return found.into_iter().map(|(i, r)| (among[i], r)).collect();
            }
        }
    }
    Vec::new()
}

/// The places a sentence starts, and the end.
fn sentences(s: &str) -> Vec<usize> {
    let mut out = vec![0];
    let mut chars = s.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        let mut end = i + ch.len_utf8();
        if matches!(ch, '\u{3002}' | '\u{ff01}' | '\u{ff1f}') {
            out.push(end);
            continue;
        }
        if !matches!(ch, '.' | '!' | '?') {
            continue;
        }
        if let Some((j, q)) =
            chars.next_if(|(_, q)| matches!(q, '"' | '\u{201d}' | '\u{2019}' | ')'))
        {
            end = j + q.len_utf8();
        }
        let mut space = false;
        while let Some((j, w)) = chars.next_if(|(_, w)| w.is_whitespace()) {
            end = j + w.len_utf8();
            space = true;
        }
        if space {
            out.push(end);
        }
    }
    if out.last() != Some(&s.len()) {
        out.push(s.len());
    }
    out
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Whole sentences of `s` round `hit`, about [`ROUND`] characters of them.
fn around(s: &str, hit: &Range<usize>) -> Range<usize> {
    if chars(s) <= ROUND {
        return 0..s.len();
    }
    let c = sentences(s);
    let mut i = c.iter().rposition(|x| *x <= hit.start).unwrap_or(0);
    let mut j = c.iter().position(|x| *x >= hit.end).unwrap_or(c.len() - 1);
    loop {
        let up = (i > 0).then(|| chars(&s[c[i - 1]..c[j]]));
        let down = (j + 1 < c.len()).then(|| chars(&s[c[i]..c[j + 1]]));
        match (up, down) {
            (Some(u), d) if u <= ROUND && d.is_none_or(|d| u <= d) => i -= 1,
            (_, Some(d)) if d <= ROUND => j += 1,
            _ => break,
        }
    }
    c[i]..c[i] + s[c[i]..c[j]].trim_end().len()
}

/// The first words of a note, cut at a word.
fn opening(paras: &[Para]) -> Vec<Part> {
    let Some(para) = paras.iter().position(|p| p.look != Look::Heading) else {
        return Vec::new();
    };
    let s = &paras[para].text;
    let (all, most) = OPENING;
    if chars(s) <= all {
        return vec![Part::Words {
            para,
            range: 0..s.len(),
            pre: false,
            cut: false,
        }];
    }
    let end = s.char_indices().nth(most).map_or(s.len(), |c| c.0);
    let end = s[..end].rfind(' ').unwrap_or(end);
    let end = s[..end]
        .trim_end_matches([' ', '.', ',', ';', ':', '\u{2013}', '\u{2014}', '-'])
        .len();
    vec![Part::Words {
        para,
        range: 0..end,
        pre: false,
        cut: true,
    }]
}

/// The parts of a related note: each passage in its sentences, a short neighbour of a short one,
/// and how much is left out between them. With no passage, the note's opening.
pub(crate) fn excerpt(paras: &[Para], hits: &[Hit]) -> Vec<Part> {
    let mut at: BTreeMap<usize, Range<usize>> = BTreeMap::new();
    for (p, r) in hits {
        at.entry(*p)
            .and_modify(|o| *o = o.start.min(r.start)..o.end.max(r.end))
            .or_insert_with(|| r.clone());
    }
    if at.is_empty() {
        return opening(paras);
    }
    let mut show: BTreeMap<usize, Range<usize>> = BTreeMap::new();
    for (&p, r) in &at {
        let text = &paras[p].text;
        let shown = around(text, r);
        let next = paras.get(p + 1).filter(|_| !at.contains_key(&(p + 1)));
        if paras[p].look == Look::Heading {
            if let Some(next) = next {
                show.insert(p + 1, around(&next.text, &(0..0)));
            }
        } else if chars(&text[shown.clone()]) < 80 {
            for near in [p.checked_sub(1), Some(p + 1)].into_iter().flatten() {
                if let Some(q) = paras.get(near)
                    && q.look != Look::Heading
                    && !at.contains_key(&near)
                    && chars(&q.text) < 150
                {
                    show.insert(near, 0..q.text.len());
                }
            }
        }
        show.insert(p, shown);
    }
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    for (para, range) in show {
        if let Some(last) = last
            && para > last + 1
        {
            out.push(Part::Fold(para - last - 1));
        }
        last = Some(para);
        out.push(Part::Words {
            pre: range.start > 0,
            cut: range.end < paras[para].text.len(),
            para,
            range,
        });
    }
    out
}

/// The parts of the held note: its opening and every paragraph a line stands in, whole, with the
/// heading over it; the rest folds. A short note is shown whole.
pub(crate) fn whole(paras: &[Para], hits: &[Hit]) -> Vec<Part> {
    let mut keep: BTreeSet<usize> = BTreeSet::new();
    if paras.iter().map(|p| chars(&p.text)).sum::<usize>() <= WHOLE {
        keep.extend(0..paras.len());
    } else {
        keep.insert(
            paras
                .iter()
                .position(|p| p.look != Look::Heading)
                .unwrap_or(0),
        );
        for &(p, _) in hits {
            keep.insert(p);
            if let Some(over) = p.checked_sub(1)
                && paras[over].look == Look::Heading
            {
                keep.insert(over);
            }
        }
    }
    let all = |para: usize| Part::Words {
        para,
        range: 0..paras[para].text.len(),
        pre: false,
        cut: false,
    };
    let mut out = Vec::new();
    let mut from = 0;
    for para in keep.iter().copied().chain([paras.len()]) {
        match para.saturating_sub(from) {
            0 => {}
            // folding one short paragraph would hide it behind a line as tall
            1 if para < paras.len() && chars(&paras[from].text) < 120 => out.push(all(from)),
            n => out.push(Part::Fold(n)),
        }
        if para < paras.len() {
            out.push(all(para));
        }
        from = para + 1;
    }
    out
}

/// The one line of text a row of the list shows: the words the line stands on with a little before
/// them, else the note's opening.
pub(crate) fn row(paras: &[Para], hit: Option<&Hit>, room: usize) -> Option<Part> {
    let Some((para, r)) = hit else {
        return opening(paras).into_iter().next();
    };
    let s = &paras.get(*para)?.text;
    let words = chars(s.get(r.clone())?);
    let before = room.saturating_sub(words).min(24);
    let sentence = sentences(s)
        .into_iter()
        .rfind(|c| *c <= r.start)
        .unwrap_or(0);
    let start = if chars(&s[sentence..r.start]) <= room.saturating_sub(words) {
        sentence
    } else {
        // from a word's start, near enough that the words themselves are still in the line
        let from = s[..r.start]
            .char_indices()
            .rev()
            .nth(before.max(1) - 1)
            .map_or(0, |c| c.0);
        s[from..r.start].find(' ').map_or(r.start, |i| from + i + 1)
    };
    let end = s[start..]
        .char_indices()
        .nth(110)
        .map_or(s.len(), |c| start + c.0)
        .max(r.end);
    Some(Part::Words {
        para: *para,
        range: start..end,
        pre: start > 0,
        cut: end < s.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_graph::NoteKey;

    fn quote(src: &str, words: &str) -> Evidence {
        let start = src[..src.find(words).unwrap()].chars().count();
        Evidence {
            note: NoteKey::new("a.md").unwrap(),
            block: 0,
            anchor: delu_annot::Anchor::from_range(src, start, start + words.chars().count()),
            cut: false,
        }
    }

    fn words(paras: &[Para], hits: &[Hit]) -> Vec<String> {
        hits.iter()
            .map(|(p, r)| paras[*p].text[r.clone()].to_owned())
            .collect()
    }

    #[test]
    fn a_note_is_its_words_without_pictures_tables_and_its_own_title() {
        let src = "# Trees\n\nShade first.\n\n![A street](tree.png)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n1. one\n2. two\n\n- [x] done\n\n> said\n";
        let got: Vec<(Look, String)> = paras(src, "trees")
            .into_iter()
            .map(|p| (p.look, p.text))
            .collect();
        assert_eq!(
            got,
            [
                (Look::Body, "Shade first.".to_owned()),
                (Look::Number(1), "one".to_owned()),
                (Look::Number(2), "two".to_owned()),
                (Look::Todo(true), "done".to_owned()),
                (Look::Quote, "said".to_owned()),
            ]
        );
    }

    /// Each kind of link is found by the words a reader sees, in the paragraph it is written in,
    /// though the same word stands in an earlier one.
    #[test]
    fn a_link_is_found_by_the_words_it_shows() {
        let src = "Parking is a caf\u{e9} word.\n\nSee [[Parking]] here.\n\nAnd [[Parking|that note]].\n\nOr [this one](Parking.md).\n";
        let p = paras(src, "");
        for (raw, para, shown) in [
            ("[[Parking]]", 1, "Parking"),
            ("[[Parking|that note]]", 2, "that note"),
            ("[this one](Parking.md)", 3, "this one"),
        ] {
            let hits = find(src, &p, &quote(src, raw));
            assert_eq!(words(&p, &hits), [shown], "{raw}");
            assert_eq!(hits[0].0, para, "{raw}");
        }
    }

    #[test]
    fn a_quote_is_found_across_marks_lines_and_paragraphs() {
        let src = "The **bill** is\npaid by all.\n\nNot by the few.\n";
        let p = paras(src, "");
        let ev = |exact: &str| {
            let mut e = quote(src, "The");
            exact.clone_into(&mut e.anchor.exact);
            e
        };
        assert_eq!(
            words(&p, &find(src, &p, &ev("is\npaid by"))),
            ["is paid by"]
        );
        assert_eq!(
            words(&p, &find(src, &p, &ev("paid by all. Not by the few."))),
            ["paid by all.", "Not by the few."]
        );
        assert_eq!(
            find(
                src,
                &p,
                &ev("Nothing like it stands in this note at all, no.")
            ),
            []
        );
    }

    fn many(n: usize) -> Vec<Para> {
        let src: String = (0..n)
            .map(|i| {
                format!(
                    "Paragraph {i} has a sentence of its own. {}\n\n",
                    "More words follow it here. ".repeat(12)
                )
            })
            .collect();
        paras(&src, "")
    }

    #[test]
    fn a_long_paragraph_is_cut_to_the_sentences_round_the_words() {
        let p = many(1);
        let at = p[0].text.find("More words").unwrap() + 27 * 5;
        let parts = excerpt(&p, &[(0, at..at + 10)]);
        let [
            Part::Words {
                range, pre, cut, ..
            },
        ] = &parts[..]
        else {
            panic!("{parts:?}")
        };
        assert!(*pre && *cut && range.start <= at && range.end >= at + 10);
        let shown = &p[0].text[range.clone()];
        assert!(shown.starts_with("More") && shown.ends_with('.'), "{shown}");
        assert!(chars(shown) <= ROUND);
    }

    #[test]
    fn the_held_note_keeps_its_opening_and_every_paragraph_with_a_line() {
        let p = many(9);
        let parts = whole(&p, &[(4, 0..5), (5, 0..5)]);
        let shape: Vec<i32> = parts
            .iter()
            .map(|x| match x {
                Part::Words { para, .. } => *para as i32,
                Part::Fold(n) => -(*n as i32),
            })
            .collect();
        assert_eq!(shape, [0, -3, 4, 5, -3]);
        // a short note is there whole
        let short = paras("One.\n\nTwo.\n\nThree.\n", "");
        assert!(
            !whole(&short, &[])
                .iter()
                .any(|x| matches!(x, Part::Fold(_)))
        );
        assert_eq!(whole(&[], &[]), []);
    }

    #[test]
    fn a_note_with_no_passage_shows_its_opening_cut_at_a_word() {
        let p = many(2);
        let parts = excerpt(&p, &[]);
        let [
            Part::Words {
                para: 0,
                range,
                cut: true,
                ..
            },
        ] = &parts[..]
        else {
            panic!("{parts:?}")
        };
        let shown = &p[0].text[range.clone()];
        assert!(
            chars(shown) <= 150 && p[0].text[range.end..].starts_with(['.', ' ']),
            "{shown}"
        );
        assert_eq!(excerpt(&[], &[]), []);
    }

    #[test]
    fn a_row_shows_the_words_themselves_near_its_start() {
        let p = many(1);
        let at = p[0].text.rfind("follow").unwrap();
        let Some(Part::Words {
            range, pre: true, ..
        }) = row(&p, Some(&(0, at..at + 6)), 47)
        else {
            panic!()
        };
        assert!(range.start <= at && chars(&p[0].text[range.start..at]) <= 47);
        assert!(range.end >= at + 6);
        assert!(p[0].text[..range.start].ends_with(' '));
        // non-ASCII text is cut on whole characters
        let p = paras(&"\u{4f60}\u{597d}\u{3002}".repeat(200), "");
        assert!(row(&p, Some(&(0, 900..903)), 47).is_some());
        assert!(!excerpt(&p, &[(0, 900..903)]).is_empty());
    }
}
