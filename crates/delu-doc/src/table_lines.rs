//! An edited table keeps the file's bytes for every cell nobody edited.
//!
//! The model knows less than the file: a picture there has no title, class or percentage width,
//! and words may be spelled another way. So a table written again takes each cell from the file
//! wherever the writer says the same for the file's cell as for the note's, and each line of an
//! edited cell likewise. Rows and columns may have been added, moved or deleted: they are paired
//! by what their cells say, then by place. The caller keeps the result only where it reads back as
//! the table the writer wrote.

use crate::paste::{cell_lines, row_parts, table_cells};
use std::collections::HashMap;

/// A block of the file that may hold tables: its lines as they are (`\n` between them), and what
/// the writer says for that block.
pub(crate) struct Source {
    pub raw: String,
    pub written: String,
}

/// One row of a table as its line has it.
struct Row<'a> {
    /// Quote marks and indentation before the row.
    prefix: &'a str,
    open: &'a str,
    /// The text between the bars, padding and all.
    cells: Vec<&'a str>,
    close: &'a str,
}

impl<'a> Row<'a> {
    fn new(line: &'a str) -> Self {
        let at = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
        let (prefix, rest) = line.split_at(at);
        let (open, cells, close) = row_parts(rest);
        Row {
            prefix,
            open,
            cells,
            close,
        }
    }

    /// What cell `k` holds, without the padding.
    fn words(&self, k: usize) -> &'a str {
        self.cells.get(k).map_or("", |c| c.trim())
    }
}

/// The header, the alignment row and the other rows of one table, as line numbers of its text.
struct Found {
    head: usize,
    end: usize,
}

/// The tables of `lines`: a row with a bar, an alignment row of as many cells, and the rows below.
/// A fenced code block's lines are its words, never a table.
fn tables(lines: &[&str]) -> Vec<Found> {
    let bare = |l: &str| l.trim_start_matches([' ', '\t', '>']).to_string();
    let quotes = |l: &str| Row::new(l).prefix.matches('>').count();
    let rule = |c: &String| {
        let c = c.trim_matches(':');
        !c.is_empty() && c.chars().all(|x| x == '-')
    };
    let (mut out, mut i, mut fence) = (vec![], 0, None::<String>);
    while i < lines.len() {
        let line = bare(lines[i]);
        if let Some(open) = &fence {
            if line.starts_with(open.as_str()) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            let mark = line.chars().next().unwrap_or('`');
            fence = Some(line.chars().take_while(|&c| c == mark).collect());
            i += 1;
            continue;
        }
        let is_head = line.contains('|')
            && lines.get(i + 1).is_some_and(|next| {
                let seps = table_cells(&bare(next));
                next.contains('-')
                    && seps.iter().all(rule)
                    && seps.len() == table_cells(&line).len()
            });
        if !is_head {
            i += 1;
            continue;
        }
        let mut end = i + 2;
        while lines.get(end).is_some_and(|l| {
            !bare(l).trim().is_empty() && l.contains('|') && quotes(l) <= quotes(lines[i])
        }) {
            end += 1;
        }
        out.push(Found { head: i, end });
        i = end;
    }
    out
}

/// A table of the file: its rows as the file has them, and what the writer says in each cell.
struct Old<'a> {
    rows: Vec<Row<'a>>,
    rule: Row<'a>,
    /// What the writer says for the alignment row.
    drawn: Row<'a>,
    said: Vec<Vec<&'a str>>,
    cols: usize,
}

fn old_tables(source: &Source) -> Vec<Old<'_>> {
    let raw: Vec<&str> = source.raw.split('\n').collect();
    let written: Vec<&str> = source.written.trim_end_matches('\0').split('\n').collect();
    let (was, says) = (tables(&raw), tables(&written));
    // (a block the writer says with other tables than the file has pairs with none)
    if was.len() != says.len() {
        return vec![];
    }
    was.iter()
        .zip(&says)
        .filter(|(a, b)| a.end - a.head == b.end - b.head)
        .map(|(a, b)| {
            let rows: Vec<Row> = (a.head..a.end)
                .filter(|&i| i != a.head + 1)
                .map(|i| Row::new(raw[i]))
                .collect();
            let cols = Row::new(written[b.head]).cells.len();
            let said = (b.head..b.end)
                .filter(|&i| i != b.head + 1)
                .map(|i| {
                    let row = Row::new(written[i]);
                    (0..cols).map(|k| row.words(k)).collect()
                })
                .collect();
            Old {
                rows,
                rule: Row::new(raw[a.head + 1]),
                drawn: Row::new(written[b.head + 1]),
                said,
                cols,
            }
        })
        .collect()
}

/// `new` paired with `old`: first those that stand where they stood and say all they said (most
/// of a table), then the rest by how much they say alike, the nearer one on a tie; what is left
/// pairs by place where none was added or taken away.
fn paired(
    new: usize,
    old: usize,
    same: impl Fn(usize, usize) -> bool,
    alike: impl Fn(usize, usize) -> usize,
) -> Vec<Option<usize>> {
    let (mut at, mut taken) = (vec![None; new], vec![false; old]);
    for i in 0..new.min(old) {
        if same(i, i) {
            (at[i], taken[i]) = (Some(i), true);
        }
    }
    let mut all: Vec<(usize, usize, usize)> = (0..new)
        .filter(|&i| at[i].is_none())
        .flat_map(|i| (0..old).map(move |l| (i, l)))
        .filter(|&(_, l)| !taken[l])
        .map(|(i, l)| (alike(i, l), i, l))
        .filter(|(score, ..)| *score > 0)
        .collect();
    all.sort_by_key(|&(score, i, l)| (std::cmp::Reverse(score), i.abs_diff(l), i));
    for (_, i, l) in all {
        if at[i].is_none() && !taken[l] {
            (at[i], taken[l]) = (Some(l), true);
        }
    }
    if new == old {
        for i in 0..new {
            if at[i].is_none() && !taken[i] {
                (at[i], taken[i]) = (Some(i), true);
            }
        }
    }
    at
}

/// How much a cell said by both counts in pairing tables, rows and columns.
fn weight(words: &str) -> usize {
    if words.is_empty() { 1 } else { 8 }
}

/// The weight of what `a` and `b` both say, each of `b`'s cells counted once.
fn shared<'a>(a: impl Iterator<Item = &'a str>, b: impl Iterator<Item = &'a str>) -> usize {
    let mut left: HashMap<&str, usize> = HashMap::new();
    b.for_each(|s| *left.entry(s).or_default() += 1);
    a.filter_map(|s| {
        let n = left.get_mut(s).filter(|n| **n > 0)?;
        *n -= 1;
        Some(weight(s))
    })
    .sum()
}

/// `text` between the padding of `like` (a cell of the file), or a space each side.
fn padded(text: &str, like: Option<&str>) -> String {
    match like.filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let lead = &c[..c.len() - c.trim_start().len()];
            let trail = &c[c.trim_end().len()..];
            format!("{lead}{text}{trail}")
        }
        None => format!(" {text} "),
    }
}

/// The lines of an edited cell, each as a file's cell wrote it where the writer says the same for
/// it: `near` (the cell it was) first, and a picture from any cell. Any other line is as `say`
/// spells it.
fn lines_kept(
    want: &str,
    say: &str,
    near: Option<(&str, &str)>,
    pool: &[(&str, &str)],
    usable: &dyn Fn(&str) -> bool,
) -> String {
    // A cell's lines with what the writer says for each, where they pair up.
    fn pairs<'a>(said: &'a str, raw: &'a str) -> Vec<(&'a str, &'a str)> {
        let (said, raw) = (cell_lines(said), cell_lines(raw));
        if said.len() != raw.len() {
            return vec![];
        }
        said.into_iter()
            .zip(raw)
            .map(|((_, s), (_, r))| (s, r))
            .collect()
    }
    let near: Vec<(&str, &str)> = near.map_or_else(Vec::new, |(s, r)| pairs(s, r));
    let (wanted, spelled) = (cell_lines(want), cell_lines(say));
    let spelled = (spelled.len() == wanted.len()).then_some(spelled);
    wanted
        .into_iter()
        .enumerate()
        .map(|(n, (_, line))| {
            let same = |p: &(&str, &str)| p.0 == line && usable(p.1);
            near.get(n)
                .filter(|p| same(p))
                .or_else(|| near.iter().find(|p| same(p)))
                .map(|p| p.1)
                .or_else(|| {
                    line.starts_with("![")
                        .then(|| {
                            pool.iter()
                                .flat_map(|&(s, r)| pairs(s, r))
                                .find(|p| same(p))
                                .map(|p| p.1)
                        })
                        .flatten()
                })
                .unwrap_or_else(|| spelled.as_ref().map_or(line, |s| s[n].1))
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

/// The written table `new` (its lines) with the cells of `old`, the file's table it was. A cell the
/// file cannot give is as `say` (the same lines) spells it.
fn rebuilt(
    new: &[&str],
    say: &[&str],
    old: &Old,
    pool: &[(&str, &str)],
    usable: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let want: Vec<Row> = new
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != 1)
        .map(|(_, l)| Row::new(l))
        .collect();
    let cols = want.first().map_or(0, |r| r.cells.len());
    let col = paired(
        cols,
        old.cols,
        |j, k| {
            want.len() == old.said.len()
                && (want.iter().zip(&old.said)).all(|(r, said)| r.words(j) == said[k])
        },
        |j, k| {
            shared(
                want.iter().map(|r| r.words(j)),
                old.said.iter().map(|r| r[k]),
            )
        },
    );
    // What a row says in a column both tables have, with what the old one said there.
    let both = |i: usize, l: usize| {
        let (want, said) = (&want[i], &old.said[l]);
        (col.iter().enumerate()).filter_map(move |(j, k)| Some((want.words(j), said[(*k)?])))
    };
    let row = paired(
        want.len(),
        old.rows.len(),
        |i, l| both(i, l).count() == cols && both(i, l).all(|(a, b)| a == b),
        |i, l| {
            both(i, l)
                .filter(|(a, b)| a == b)
                .map(|(a, _)| weight(a))
                .sum()
        },
    );
    let style = old.rows.last();
    let mut out: Vec<String> = want
        .iter()
        .enumerate()
        .map(|(i, wanted)| {
            let was = row[i].map(|l| (&old.rows[l], &old.said[l]));
            // (the rule row, line 1, is not among `want`)
            let spelled = Row::new(say[if i == 0 { 0 } else { i + 1 }]);
            let mut cells: Vec<Option<String>> = (0..cols)
                .map(|j| {
                    let words = wanted.words(j);
                    let here = was.zip(col[j]);
                    let like = here.and_then(|((raw, _), k)| raw.cells.get(k).copied());
                    if let Some(((raw, said), k)) = here
                        && said[k] == words
                        && usable(raw.words(k))
                    {
                        return raw.cells.get(k).map(|c| c.to_string());
                    }
                    // (the same words from another place: a cell moved, or a table copied)
                    let moved = pool
                        .iter()
                        .find(|(s, r)| !words.is_empty() && *s == words && usable(r));
                    let text = match moved {
                        Some((_, r)) => r.to_string(),
                        None => {
                            let near = here.map(|((raw, said), k)| (said[k], raw.words(k)));
                            lines_kept(words, spelled.words(j), near, pool, usable)
                        }
                    };
                    Some(padded(&text, like))
                })
                .collect();
            let raw = was.map(|(raw, _)| raw);
            // A row the file left short stays short.
            if raw.is_some_and(|r| r.cells.len() < old.cols) {
                while cells.last().is_some_and(Option::is_none) {
                    cells.pop();
                }
            }
            let mut cells: Vec<String> = cells
                .into_iter()
                .map(|c| c.unwrap_or_else(|| "  ".into()))
                .collect();
            // Cells past the last column are no cells to a reader, and stay the file's.
            if let Some(raw) = raw.filter(|_| cols == old.cols) {
                cells.extend(raw.cells.iter().skip(old.cols).map(|c| c.to_string()));
            }
            assembled(wanted.prefix, raw.or(style), &cells)
        })
        .collect();
    // (an alignment the writer says as before stays as the file marks it: `:---` is its `---`)
    let drawn = Row::new(new[1]);
    let rule: Vec<String> = (0..cols)
        .map(|j| {
            let want = drawn.words(j);
            match col[j].and_then(|k| Some((old.rule.cells.get(k)?, old.drawn.words(k)))) {
                Some((raw, said)) if said == want => raw.to_string(),
                like => padded(want, like.map(|(raw, _)| *raw)),
            }
        })
        .collect();
    out.insert(
        1.min(out.len()),
        assembled(drawn.prefix, Some(&old.rule), &rule),
    );
    out
}

/// One row edited where it stands: each cell the writer says the same before and after stays as
/// the file has it, and so does each line of an edited one. `old`, `was` and `new` are the row as
/// written before the edit, as the file has it and as written now; none where they don't pair.
pub(crate) fn row(old: &str, was: &str, new: &str) -> Option<String> {
    let (old, was, new) = (Row::new(old), Row::new(was), Row::new(new));
    let cols = new.cells.len();
    if old.cells.len() != cols {
        return None;
    }
    let mut cells: Vec<Option<String>> = (0..cols)
        .map(|k| {
            let (said, words) = (old.words(k), new.words(k));
            match was.cells.get(k) {
                Some(cell) if said == words => Some(cell.to_string()),
                None if said == words => None,
                cell => {
                    let near = cell.map(|_| (said, was.words(k)));
                    let text = lines_kept(words, words, near, &[], &|_| true);
                    Some(padded(&text, cell.copied()))
                }
            }
        })
        .collect();
    while cells.len() > was.cells.len() && cells.last().is_some_and(Option::is_none) {
        cells.pop();
    }
    let mut cells: Vec<String> = cells
        .into_iter()
        .map(|c| c.unwrap_or_else(|| "  ".into()))
        .collect();
    cells.extend(was.cells.iter().skip(cols).map(|c| c.to_string()));
    Some(assembled("", Some(&was), &cells))
}

/// A row's line: its cells between the bars `like` had, under the writer's `prefix`.
fn assembled(prefix: &str, like: Option<&Row>, cells: &[String]) -> String {
    let (mut open, mut close) = like.map_or(("|", "|"), |r| (r.open, r.close));
    // (a quote's marks as the file has them, an item's indentation as written now)
    let prefix = match like {
        Some(r)
            if r.prefix.matches('>').count() == prefix.matches('>').count()
                && (prefix.is_empty() || prefix.contains('>')) =>
        {
            r.prefix
        }
        _ => prefix,
    };
    let empty = |c: Option<&String>| c.is_none_or(|c| c.trim().is_empty());
    // Without its outer bars a row cannot say an empty first or last cell, or one cell alone. A
    // row with the cells the file's had reads as it did, and stays as it was.
    let as_it_was =
        like.is_some_and(|r| r.cells.iter().copied().eq(cells.iter().map(String::as_str)));
    if !as_it_was && (cells.len() < 2 || empty(cells.first()) || empty(cells.last())) {
        open = "|";
        if !close.starts_with('|') {
            close = "|";
        }
    }
    format!("{prefix}{open}{}{close}", cells.join("|"))
}

/// `new` (a block as written) with each of its tables keeping the file's cells, from the `sources`
/// in the order they are given: the first that says as much alike as any other. `usable` is
/// asked before a cell of the file is taken. `new` is in the writer's own spelling, as the sources'
/// `written` is; `say` is the same lines as they are to be saved, maybe with fewer escapes.
pub(crate) fn keep(
    new: &str,
    say: &str,
    sources: &[Source],
    usable: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let lines: Vec<&str> = new.split('\n').collect();
    let said_as: Vec<&str> = say.split('\n').collect();
    let said_as = match said_as.len() == lines.len() {
        true => said_as,
        false => lines.clone(),
    };
    let found = tables(&lines);
    if found.is_empty() {
        return None;
    }
    let old: Vec<Old> = sources.iter().flat_map(old_tables).collect();
    let pool: Vec<(&str, &str)> =
        old.iter()
            .flat_map(|t| {
                t.said.iter().zip(&t.rows).flat_map(|(said, raw)| {
                    said.iter().enumerate().map(|(k, &s)| (s, raw.words(k)))
                })
            })
            .collect();
    let mut out: Vec<String> = vec![];
    let mut done = 0;
    for table in found {
        let part = &lines[table.head..table.end];
        let said: Vec<&str> = (part.iter().enumerate())
            .filter(|&(i, _)| i != 1)
            .flat_map(|(_, l)| {
                let row = Row::new(l);
                (0..row.cells.len()).map(move |k| row.words(k))
            })
            .collect();
        let alike = |t: &Old| shared(said.iter().copied(), t.said.iter().flatten().copied());
        // (`max_by_key` takes the last of equals: the first source wins)
        let best = old
            .iter()
            .rev()
            .map(|t| (alike(t), t))
            .filter(|(score, _)| *score > 0)
            .max_by_key(|(score, _)| *score);
        let Some((_, best)) = best else {
            continue;
        };
        out.extend(said_as[done..table.head].iter().map(|l| l.to_string()));
        let say = &said_as[table.head..table.end];
        out.extend(rebuilt(part, say, best, &pool, usable));
        done = table.end;
    }
    if done == 0 {
        return None;
    }
    out.extend(said_as[done..].iter().map(|l| l.to_string()));
    Some(out.join("\n"))
}
