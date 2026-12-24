//! A save that keeps a list's lines is never wrong where a save without the rule is right
//! (docs/spec/list-saves.md). Random notes are edited in the real editor, and each save is made
//! twice, with the rule and without, then read by pulldown-cmark (CommonMark) and by Delupad.
//! `DELU_SAVE_SEEDS` runs more notes, `DELU_SAVE_SEED` traces one.

mod judge;
mod named;
mod notes;

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::markdown::{
    Options, front_matter, list_lines_seam, parse_file, write_file, write_file_with,
};
use delu_doc::model::{Block, BlockKind, Document};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

fn base_dir() -> &'static Path {
    Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" })
}

fn parse(src: &str) -> Document {
    parse_file(src, "t", Some(base_dir()))
}

/// The note written fresh.
fn fresh(doc: &Document) -> String {
    write_file(doc, "", Some(base_dir()))
}

/// One save of a note over its file.
struct Saved {
    text: String,
    refused: bool,
}

/// `doc` saved over `original` as the app saves; `rule` off writes lists as before the rule.
fn save(original: &str, doc: &Document, rule: bool) -> Saved {
    list_lines_seam::OFF.set(!rule);
    let out = write_file_with(
        doc,
        front_matter(original).0,
        &Options {
            base: Some(base_dir()),
            name: Some("t"),
            original: Some(original),
            ..Default::default()
        },
    );
    list_lines_seam::OFF.set(false);
    let mut text = out.text;
    if original.starts_with('\u{feff}') && !text.starts_with('\u{feff}') {
        text.insert(0, '\u{feff}');
    }
    Saved {
        text,
        refused: out.refusal.is_some(),
    }
}

/// The words a generated note or an edit holds: w12, z3.
fn tokens(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if (b[i] == b'w' || b[i] == b'z')
            && (i == 0 || !b[i - 1].is_ascii_alphabetic() || (i >= 3 && &b[i - 3..i] == b"a:/"))
        {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 {
                out.push(s[i..j].to_string());
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn blocks(doc: &Document) -> Vec<(&Block, String)> {
    fn walk<'a>(bs: &'a [Block], path: &str, out: &mut Vec<(&'a Block, String)>) {
        for b in bs {
            out.push((b, path.to_string()));
            walk(&b.children, &format!("{path}{:?}/", b.id), out);
        }
    }
    let mut out = vec![];
    walk(&doc.blocks, "", &mut out);
    out
}

/// Each block, and the words it holds.
fn words(doc: &Document) -> Vec<(String, Vec<String>)> {
    blocks(doc)
        .into_iter()
        .map(|(b, _)| {
            let kind = match b.kind {
                BlockKind::Grid | BlockKind::Column { .. } => String::new(),
                ref kind => format!("{kind:?}"),
            };
            let mut s = format!("{}\u{1}{kind}\u{1}{:?}", b.text.text, b.md_id);
            for (_, m) in b.text.spans() {
                s.push_str(&format!("\u{1}{m:?}"));
            }
            (format!("{:?}", b.id), tokens(&s))
        })
        .collect()
}

/// Each block: what it says of itself, and where it stands.
fn shapes(doc: &Document) -> HashMap<String, String> {
    blocks(doc)
        .into_iter()
        .map(|(b, path)| {
            let spans: Vec<_> = b.text.spans().collect();
            (
                format!("{:?}", b.id),
                format!(
                    "{path}|{:?}|{}|{spans:?}|{:?}",
                    b.kind, b.text.text, b.md_id
                ),
            )
        })
        .collect()
}

/// The blocks that hold words, and whether each is a list item.
fn texts(core: &Core) -> Vec<(Block, bool)> {
    blocks(&core.doc)
        .into_iter()
        .filter(|(b, _)| b.kind.has_text())
        .map(|(b, _)| {
            let own = Block {
                children: vec![],
                ..b.clone()
            };
            (own, b.kind.is_list())
        })
        .collect()
}

fn pick_block(core: &Core, k: u64) -> Option<Block> {
    let t = texts(core);
    if t.is_empty() {
        return None;
    }
    let lists: Vec<&Block> = t.iter().filter(|x| x.1).map(|x| &x.0).collect();
    if !lists.is_empty() && !k.is_multiple_of(5) {
        Some(lists[(k / 7) as usize % lists.len()].clone())
    } else {
        Some(t[(k / 7) as usize % t.len()].0.clone())
    }
}

/// Offsets between words.
fn seams(s: &str) -> Vec<usize> {
    s.char_indices()
        .filter(|&(_, c)| c == ' ')
        .map(|(i, _)| i)
        .collect()
}

fn caret(core: &mut Core, b: &Block, at: usize) {
    core.sel = Selection::caret(Pos::new(b.id, at));
}

fn select(core: &mut Core, a: Pos, h: Pos) {
    let mut s = Selection::caret(a);
    s.head = h;
    core.sel = s;
}

/// One random edit through the editor; what it was, or `None` where it cannot be made.
fn apply(core: &mut Core, typed: &mut u32, op: u8, k: u64, j: u64) -> Option<String> {
    core.break_coalescing();
    let b = pick_block(core, k)?;
    let code = matches!(b.kind, BlockKind::Code { .. });
    let len = b.text.text.len();
    let said = format!("{:?} {:?}", b.kind, b.text.text);
    let seam = {
        let s = seams(&b.text.text);
        if s.is_empty() || j.is_multiple_of(2) {
            len
        } else {
            s[(j / 3) as usize % s.len()]
        }
    };
    let done = match op {
        0 => {
            *typed += 1;
            let w = format!(" z{typed}");
            let w = if len == 0 { w.trim_start() } else { &w };
            caret(core, &b, seam);
            core.insert_text(w);
            format!("type {w:?} at {seam} in {said}")
        }
        1 => {
            if len == 0 {
                return None;
            }
            select(core, Pos::new(b.id, 0), Pos::new(b.id, len));
            core.delete_selection();
            format!("delete all words of {said}")
        }
        2 => {
            if code {
                return None;
            }
            caret(core, &b, seam);
            core.enter();
            format!("Enter at {seam} in {said}")
        }
        3 => {
            caret(core, &b, 0);
            core.backspace();
            format!("Backspace at the start of {said}")
        }
        4 => {
            caret(core, &b, len);
            core.indent();
            format!("indent {said}")
        }
        5 => {
            caret(core, &b, len);
            core.outdent();
            format!("outdent {said}")
        }
        6 => {
            caret(core, &b, len);
            let down = j.is_multiple_of(2);
            core.move_lines(down);
            format!("move {} {said}", if down { "down" } else { "up" })
        }
        7 => {
            // cut two or three blocks, paste after another
            let t = texts(core);
            let at = t.iter().position(|x| x.0.id == b.id)?;
            let end = t
                .get(at + 1 + (j % 2) as usize)
                .or_else(|| t.get(at + 1))?
                .0
                .clone();
            let to = Pos::new(end.id, end.text.text.len());
            select(core, Pos::new(b.id, 0), to);
            let (_, copied) = core.copied()?;
            core.delete_selection();
            let t = texts(core);
            let target = t.get((j / 5) as usize % t.len().max(1))?.0.clone();
            caret(core, &target, target.text.text.len());
            core.enter();
            core.paste_blocks(copied);
            let (end, target) = (end.text.text, target.text.text);
            format!("cut {said} .. {end:?}, paste after {target:?}")
        }
        8 => {
            let kind = match j % 6 {
                0 => BlockKind::Text,
                1 => BlockKind::Bullet,
                2 => BlockKind::Ordered { seq: None },
                3 => BlockKind::Todo { done: false },
                4 => BlockKind::Heading {
                    level: 2,
                    seq_auto: false,
                },
                _ => BlockKind::Quote,
            };
            core.turn_into(&[b.id], kind.clone());
            format!("turn into {kind:?}: {said}")
        }
        9 => {
            let t = texts(core);
            let todos: Vec<&Block> = t
                .iter()
                .map(|x| &x.0)
                .filter(|b| matches!(b.kind, BlockKind::Todo { .. }))
                .collect();
            if todos.is_empty() {
                return None;
            }
            let b = todos[(k / 7) as usize % todos.len()];
            core.toggle_todo(b.id);
            format!("tick {:?} {:?}", b.kind, b.text.text)
        }
        _ => {
            if !core.undo() {
                return None;
            }
            "undo".to_string()
        }
    };
    Some(done)
}

/// What is wrong with what `out` means: `out` is the save of `doc` over `original`.
fn meaning(
    original: &str,
    before: &Document,
    doc: &Document,
    out: &Saved,
) -> Vec<(&'static str, String)> {
    let mut found = vec![];
    if out.refused {
        found.push(("refused", String::new()));
    }
    let text = &out.text;
    let want = fresh(doc);
    // (a note the writer cannot say reads back differently however it is saved)
    let again = fresh(&parse(&want));
    let read = fresh(&parse(text));
    // (the note itself, or what its fresh writing says of it)
    if read != want && read != again {
        found.push(("readback", format!("Delupad reads {read:?}, not {want:?}")));
    }
    let have = tokens(text);
    let was: HashSet<String> = words(before).into_iter().flat_map(|x| x.1).collect();
    let lost: Vec<String> = words(doc)
        .into_iter()
        .flat_map(|x| x.1)
        // (and what the file holds that the note does not show: comments, definitions)
        .chain(tokens(original).into_iter().filter(|w| !was.contains(w)))
        .filter(|w| !have.contains(w))
        .collect();
    if !lost.is_empty() {
        found.push(("words", format!("lost {lost:?}")));
    }
    let count = |v: Vec<String>| {
        let mut m: HashMap<String, usize> = HashMap::new();
        for t in v {
            *m.entry(t).or_default() += 1;
        }
        m
    };
    let (there, meant) = (count(tokens(original)), count(tokens(&want)));
    let twice: Vec<String> = count(have)
        .into_iter()
        .filter(|(w, n)| {
            *n > there.get(w).copied().unwrap_or(0) && *n > meant.get(w).copied().unwrap_or(0)
        })
        .map(|x| x.0)
        .collect();
    if !twice.is_empty() {
        found.push(("twice", format!("twice {twice:?}")));
    }
    // (the outside reader misreads a to-do emptied of its words)
    let emptied = blocks(doc)
        .iter()
        .any(|(b, _)| matches!(b.kind, BlockKind::Todo { .. }) && b.text.text.is_empty());
    let (got, tree) = (judge::tree(text), judge::tree(&judge::spaced(&want)));
    if again == want && !emptied && got != tree {
        let why = format!("got  {}\nwant {}", judge::show(&got), judge::show(&tree));
        found.push(("meaning", why));
    }
    found
}

/// Lines with their endings.
fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive(['\n', '\r']).collect()
}

/// Lines of `a` not in `b`, and of `b` not in `a`.
fn diff<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<&'a str> {
    let w = b.len() + 1;
    let mut t = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i * w + j] = if a[i] == b[j] {
                t[(i + 1) * w + j + 1] + 1
            } else {
                t[(i + 1) * w + j].max(t[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut differ = vec![];
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j >= b.len() || (i < a.len() && t[(i + 1) * w + j] >= t[i * w + j + 1]) {
            differ.push(a[i]);
            i += 1;
        } else {
            differ.push(b[j]);
            j += 1;
        }
    }
    differ
}

/// A line without its ending and its number (a renumbered item keeps the rest).
fn unnumbered(line: &str) -> String {
    let line = line.trim_end_matches(['\n', '\r']);
    let at = line.len() - line.trim_start_matches([' ', '\t', '>', '》', '＞']).len();
    let (lead, rest) = line.split_at(at);
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if after.len() < rest.len() && after.starts_with(['.', ')']) {
        format!("{lead}N{after}")
    } else {
        line.to_string()
    }
}

/// The lines of `original` that `out` changed though nothing on them was edited. `narrow`: since
/// the last save only words were typed and boxes ticked, so every other line keeps its bytes.
/// Lines are told apart by their words.
fn other_lines(
    original: &str,
    before: &Document,
    doc: &Document,
    out: &str,
    narrow: bool,
) -> Vec<String> {
    let (was, now) = (shapes(before), shapes(doc));
    let touched: HashSet<&String> = (was.iter().filter(|(k, v)| now.get(*k) != Some(*v)))
        .map(|(k, _)| k)
        .chain(now.keys().filter(|k| !was.contains_key(*k)))
        .collect();
    let old = lines(original);
    // (a line that held none of the words, as an empty item's typed into, cannot be told apart:
    // the edit is judged as one that moves lines)
    let worded = (words(before).iter())
        .filter(|(id, _)| touched.contains(id))
        .all(|(_, held)| !held.is_empty());
    if narrow && worded {
        let edited: HashSet<String> = words(before)
            .into_iter()
            .chain(words(doc))
            .filter(|(id, _)| touched.contains(id))
            .flat_map(|x| x.1)
            .collect();
        if edited.is_empty() {
            return vec![];
        }
        diff(&old, &lines(out))
            .into_iter()
            .filter(|l| !tokens(l).iter().any(|w| edited.contains(w)))
            .map(str::to_string)
            .collect()
    } else {
        let mut owner: HashMap<String, String> = HashMap::new();
        for (id, held) in words(before) {
            owner.extend(held.into_iter().map(|w| (w, id.clone())));
        }
        let kept: HashSet<String> = lines(out).iter().map(|l| unnumbered(l)).collect();
        old.iter()
            .filter(|l| {
                let t = tokens(l);
                !t.is_empty()
                    && t.iter()
                        .all(|w| owner.get(w).is_some_and(|id| !touched.contains(id)))
                    && !kept.contains(&unnumbered(l))
            })
            .map(|l| l.to_string())
            .collect()
    }
}

/// When a note is saved: after each edit, once after all, or after each with the file opened
/// again before the next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Each,
    Once,
    Reopen,
}

/// The edits of one random note.
fn script(seed: u64, mode: Mode) -> Vec<(u8, u64, u64)> {
    let mut r = notes::Rng::new(seed ^ 0xABCD_EF01);
    let n = match mode {
        Mode::Reopen => 3 + r.below(4),
        _ if r.chance(45) => 1,
        _ => 2 + r.below(4),
    };
    (0..n)
        .map(|_| {
            let op = *r.pick(&[
                0u8, 0, 0, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 10,
            ]);
            (op, r.next(), r.next())
        })
        .collect()
}

/// A save with the rule that is wrong where the save without it is right.
struct Finding {
    size: usize,
    /// About lines that need not change, not about what the file means.
    lines: bool,
    note: String,
}

fn run(seed: u64, mode: Mode, trace: bool) -> Vec<Finding> {
    let (text, _, _) = notes::note(seed);
    let mut core = Core::new(parse(&text));
    let mut before = core.doc.clone();
    let mut original = text.clone();
    let (mut typed, mut done) = (0, vec![]);
    let script = script(seed, mode);
    for (step, &(op, k, j)) in script.iter().enumerate() {
        let last = step + 1 == script.len();
        match apply(&mut core, &mut typed, op, k, j) {
            Some(what) => {
                done.push(what);
                if mode == Mode::Once && !last {
                    continue;
                }
            }
            None if last && mode == Mode::Once && !done.is_empty() => {}
            None => continue,
        }
        let off = save(&original, &core.doc, false);
        let out = save(&original, &core.doc, true);
        if trace {
            println!(
                "{mode:?} {:?}\n  from {original:?}\n  got  {:?}\n  off  {:?}",
                done.last(),
                out.text,
                off.text
            );
        }
        let narrow = done
            .iter()
            .all(|d: &String| d.starts_with("type ") || d.starts_with("tick "));
        let note = |why: String| {
            let (got, off) = (&out.text, &off.text);
            format!(
                "seed {seed} {mode:?} {done:#?}\n  from {original:?}\n  got  {got:?}\n  off  {off:?}\n{why}"
            )
        };
        let size = original.len() + done.len() * 60;
        let mut found = vec![];
        let was = meaning(&original, &before, &core.doc, &off);
        let now = meaning(&original, &before, &core.doc, &out);
        for (kind, why) in &now {
            if !was.iter().any(|w| w.0 == *kind) {
                let note = note(format!("{kind}: {why}"));
                found.push(Finding {
                    size,
                    lines: false,
                    note,
                });
            }
        }
        // (where the rule changed nothing, the lines are the writer's as before)
        let changed = if out.text == off.text {
            vec![]
        } else {
            other_lines(&original, &before, &core.doc, &out.text, narrow)
        };
        if !changed.is_empty() {
            let note = note(format!("other lines: {changed:?}"));
            found.push(Finding {
                size,
                lines: true,
                note,
            });
        }
        // (a file that already means something else than the note says nothing more)
        if !found.is_empty() || !now.is_empty() {
            return found;
        }
        original = out.text;
        if mode == Mode::Reopen {
            core = Core::new(parse(&original));
            done.clear();
        }
        before = core.doc.clone();
        if mode == Mode::Each {
            done.clear();
        }
    }
    vec![]
}

/// The findings of every note, and how many notes were judged.
struct Sweep {
    seeds: u64,
    judged: u64,
    found: Vec<Finding>,
}

static SWEEP: LazyLock<Sweep> = LazyLock::new(|| {
    let traced = number("DELU_SAVE_SEED");
    sweep(move |seed| {
        let (text, _, _) = notes::note(seed);
        // (a file other apps already read otherwise than Delupad says nothing)
        if judge::tree(&text) != judge::tree(&judge::spaced(&fresh(&parse(&text)))) {
            return None;
        }
        let trace = traced == Some(seed);
        Some(
            [Mode::Each, Mode::Once, Mode::Reopen]
                .into_iter()
                .flat_map(|mode| run(seed, mode, trace))
                .collect(),
        )
    })
});

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

/// What `one` finds in each note; None where a note says nothing.
fn sweep(one: impl Fn(u64) -> Option<Vec<Finding>> + Sync + std::panic::RefUnwindSafe) -> Sweep {
    let seeds = number("DELU_SAVE_SEEDS").unwrap_or(400);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() as u64);
    let one = &one;
    let (mut judged, mut found) = (0, vec![]);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    let (mut judged, mut found) = (0, vec![]);
                    for seed in (t..seeds).step_by(threads as usize) {
                        match std::panic::catch_unwind(|| one(seed)) {
                            Ok(Some(f)) => {
                                judged += 1;
                                found.extend(f);
                            }
                            Ok(None) => {}
                            Err(_) => found.push(Finding {
                                size: 0,
                                lines: false,
                                note: format!("seed {seed} panicked"),
                            }),
                        }
                    }
                    (judged, found)
                })
            })
            .collect();
        for worker in workers {
            let (n, f) = worker.join().expect("a worker");
            judged += n;
            found.extend(f);
        }
    });
    found.sort_by(|a, b| (a.size, &a.note).cmp(&(b.size, &b.note)));
    Sweep {
        seeds,
        judged,
        found,
    }
}

/// What a save adds to the characters of a note, and whether Undo gives them back. The words here
/// hold what Delupad shows as words and other apps read as markup, and no note is left out: the
/// writer without the rule says which escapes are needed.
fn characters(seed: u64) -> Vec<Finding> {
    let original = notes::marked(seed);
    let mut r = notes::Rng::new(seed ^ 0x5EED_CAFE);
    let mut found = vec![];
    for op in [0u8, 0, 1, 2, 9] {
        let mut core = Core::new(parse(&original));
        let mut typed = 0;
        let Some(done) = apply(&mut core, &mut typed, op, r.next(), r.next()) else {
            continue;
        };
        let off = save(&original, &core.doc, false).text;
        let out = save(&original, &core.doc, true).text;
        if !core.undo() {
            continue;
        }
        let back = save(&out, &core.doc, true).text;
        let off_back = save(&off, &core.doc, false).text;
        let mut find = |why: String| {
            found.push(Finding {
                size: original.len(),
                lines: false,
                note: format!(
                    "seed {seed} {done}\n  from {original:?}\n  got  {out:?}\n  off  {off:?}\n{why}"
                ),
            });
        };
        let escapes = |s: &str| s.matches('\\').count();
        if escapes(&out) > escapes(&original).max(escapes(&off)) {
            find("escapes the file did not have".into());
        }
        // (an edit in one line of a list: the rest of that line is the file's too)
        let (was, now) = (lines(&original), lines(&out));
        // (words that were deleted took the file's spelling with them)
        let own = (op == 0 || (op == 9 && !original.contains("[X]")))
            && out != off
            && was.len() == now.len()
            && was.iter().zip(&now).filter(|(a, b)| a != b).count() == 1;
        // (which of a file's two line endings a new line has is not judged here)
        let mixed = original.contains("\r\n") && original.replace("\r\n", "").contains('\n');
        // (a list written new stays so)
        let kept = own || (out != off && off_back == original);
        // (an escape that was deleted is written again only if it is needed)
        let gone = op == 1 && original.contains('\\');
        if !mixed && !gone && back != original && kept {
            find(format!("Undo gives {back:?}\n  off   {off_back:?}"));
        }
    }
    found
}

/// Fails with the smallest findings of one judge.
fn holds(sweep: &Sweep, lines: bool) {
    let found: Vec<&str> = (sweep.found.iter())
        .filter(|f| f.lines == lines)
        .map(|f| f.note.as_str())
        .collect();
    let (judged, seeds) = (sweep.judged, sweep.seeds);
    // (about half the generated files are read alike by both)
    assert!(judged * 3 > seeds, "only {judged} of {seeds} notes ran");
    assert!(
        found.is_empty(),
        "{} findings in {judged} notes; the smallest:\n\n{}",
        found.len(),
        found[..found.len().min(8)].join("\n\n")
    );
}

#[test]
fn no_save_is_wrong_where_the_fresh_writer_is_right() {
    holds(&SWEEP, false);
}

#[test]
fn only_the_edited_lines_change_where_the_list_is_kept() {
    holds(&SWEEP, true);
}

#[test]
fn a_save_adds_no_escape_and_undo_gives_the_bytes_back() {
    holds(&sweep(|seed| Some(characters(seed))), false);
}
