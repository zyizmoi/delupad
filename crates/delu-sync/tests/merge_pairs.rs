//! Every merge writes only whole clash pairs: named cases, and random three-way
//! merges over notes with every kind of block.
//!
//! `DELU_MERGE_SEEDS=20000` runs the full sweep; `DELU_MERGE_SEED=17` runs one.

// Reason: short names keep the generator and the three sides readable.
#![allow(clippy::many_single_char_names)]

use std::collections::BTreeSet;
use std::fmt::Write as _;

use proptest::prelude::*;

use delu_sync::{
    CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN, ClashAction, apply_clash_action, check_clash_pairs,
    find_clashes, is_property_pair, merge_markdown, own_versions,
};

const NAMES: (&str, &str) = ("laptop", "phone");

/// A linear congruential generator: the same seed gives the same notes.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((self.0 >> 33) % n.max(1) as u64).unwrap_or(0)
    }
}

/// Words no two places share, so a test can tell whose a word is.
struct Words(u32);

impl Words {
    fn one(&mut self) -> String {
        self.0 += 1;
        format!("w{}", self.0)
    }

    fn some(&mut self, rng: &mut Rng) -> String {
        let n = 2 + rng.below(4);
        (0..n).map(|_| self.one()).collect::<Vec<_>>().join(" ")
    }

    /// A sentence; some share common words, as real ones do.
    fn sentence(&mut self, rng: &mut Rng) -> String {
        let words = self.some(rng);
        match rng.below(4) {
            0 => format!("The {words} of it."),
            _ => format!("{words}."),
        }
    }
}

#[derive(Clone)]
enum Block {
    Heading(String),
    Para(Vec<String>),
    List(Vec<String>),
    Quote(Vec<String>),
    Table(Vec<String>),
    Code(Vec<String>),
    /// An old block pair, its two versions.
    Pair(String, String),
}

impl Block {
    fn new(rng: &mut Rng, words: &mut Words) -> Self {
        let lines = |rng: &mut Rng, words: &mut Words| -> Vec<String> {
            (0..=rng.below(3)).map(|_| words.some(rng)).collect()
        };
        match rng.below(10) {
            0 => Self::Heading(words.some(rng)),
            1 => {
                let mut items = lines(rng, words);
                if rng.below(3) == 0 {
                    items[0] = format!("{}\n  - {}", items[0], words.some(rng));
                }
                Self::List(items)
            }
            2 => Self::Quote(lines(rng, words)),
            3 => Self::Table(lines(rng, words)),
            4 => Self::Code(lines(rng, words)),
            _ => Self::Para((0..=rng.below(3)).map(|_| words.sentence(rng)).collect()),
        }
    }

    fn render(&self) -> String {
        match self {
            Self::Heading(t) => format!("## {t}"),
            Self::Para(s) => s.join(" "),
            Self::List(items) => items
                .iter()
                .map(|i| format!("- {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Quote(lines) => lines
                .iter()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Table(rows) => {
                let mut out = "| a | b |\n| - | - |".to_string();
                for row in rows {
                    let _ = write!(out, "\n| {row} | x |");
                }
                out
            }
            Self::Code(lines) => format!("```\n{}\n```", lines.join("\n")),
            Self::Pair(a, b) => {
                format!("{CLASH_OPEN}\n{a}\n\n{CLASH_ALSO}\n{b}\n{CLASH_CLOSE}")
            }
        }
    }

    /// The lines of a block that is made of lines.
    fn lines_mut(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Self::Para(v) | Self::List(v) | Self::Quote(v) | Self::Table(v) | Self::Code(v) => {
                Some(v)
            }
            Self::Heading(_) | Self::Pair(..) => None,
        }
    }
}

#[derive(Clone, Default)]
struct Note {
    title: Option<String>,
    mood: Option<String>,
    tags: Vec<String>,
    /// An old property pair: the other device's title.
    also_title: Option<String>,
    blocks: Vec<Block>,
}

impl Note {
    fn new(rng: &mut Rng, words: &mut Words) -> Self {
        let front = rng.below(4) == 0;
        let mut note = Self {
            title: front.then(|| words.one()),
            mood: (front && rng.below(2) == 0).then(|| words.one()),
            tags: if front { vec![words.one()] } else { Vec::new() },
            also_title: (front && rng.below(8) == 0).then(|| words.one()),
            blocks: (0..rng.below(6)).map(|_| Block::new(rng, words)).collect(),
        };
        if rng.below(6) == 0 {
            let at = rng.below(note.blocks.len() + 1);
            let pair = Block::Pair(words.sentence(rng), words.sentence(rng));
            note.blocks.insert(at, pair);
        }
        if rng.below(12) == 0 {
            let (a, b) = (words.sentence(rng), words.sentence(rng));
            let inline = format!("{CLASH_OPEN}{a}{CLASH_ALSO}{b}{CLASH_CLOSE}");
            note.blocks
                .push(Block::Para(vec![words.sentence(rng), inline]));
        }
        note
    }

    fn render(&self) -> String {
        let mut head = String::new();
        if let Some(t) = &self.title {
            let _ = writeln!(head, "title: {t}");
        }
        if let Some(m) = &self.mood {
            let _ = writeln!(head, "mood: {m}");
        }
        if !self.tags.is_empty() {
            let _ = writeln!(head, "tags: [{}]", self.tags.join(", "));
        }
        let body = self
            .blocks
            .iter()
            .map(Block::render)
            .collect::<Vec<_>>()
            .join("\n\n");
        let body = if body.is_empty() { body } else { body + "\n" };
        if head.is_empty() {
            return body;
        }
        let also = self.also_title.as_ref().map_or_else(String::new, |t| {
            format!("{CLASH_OPEN}\ntitle: {t}\n{CLASH_CLOSE}\n")
        });
        format!("---\n{head}---\n{also}\n{body}")
    }

    fn edit(&mut self, rng: &mut Rng, words: &mut Words) {
        let n = self.blocks.len();
        let at = rng.below(n.max(1));
        match rng.below(14) {
            0 => self.blocks.insert(rng.below(n + 1), Block::new(rng, words)),
            1 if n > 0 => {
                self.blocks.remove(at);
            }
            // Rewritten from nothing.
            2 if n > 0 => self.blocks[at] = Block::new(rng, words),
            // Split a paragraph, a list, a quote.
            3 if n > 0 => {
                let block = self.blocks[at].clone();
                let mut second = block.clone();
                if let (Some(first), Some(rest)) = (self.blocks[at].lines_mut(), second.lines_mut())
                    && first.len() > 1
                {
                    let cut = 1 + rng.below(first.len() - 1);
                    first.truncate(cut);
                    rest.drain(..cut);
                    self.blocks.insert(at + 1, second);
                }
            }
            // Join two paragraphs.
            4 if at + 1 < n => {
                if let (Block::Para(a), Block::Para(b)) =
                    (self.blocks[at].clone(), self.blocks[at + 1].clone())
                {
                    self.blocks[at] = Block::Para([a, b].concat());
                    self.blocks.remove(at + 1);
                }
            }
            // Move a block.
            5 if n > 1 => {
                let block = self.blocks.remove(at);
                self.blocks.insert(rng.below(n), block);
            }
            // Change one line or sentence.
            6 | 7 if n > 0 => {
                let fresh = words.sentence(rng);
                let extra = words.one();
                let append = rng.below(2) == 0;
                match &mut self.blocks[at] {
                    Block::Heading(t) => *t = format!("{t} {extra}"),
                    Block::Pair(a, b) => {
                        let side = if rng.below(2) == 0 { a } else { b };
                        *side = format!("{extra} {side}");
                    }
                    block => {
                        if let Some(lines) = block.lines_mut()
                            && !lines.is_empty()
                        {
                            let i = rng.below(lines.len());
                            if !append {
                                lines[i] = fresh;
                            } else if let Some(rest) = lines[i].strip_suffix('.') {
                                lines[i] = format!("{rest} {extra}.");
                            } else {
                                lines[i] = format!("{} {extra}", lines[i]);
                            }
                        }
                    }
                }
            }
            // Add or remove a line or sentence.
            8 if n > 0 => {
                let fresh = words.sentence(rng);
                if let Some(lines) = self.blocks[at].lines_mut() {
                    if lines.len() > 1 && rng.below(2) == 0 {
                        lines.remove(rng.below(lines.len()));
                    } else {
                        lines.insert(rng.below(lines.len() + 1), fresh);
                    }
                }
            }
            // Settle an old pair.
            9 => {
                if let Some(block) = self
                    .blocks
                    .iter_mut()
                    .find(|b| matches!(b, Block::Pair(..)))
                    && let Block::Pair(a, b) = block.clone()
                {
                    *block = Block::Para(vec![if rng.below(2) == 0 { a } else { b }]);
                }
            }
            10 => self.title = Some(words.one()),
            11 => self.mood = (rng.below(3) > 0).then(|| words.one()),
            12 => {
                if self.tags.is_empty() || rng.below(2) == 0 {
                    self.tags.push(words.one());
                } else {
                    self.tags.remove(0);
                }
            }
            // Settle an old property pair.
            13 => self.also_title = None,
            _ => self.blocks.push(Block::new(rng, words)),
        }
    }
}

/// The made-up words in `text`; a mark or a common word is none.
fn words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| {
            w.strip_prefix('w')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect()
}

/// `text` with every pair settled the same way.
fn settle(mut text: String, action: ClashAction) -> String {
    while let Some(pair) = find_clashes(&text).into_iter().next() {
        let next = apply_clash_action(&text, &pair, action, true);
        assert_ne!(next, text, "a pair that cannot be settled");
        text = next;
    }
    text
}

/// Every rule a merge of these three must keep.
fn check(base: &str, ours: &str, theirs: &str, label: &str) -> String {
    let out = merge_markdown(base, ours, theirs, NAMES);
    let text = &out.text;
    let show = || {
        format!(
            "{label}\n--- base\n{base}\n--- ours\n{ours}\n--- theirs\n{theirs}\n--- merged\n{text}"
        )
    };
    assert_eq!(check_clash_pairs(text), Ok(()), "{}", show());
    for conflict in &out.conflicts {
        let pair = text.get(conflict.range.clone()).unwrap_or_default();
        assert!(
            pair.starts_with(CLASH_OPEN) && pair.ends_with(CLASH_CLOSE),
            "a region that is no pair: {pair:?}\n{}",
            show()
        );
    }
    // A version holds only its own side's words.
    for conflict in &out.conflicts {
        for (version, side) in [(&conflict.ours, ours), (&conflict.theirs, theirs)] {
            assert!(
                words(version).is_subset(&words(side)),
                "a version with the other side's words: {version:?}\n{}",
                show()
            );
        }
    }
    let other = merge_markdown(base, theirs, ours, (NAMES.1, NAMES.0));
    assert_eq!(text, &other.text, "not the same bytes: {}", show());

    let (b, o, t) = (words(base), words(ours), words(theirs));
    // Words of a side that the other side did not remove.
    let kept = |side: &BTreeSet<&str>, other: &BTreeSet<&str>| -> Vec<String> {
        side.iter()
            .filter(|w| other.contains(*w) || !b.contains(*w))
            .map(ToString::to_string)
            .collect()
    };
    let have = words(text);
    for (name, list) in [("ours", kept(&o, &t)), ("theirs", kept(&t, &o))] {
        let lost: Vec<_> = list.iter().filter(|w| !have.contains(w.as_str())).collect();
        assert!(lost.is_empty(), "lost from {name}: {lost:?}\n{}", show());
    }

    // Settling an old pair drops one of its versions, so its words are not owed;
    // for an old property pair, the entry in the head is the other version.
    let mut old: BTreeSet<String> = BTreeSet::new();
    for note in [base, ours, theirs] {
        for p in find_clashes(note) {
            let mut versions = format!("{} {}", p.first, p.second);
            if is_property_pair(note, &p) {
                versions.extend(note.lines().find(|l| l.starts_with("title:")));
            }
            old.extend(words(&versions).into_iter().map(ToString::to_string));
        }
    }
    for (name, action, list) in [
        ("first", ClashAction::KeepMine, kept(&o, &t)),
        ("second", ClashAction::UseOther, kept(&t, &o)),
    ] {
        let settled = settle(text.clone(), action);
        assert!(
            !settled.contains("delu-clash"),
            "marks left after {name}: {settled}\n{}",
            show()
        );
        let have = words(&settled);
        let lost: Vec<_> = list
            .iter()
            .filter(|w| !old.contains(*w) && !have.contains(w.as_str()))
            .collect();
        assert!(
            lost.is_empty(),
            "keeping the {name} version lost {lost:?}\n--- settled\n{settled}\n{}",
            show()
        );
    }
    out.text
}

fn random_case(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5eed);
    let mut w = Words(0);
    let base = Note::new(&mut rng, &mut w);
    let mut sides = [base.clone(), base.clone()];
    for side in &mut sides {
        for _ in 0..=rng.below(4) {
            side.edit(&mut rng, &mut w);
        }
    }
    let [ours, theirs] = sides;
    let (mut base, mut ours, mut theirs) = (base.render(), ours.render(), theirs.render());
    if rng.below(8) == 0 {
        for text in [&mut base, &mut ours, &mut theirs] {
            *text = text.replace('\n', "\r\n");
        }
    }
    if rng.below(8) == 0 {
        ours.truncate(ours.trim_end().len());
    }
    for note in [&base, &ours, &theirs] {
        assert_eq!(
            check_clash_pairs(note),
            Ok(()),
            "bad input, seed {seed}: {note}"
        );
    }
    let merged = check(&base, &ours, &theirs, &format!("seed {seed}"));
    check_own_versions(&base, &ours, &theirs, &merged, seed);
}

/// A device never takes the other side's words for its own.
fn check_own_versions(base: &str, ours: &str, theirs: &str, merged: &str, seed: u64) {
    let words = |text: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.starts_with('w') && w[1..].bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    };
    for (side, other) in [(ours, theirs), (theirs, ours)] {
        let not_mine: BTreeSet<String> = words(other).difference(&words(side)).cloned().collect();
        for own in own_versions(side, merged, false) {
            let wrong: Vec<_> = words(&own.mine).intersection(&not_mine).cloned().collect();
            assert!(
                wrong.is_empty(),
                "seed {seed}: {wrong:?} taken for this side's\n--- base\n{base}\n--- this side\n{side}\n--- merged\n{merged}"
            );
        }
    }
}

#[test]
fn random_three_way_merges_write_only_whole_pairs() {
    let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(seed) = env("DELU_MERGE_SEED") {
        random_case(seed);
        return;
    }
    for seed in 0..env("DELU_MERGE_SEEDS").unwrap_or(2_000) {
        random_case(seed);
    }
    // Moved, joined and emptied blocks that only a longer run turned up.
    for seed in [4_031, 4_279, 6_732, 9_658, 12_975] {
        random_case(seed);
    }
}

fn paragraphs(list: &[&str]) -> String {
    list.join("\n\n") + "\n"
}

#[test]
fn a_paragraph_split_on_one_device_stays_whole_in_its_version() {
    let base = paragraphs(&["w1 w2 w3. w4 w5 w6."]);
    let ours = paragraphs(&["w1 w2 w3.", "w4 w5 w6."]);
    let theirs = paragraphs(&["w1 w2 w3. w4 w7 w6."]);
    let text = check(&base, &ours, &theirs, "split");
    assert_eq!(
        text,
        format!(
            "{CLASH_OPEN}\nw1 w2 w3.\n\nw4 w5 w6.\n{CLASH_ALSO}\nw1 w2 w3. w4 w7 w6.\n{CLASH_CLOSE}\n"
        )
    );
}

#[test]
fn two_paragraphs_joined_on_one_device_stay_whole_in_its_version() {
    let base = paragraphs(&["w1 w2 w3.", "w4 w5 w6."]);
    let ours = paragraphs(&["w1 w2 w3. w4 w5 w6."]);
    let theirs = paragraphs(&["w1 w2 w3.", "w4 w7 w6."]);
    let text = check(&base, &ours, &theirs, "join");
    assert_eq!(
        text,
        format!(
            "{CLASH_OPEN}\nw1 w2 w3. w4 w5 w6.\n{CLASH_ALSO}\nw1 w2 w3.\n\nw4 w7 w6.\n{CLASH_CLOSE}\n"
        )
    );
}

#[test]
fn two_paragraphs_rewritten_against_one_edit_make_one_pair() {
    let base = paragraphs(&["w1 w2 w3.", "w4 w5 w6."]);
    let ours = paragraphs(&["w7 w8.", "w9 w10.", "w11 w12."]);
    let theirs = paragraphs(&["w1 w2 w3.", "w4 w13 w6."]);
    check(&base, &ours, &theirs, "two against one");
}

#[test]
fn a_paragraph_added_beside_a_clash_stays_outside_it() {
    let base = paragraphs(&["w1 w2 w3."]);
    let ours = paragraphs(&["w1 w4 w3.", "w5 w6."]);
    let theirs = paragraphs(&["w1 w7 w3."]);
    let text = check(&base, &ours, &theirs, "added beside");
    assert!(
        text.ends_with(&format!("{CLASH_CLOSE}\n\nw5 w6.\n")),
        "{text}"
    );
}

#[test]
fn a_moved_sentence_is_not_paired_by_its_number() {
    let base = paragraphs(&["w1 w2. w3 w4. w5 w6."]);
    let ours = paragraphs(&["w3 w4. w5 w6. w7 w8."]);
    let theirs = paragraphs(&["w1 w9. w3 w4. w5 w6."]);
    check(&base, &ours, &theirs, "moved sentence");
}

#[test]
fn typing_in_a_version_while_the_other_device_settles_nests_nothing() {
    let pair = |a: &str, b: &str| format!("{CLASH_OPEN}\n{a}\n{CLASH_ALSO}\n{b}\n{CLASH_CLOSE}\n");
    let base = pair("w1 w2.", "w3 w4.");
    let settled = paragraphs(&["w1 w2."]);
    let typed = pair("w1 w2.", "w3 w4 w5.");
    let text = check(&base, &settled, &typed, "settle against typing");
    assert_eq!(find_clashes(&text).len(), 1, "{text}");
}

#[test]
fn an_edit_goes_into_the_version_another_merge_wrote_it_in() {
    // Another device merged and wrote a pair; this one had edited the text.
    let base = paragraphs(&["w1 w2 w3.", "w4 w5 w6.", "w7 w8 w9."]);
    let pair = |a: &str, b: &str| format!("{CLASH_OPEN}\n{a}{CLASH_ALSO}\n{b}{CLASH_CLOSE}\n\n");
    let merged_elsewhere = paragraphs(&["w10 w11.", "w5.", "w12 w13."]);
    let ours = pair(&base, &merged_elsewhere);
    let theirs = paragraphs(&["w1 w2 w3.", "w4 w5 w6 w14.", "w7 w8 w9."]);
    for (o, t) in [(&ours, &theirs), (&theirs, &ours)] {
        let out = merge_markdown(&base, o, t, ("laptop", "phone"));
        check_clash_pairs(&out.text).unwrap();
        assert_eq!(
            out.text.trim_end(),
            pair(&theirs, &merged_elsewhere).trim_end()
        );
    }
}

#[test]
fn repeated_paragraphs_do_not_stop_the_merge() {
    // The line diff listed two changes out of order here: a debug build
    // panicked and a release build never returned.
    let base = paragraphs(&["w1", "w2", "w3"]);
    let ours = paragraphs(&["w3", "w3", "w4"]);
    let theirs = paragraphs(&["w1", "w2", "w5"]);
    check(&base, &ours, &theirs, "repeated paragraphs");
}

#[test]
fn two_merges_of_one_paragraph_nest_nothing() {
    // Three devices, or two git clones: each already holds a pair of its own.
    let base = paragraphs(&["w1 w2."]);
    let first = check(
        &base,
        &paragraphs(&["w1 w3."]),
        &paragraphs(&["w1 w4."]),
        "a",
    );
    let second = check(
        &base,
        &paragraphs(&["w1 w3."]),
        &paragraphs(&["w1 w5."]),
        "b",
    );
    let text = check(&base, &first, &second, "two merges");
    assert_eq!(find_clashes(&text).len(), 1, "{text}");
}

#[test]
fn a_backtick_in_each_version_does_not_hide_the_marks() {
    let base = paragraphs(&["Press w1 here. w2 w3."]);
    let ours = paragraphs(&["Press `w4 here. w2 w3."]);
    let theirs = paragraphs(&["Press `w5 here. w2 w3."]);
    let text = check(&base, &ours, &theirs, "backtick in a sentence");
    assert_eq!(find_clashes(&text).len(), 1, "{text}");
}

#[test]
fn lone_backticks_in_other_paragraphs_do_not_hide_the_marks() {
    let base = paragraphs(&["w1 ` w2.", "w3 w4.", "w5 ` w6."]);
    let ours = base.replace("w3 w4.", "w3 w7.");
    let theirs = base.replace("w3 w4.", "w3 w8.");
    let text = check(&base, &ours, &theirs, "backticks around");
    assert_eq!(find_clashes(&text).len(), 1, "{text}");
}

#[test]
fn an_unclosed_code_block_does_not_hide_the_marks() {
    let base = paragraphs(&["w1 w2."]);
    let ours = paragraphs(&["```\nw3 w4"]);
    let theirs = paragraphs(&["w5 w6."]);
    let text = check(&base, &ours, &theirs, "unclosed fence");
    assert_eq!(find_clashes(&text).len(), 1, "{text}");
}

#[test]
fn both_of_two_property_clashes_can_be_settled() {
    let note = |title: &str, mood: &str| format!("---\ntitle: {title}\nmood: {mood}\n---\n\nw9.\n");
    let text = check(
        &note("w1", "w2"),
        &note("w3", "w4"),
        &note("w5", "w6"),
        "two keys",
    );
    assert_eq!(find_clashes(&text).len(), 2, "{text}");
    assert_eq!(settle(text, ClashAction::UseOther), note("w5", "w6"));
}

/// Both versions of a pair in one paragraph.
fn inline(first: &str, second: &str) -> String {
    format!("{CLASH_OPEN}{first}{CLASH_ALSO}{second}{CLASH_CLOSE}")
}

/// A block pair.
fn block(first: &str, second: &str) -> String {
    format!("{CLASH_OPEN}\n{first}\n{CLASH_ALSO}\n{second}\n{CLASH_CLOSE}")
}

#[test]
fn both_split_a_paragraph_and_rewrite_its_first_sentence() {
    let base = paragraphs(&["Call Anna about the flat. Then go to the bank."]);
    let ours = paragraphs(&["Ring Anna.", "Then go to the bank."]);
    let theirs = paragraphs(&["Email Anna.", "Then go to the bank."]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        paragraphs(&[&inline("Ring Anna.", "Email Anna."), "Then go to the bank."])
    );
}

#[test]
fn both_split_a_chinese_paragraph_and_change_one_character() {
    let base = paragraphs(&["今天下午给安娜打电话。然后去银行办理贷款。"]);
    let ours = paragraphs(&["今天下午给安娜打电话吧。", "然后去银行办理贷款。"]);
    let theirs = paragraphs(&["今天下午给安娜打个电话。", "然后去银行办理贷款。"]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        paragraphs(&[
            &inline("今天下午给安娜打电话吧。", "今天下午给安娜打个电话。"),
            "然后去银行办理贷款。"
        ])
    );
}

#[test]
fn both_split_a_list_item_and_rewrite_it() {
    let base = "- Call Anna about the flat. Then go to the bank.\n";
    let ours = "- Phone her on Monday.\n- Then go to the bank.\n";
    let theirs = "- Email the agency instead.\n- Then go to the bank.\n";
    let out = merge_markdown(base, ours, theirs, NAMES);
    assert_eq!(out.conflicts.len(), 1, "{}", out.text);
    assert_eq!(
        out.text,
        format!(
            "- {}\n- Then go to the bank.\n",
            inline("Phone her on Monday.", "Email the agency instead.")
        )
    );
}

#[test]
fn a_repeated_checklist_is_not_written_twice() {
    let list = |first: &str| {
        format!(
            "- [{first}] Lock the back door\n- [ ] Take out the bins\n- [ ] Water the plants\n- [ ] Feed the cat"
        )
    };
    let note = |a: &str, middle: &[&str], b: &str| {
        let mut blocks = vec![a, "## Notes"];
        blocks.extend_from_slice(middle);
        blocks.push(b);
        paragraphs(&blocks)
    };
    let both = ["We are away until Sunday.", "Ask Sam about the spare key."];
    let weekend = [both[0], "# Weekend", both[1]];
    let short = "- [ ] Lock the back door\n- [ ] Water the plants\n- [ ] Feed the cat";
    let base = note(&list(" "), &both, &list(" "));
    let ours = note(&list(" "), &weekend, &list(" "));
    let theirs = note(&list("x"), &both, short);
    let text = check(&base, &ours, &theirs, "repeated checklist");
    assert_eq!(text, note(&list("x"), &weekend, short));
}

#[test]
fn a_repeated_first_and_last_paragraph_is_not_written_twice() {
    let s = "Standup: nothing new to report from the team today.";
    let added = format!("{s} Except one thing.");
    let (alpha, beta) = ("Alpha ships on Monday.", "Beta waits for the review.");
    let base = paragraphs(&[s, alpha, beta, s]);
    let ours = paragraphs(&[&added, alpha, beta]);
    let theirs = paragraphs(&[s, alpha, "Lunch was late.", beta, s]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        paragraphs(&[&added, alpha, "Lunch was late.", beta])
    );
}

#[test]
fn a_split_and_a_rewritten_half_merge_cleanly() {
    let base = paragraphs(&["Call Anna about the flat. Then go to the bank."]);
    let ours = paragraphs(&["Phone her tomorrow.", "Then go to the bank."]);
    let theirs = paragraphs(&["Call Anna about the flat.", "Then go to the bank."]);
    for (o, t) in [(&ours, &theirs), (&theirs, &ours)] {
        let out = merge_markdown(&base, o, t, NAMES);
        assert_eq!(out.text, ours);
    }
}

#[test]
fn a_new_section_stays_after_a_split_paragraph() {
    let base = paragraphs(&["We leave on Friday. Bring the passports and the tickets."]);
    let shopping = paragraphs(&[
        "We leave on Friday. Bring the passports and the tickets.",
        "## Shopping",
    ]);
    let split = paragraphs(&["We leave on Friday.", "Do not forget your documents."]);
    let want = paragraphs(&[
        "We leave on Friday.",
        "Do not forget your documents.",
        "## Shopping",
    ]);
    // Whichever device name sorts first.
    for names in [("laptop", "phone"), ("phone", "laptop")] {
        let out = merge_markdown(&base, &shopping, &split, names);
        assert_eq!(out.text, want, "{names:?}");
    }
}

#[test]
fn a_joined_rewrite_leaves_no_empty_version() {
    let kept = "We should think carefully about the whole budget.";
    let base = paragraphs(&[kept, "The venue costs too much."]);
    let ours = paragraphs(&["Budget: the venue costs too much."]);
    let theirs = paragraphs(&[kept]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        format!("{}\n", block("Budget: the venue costs too much.", kept))
    );
}

/// Merges, which takes milliseconds when the note is read once and minutes,
/// in a debug build, when it is read again for every block or pair.
#[allow(
    clippy::disallowed_methods,
    reason = "times the merge; test-only code, never in the wasm build"
)]
fn timed(base: &str, ours: &str, theirs: &str) {
    let start = std::time::Instant::now();
    let out = merge_markdown(base, ours, theirs, NAMES);
    assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
    assert_eq!(check_clash_pairs(&out.text), Ok(()));
}

#[test]
fn a_large_pair_in_the_note_merges_in_time() {
    let many = |from: usize| {
        (from..from + 3_000)
            .map(|i| format!("w{i} w{i}a w{i}b w{i}c w{i}d."))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let base = format!("{}\n", block(&many(0), &many(10_000)));
    let ours = format!("{base}\nlaptop added this.\n");
    let theirs = format!("phone added this.\n\n{base}");
    timed(&base, &ours, &theirs);
}

#[test]
fn renumbering_a_list_item_is_not_an_edit_of_it() {
    let base = paragraphs(&["Intro line.", "1. Buy milk\n2. Call mum"]);
    let ours = paragraphs(&["Intro line.", "1. Buy milk"]);
    let theirs = paragraphs(&["Intro line.", "1. Get bread\n2. Buy milk\n3. Call mum"]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        paragraphs(&["Intro line.", "1. Get bread\n2. Buy milk"])
    );
}

#[test]
fn the_same_split_with_one_added_word_merges_cleanly() {
    let base = paragraphs(&["We leave on Friday. The hotel is booked.", "Pack tonight."]);
    let ours = paragraphs(&[
        "We leave early on Friday.",
        "The hotel is booked.",
        "Pack tonight.",
    ]);
    let theirs = paragraphs(&[
        "We leave on Friday.",
        "The hotel is booked.",
        "Pack tonight.",
    ]);
    for (o, t) in [(&ours, &theirs), (&theirs, &ours)] {
        let out = merge_markdown(&base, o, t, NAMES);
        assert_eq!(out.text, ours);
    }
}

#[test]
fn a_paragraph_added_above_a_new_blank_line_stays_apart() {
    let base = paragraphs(&["Milk and eggs for the week."]);
    let ours = format!("\n{base}");
    let theirs = paragraphs(&["Shopping for Friday.", "Milk and eggs for the week."]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(out.text, format!("\n{theirs}"));
}

#[test]
fn a_pasted_copy_of_a_moved_block_stays() {
    let table = "| a | b |\n| - | - |\n| one | two |";
    let longer = "| a | b |\n| - | - |\n| one | two |\n| three | four |";
    let line = "The line below the table.";
    let base = paragraphs(&[table, line]);
    let ours = paragraphs(&[table, line, table]);
    let theirs = paragraphs(&[line, longer]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(out.text, paragraphs(&[line, table, longer]));
    // Moved as it was, it is still not the copy.
    let theirs = paragraphs(&[line, table]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(out.text.matches("| one | two |").count(), 2, "{}", out.text);
}

/// Both sides took the same merge before, by different ways. The whole of what
/// one added stands in what the other added: it is written once.
#[test]
fn an_addition_that_stands_whole_in_the_other_is_written_once() {
    let base = paragraphs(&["The plan."]);
    let (call, paint, rent) = ("Call the bank.", "Buy white paint.", "Pay the rent.");
    let longer = paragraphs(&["The plan.", call, paint, rent]);
    let shorter = paragraphs(&["The plan.", paint]);
    for (ours, theirs) in [(&shorter, &longer), (&longer, &shorter)] {
        assert_eq!(merge_markdown(&base, ours, theirs, NAMES).text, longer);
    }
    let longer = "- The plan\n- Call the bank\n- Buy white paint\n- Pay the rent\n";
    let shorter = "- The plan\n- Buy white paint\n";
    let out = merge_markdown("- The plan\n", shorter, longer, NAMES);
    assert_eq!(out.text, longer);
}

/// Each side added something of its own beside what both have: neither text is
/// taken apart, and what both have stands twice.
#[test]
fn two_additions_that_only_share_a_part_are_both_kept_whole() {
    let (call, paint, rent) = ("Call the bank.", "Buy white paint.", "Pay the rent.");
    let out = merge_markdown(
        &paragraphs(&["The plan."]),
        &paragraphs(&["The plan.", paint, "Ask Sam first."]),
        &paragraphs(&["The plan.", call, paint, rent]),
        NAMES,
    );
    assert_eq!(
        out.text,
        paragraphs(&["The plan.", paint, "Ask Sam first.", call, paint, rent])
    );
    // A rule says nothing about where it came from.
    let out = merge_markdown(
        &paragraphs(&["The plan."]),
        &paragraphs(&["The plan.", "---"]),
        &paragraphs(&["The plan.", call, "---", rent]),
        NAMES,
    );
    assert_eq!(
        out.text,
        paragraphs(&["The plan.", "---", call, "---", rent])
    );
}

/// A heading or a rule in both is no sign that they are one text.
#[test]
fn two_new_sections_with_the_same_headings_stay_whole() {
    let day =
        |name: &str| format!("## {name}\n\n### Notes\n\n{name} went well.\n\n---\n\n{name} ended.");
    let (monday, friday) = (day("Monday"), day("Friday"));
    let out = merge_markdown(
        &paragraphs(&["one"]),
        &paragraphs(&["one", &monday]),
        &paragraphs(&["one", &friday]),
        NAMES,
    );
    assert_eq!(out.text, paragraphs(&["one", &monday, &friday]));
    // The same heading first in both.
    let (well, badly) = ("## Notes\n\nIt went well.", "## Notes\n\nSam was ill.");
    let out = merge_markdown(
        &paragraphs(&["one"]),
        &paragraphs(&["one", well]),
        &paragraphs(&["one", badly]),
        NAMES,
    );
    assert_eq!(out.text, paragraphs(&["one", well, badly]));
}

/// One side has the other's new paragraph in a pair already.
#[test]
fn a_paragraph_added_beside_a_pair_that_holds_it_goes_into_a_version() {
    let out = merge_markdown(
        "two\n",
        &format!("{}\n\nthree\n", block("one", "two")),
        &format!("{}\n", block("two\n\nthree", "four")),
        NAMES,
    );
    assert_eq!(
        out.text,
        format!("{}\n", block("one\n\ntwo\n\nthree", "two\n\nthree\n\nfour"))
    );
}

/// The same where the pair is new too, at the same place.
#[test]
fn a_paragraph_added_where_a_pair_that_holds_it_came_goes_into_a_version() {
    let out = merge_markdown(
        "one\n",
        "one\n\nthree\n",
        &format!("one\n\n{}\n", block("two\n\nthree", "four")),
        NAMES,
    );
    assert_eq!(
        out.text,
        format!("one\n\n{}\n", block("three", "two\n\nthree\n\nfour"))
    );
}

/// A short line far from a new pair is not that pair's, though one is in it.
#[test]
fn a_line_far_from_a_pair_that_holds_one_like_it_does_not_stretch_it() {
    let pair = block("two\n\nYes.", "four");
    let out = merge_markdown(
        &paragraphs(&["two", "The middle.", "The end."]),
        &paragraphs(&["two", "The middle.", "The end.", "Yes."]),
        &paragraphs(&[&pair, "The middle.", "The end."]),
        NAMES,
    );
    assert_eq!(
        out.text,
        paragraphs(&[&pair, "The middle.", "The end.", "Yes."])
    );
}

/// The two versions of an old pair are two readings of one stretch: a paragraph
/// both have is there once wherever it stands, a label too, and what only one
/// has stays in its order.
#[test]
fn an_old_pairs_versions_say_a_shared_paragraph_once() {
    for (first, second, both) in [
        (
            "start\n\nred\n\nend",
            "start\n\nblue\n\nend",
            "start\n\nred\n\nend\n\nblue",
        ),
        (
            "five\n\nred\n\nblue",
            "red\n\nblue\n\nsix",
            "five\n\nred\n\nblue\n\nsix",
        ),
        (
            "Ann\n\nNotes:\n\nwell",
            "Sam\n\nNotes:\n\nbadly",
            "Ann\n\nNotes:\n\nwell\n\nSam\n\nbadly",
        ),
        // Whole in the other, either way round, with its heading.
        (
            "## Plan\n\nred\n\nblue",
            "## Plan\n\nred",
            "## Plan\n\nred\n\nblue",
        ),
        (
            "## Plan\n\nred",
            "## Plan\n\nred\n\nblue",
            "## Plan\n\nred\n\nblue",
        ),
    ] {
        let out = merge_markdown(
            "one\n\ntwo\n",
            &format!("{}\n", block("one\n\ntwo", "three")),
            &format!("{}\n", block(first, second)),
            NAMES,
        )
        .text;
        // Less the blank lines a cut leaves.
        let lines = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        };
        let pair = &find_clashes(&out)[0];
        assert_eq!(lines(&pair.second), lines(both), "{out}");
    }
}

/// Headings, rules and code belong to what stands around them: each version of
/// an old pair keeps its own.
#[test]
fn an_old_pairs_versions_keep_their_own_headings_rules_and_code() {
    for own in ["## Plan", "---", "```\nrun\n```"] {
        let versions = [format!("{own}\n\ngo left"), format!("{own}\n\ngo right")];
        let out = merge_markdown(
            "one\n\ntwo\n",
            &format!("{}\n", block("one\n\ntwo", "three")),
            &format!("{}\n", block(&versions[0], &versions[1])),
            NAMES,
        );
        assert!(out.text.contains(&versions.join("\n\n")), "{}", out.text);
    }
}

/// The two versions of an old pair both have the first paragraphs.
#[test]
fn a_pair_that_goes_into_a_version_says_what_its_versions_share_once() {
    let out = merge_markdown(
        "one\n\ntwo\n",
        &format!("{}\n", block("one\n\ntwo", "three")),
        &format!(
            "{}\n\nsix\n",
            block("one\n\ntwo\n\nthree", "one\n\ntwo\n\nfive")
        ),
        NAMES,
    );
    assert_eq!(
        out.text,
        format!(
            "{}\n\nsix\n",
            block("one\n\ntwo\n\nthree", "one\n\ntwo\n\nthree\n\nfive")
        )
    );
}

#[test]
fn many_old_pairs_merge_in_time() {
    let pairs: Vec<String> = (0..1_500)
        .map(|i| {
            block(
                &format!("w{i} w{i}a w{i}b."),
                &format!("w{i}c w{i}d w{i}e."),
            )
        })
        .collect();
    let base = pairs.join("\n\n") + "\n";
    let rewrite = |who: &str| {
        (0..1_500)
            .map(|i| format!("{who}{i} {who}{i}a {who}{i}b."))
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n"
    };
    timed(&base, &rewrite("l"), &rewrite("p"));
}

#[test]
fn lists_that_met_when_a_paragraph_moved_are_one_change() {
    let (first, second) = ("- w1 w2 w3 w4 w5", "- w6 w7 w8 w9 w10");
    let base = paragraphs(&[first, "w11.", second, "w12."]);
    // With the paragraph gone from between them the two lists are one block,
    // which holds the text of both.
    let ours = paragraphs(&[first, second, "w11.", "w12."]);
    let theirs = paragraphs(&[second, "w11.", first]);
    check(&base, &ours, &theirs, "lists that met");
}

#[test]
fn a_block_split_and_moved_is_not_part_of_a_version() {
    let prose = "w4 w5 w6 w7 w8. The w9 w10 w11 w12 of it.";
    let code = "```\nw13 w14\n```";
    let table = "| a | b |\n| - | - |\n| w15 w16 w17 | x |";
    let base = paragraphs(&[prose, code, table]);
    let ours = paragraphs(&[
        code,
        "w4 w5 w6 w7 w8 w26.",
        "The w9 w10 w11 w12 of it.",
        table,
    ]);
    let theirs = paragraphs(&[code, prose, "> w27 w28 w29 w30"]);
    check(&base, &ours, &theirs, "split and moved");
}

#[test]
fn a_rewrite_run_into_the_next_paragraph_is_asked_about() {
    let base = paragraphs(&["万与丕东丣。", "个丱丸丿乆乍。"]);
    let ours = paragraphs(&["乔乢丕东丣。个丱丸丿乆乍。"]);
    let theirs = paragraphs(&["乩乷丕东丣。个丱丸丿乆乍。"]);
    let out = merge_markdown(&base, &ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        format!(
            "{}\n",
            block("乔乢丕东丣。个丱丸丿乆乍。", "乩乷丕东丣。个丱丸丿乆乍。")
        )
    );
}

#[test]
fn a_new_paragraph_above_a_list_stays_outside_its_clash() {
    let base = "1. w1\n2. w2 w3\n";
    let ours = "w4 w5.\n\n1. w2 w3\n2. w6 w7 w1\n";
    let theirs = "1. w1\n2. w2 w8\n";
    let text = check(base, ours, theirs, "above a list");
    assert!(text.starts_with("w4 w5.\n"), "{text}");
}

#[test]
fn a_short_sentence_with_a_changed_word_is_not_gone() {
    let base = "Why now? The plan is not ready.\n";
    let ours = "Why now? The plan is ready.\n";
    let theirs = paragraphs(&["1. Costs", "Why then? The plan is not ready."]);
    let out = merge_markdown(base, ours, &theirs, NAMES);
    assert_eq!(
        out.text,
        paragraphs(&["1. Costs", "Why then? The plan is ready."])
    );
}

#[test]
fn the_same_merge_gives_the_same_bytes_every_time() {
    let base = "## 。\t# . \\# $$";
    let ours = "## 。...\n\t# \n\n\\# . \\# $$";
    let theirs = "## 。\t# | a | b |. \\# aatitle: x\n$$";
    let first = merge_markdown(base, ours, theirs, NAMES).text;
    for _ in 0..200 {
        assert_eq!(merge_markdown(base, ours, theirs, NAMES).text, first);
    }
}

#[test]
fn a_paragraph_deleted_beside_a_new_sentence_is_not_part_of_it() {
    let clean = |base: &[&str], ours: &[&str], theirs: &[&str], want: &[&str]| {
        let (base, ours, theirs) = (paragraphs(base), paragraphs(ours), paragraphs(theirs));
        assert_eq!(
            merge_markdown(&base, &ours, &theirs, NAMES).text,
            paragraphs(want)
        );
        assert_eq!(
            merge_markdown(&base, &theirs, &ours, ("phone", "laptop")).text,
            paragraphs(want)
        );
    };
    let base = ["Buy the paint.", "Call Bo."];
    let ours = ["Buy the paint. Get white."];
    clean(&base, &ours, &["Buy the paint."], &ours);
    clean(
        &base,
        &ours,
        &["Buy the paint.", "Feed the cat.", "Call Bo."],
        &["Buy the paint. Get white.", "Feed the cat."],
    );
    // The same with the deleted paragraph above.
    clean(
        &["Call Bo.", "Buy the paint."],
        &["Get white. Buy the paint."],
        &["Buy the paint."],
        &["Get white. Buy the paint."],
    );
}

/// The merge of an old pair on each side: both go into versions of a new one.
/// `second` is a version of the other device's old pair, whose first version
/// is `go left`.
fn pair_into_a_version(second: &str) -> String {
    check_clash_pairs(&block("go left", second)).expect("a whole pair");
    merge_markdown(
        "one\n\ntwo\n",
        &format!("{}\n", block("one\n\ntwo", "three")),
        &format!("{}\n", block("go left", second)),
        NAMES,
    )
    .text
}

/// A Markdown reader makes no block of a link definition; it is still text a
/// person typed.
#[test]
fn a_link_definition_in_an_old_pair_is_not_dropped() {
    let out = pair_into_a_version("[maps]: https://example.com/maps\n\ngo left");
    assert!(out.contains("https://example.com/maps"), "{out}");
}

/// A version that opens with a rule and has a second one reads as frontmatter
/// when it is parsed by itself.
#[test]
fn text_between_two_rules_in_an_old_pair_is_not_dropped() {
    let out = pair_into_a_version("---\n\nkeys under the mat\n\n---\n\ngo left");
    assert!(out.contains("keys under the mat"), "{out}");
}

/// What one side holds twice and the other once is not made one.
#[test]
fn a_line_added_twice_on_one_side_and_once_on_the_other_stays_twice() {
    let out = merge_markdown(
        "one\n",
        &paragraphs(&["one", "mine", "milk", "and", "milk"]),
        &paragraphs(&["one", "yours", "milk", "also"]),
        NAMES,
    );
    assert_eq!(
        out.text,
        paragraphs(&[
            "one", "mine", "milk", "and", "milk", "yours", "milk", "also"
        ])
    );
}

/// Each person writes a section of their own that shares one plain line with
/// the other's. Written once, that line would leave the two sections mixed.
#[test]
fn two_new_sections_that_share_a_line_stay_whole() {
    let out = merge_markdown(
        "one\n",
        &paragraphs(&["one", "Monday.", "Notes:", "It went well."]),
        &paragraphs(&["one", "Friday.", "Notes:", "It went badly."]),
        NAMES,
    );
    for section in [
        "Monday.\n\nNotes:\n\nIt went well.",
        "Friday.\n\nNotes:\n\nIt went badly.",
    ] {
        assert!(out.text.contains(section), "{}", out.text);
    }
}

/// A link definition is no block, so it goes with the list it stands above or
/// in. The list says the same on both sides, and each side's edit of a link
/// must stay.
#[test]
fn link_definitions_above_a_list_each_keep_their_edit() {
    for base in [
        "[a]: https://a.example/old\n[b]: https://b.example/old\n\n- milk\n- eggs\n",
        "- milk\n\n  [a]: https://a.example/old\n  [b]: https://b.example/old\n\n- eggs\n",
        "- milk\n- eggs\n\n[a]: https://a.example/old\n[b]: https://b.example/old\n",
    ] {
        let ours = base.replace("a.example/old", "a.example/new");
        let theirs = base.replace("b.example/old", "b.example/new");
        let out = merge_markdown(base, &ours, &theirs, NAMES).text;
        assert!(out.contains("a.example/new"), "{out}");
        assert!(out.contains("b.example/new"), "{out}");
    }
}

/// Blocks, and text beside them that is no block. Each `%` becomes a word of
/// its own.
const SHAPES: [&str; 10] = [
    "[%]: https://example.com/%",
    "[%]: https://example.com/%\n[%]: https://example.com/%",
    "<!-- % % -->",
    "\n\n",
    "---\n%: %\n%: %\n---",
    "- % %\n- %\n  - % %",
    "- %\n\n  [%]: https://example.com/%\n- % %",
    "1. % %\n2. % %",
    "| % | % |\n| --- | --- |\n| % | % |",
    "% % %.",
];

/// Whether a run of letters and digits is one of the test's own words.
fn own_word(run: &str) -> bool {
    run.starts_with(char::is_alphabetic) && run.ends_with(|c: char| c.is_ascii_digit())
}

fn own_words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|run| own_word(run))
        .collect()
}

/// `line` with its word number `which`, or every one, typed over.
fn typed_over(line: &str, which: Option<usize>, word: &str) -> String {
    let (mut out, mut run, mut n) = (String::new(), String::new(), 0);
    for c in line.chars().chain([' ']) {
        if c.is_alphanumeric() {
            run.push(c);
            continue;
        }
        if own_word(&run) {
            if which.is_none_or(|which| which == n) {
                run = format!("{word}x{n}");
            }
            n += 1;
        }
        out.push_str(&run);
        out.push(c);
        run.clear();
    }
    out.pop();
    out
}

/// `text` after `edits` by `side`: each types over one word of a line, or adds
/// a line like it below.
fn edited(text: &str, side: &str, edits: &[(usize, bool)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (i, (at, adds)) in edits.iter().enumerate() {
        let with_words: Vec<usize> = (0..lines.len())
            .filter(|&l| !own_words(&lines[l]).is_empty())
            .collect();
        if with_words.is_empty() {
            break;
        }
        let line = with_words[at % with_words.len()];
        let word = format!("{side}{i}");
        if *adds {
            let new = typed_over(&lines[line], None, &word);
            lines.insert(line + 1, new);
        } else {
            let which = at / with_words.len() % own_words(&lines[line]).len();
            lines[line] = typed_over(&lines[line], Some(which), &word);
        }
    }
    lines.join("\n") + "\n"
}

/// Text that repeats, as people's does, and text a Markdown reader makes no
/// block of.
const SAID: [&str; 8] = [
    "milk",
    "Notes:",
    "- [ ]",
    "---",
    "## Monday",
    "go left",
    "[maps]: https://example.com/maps",
    "```\nmilk\n```",
];

/// A paragraph from [`SAID`], or a pair an earlier merge wrote of some.
fn added_block() -> impl Strategy<Value = String> {
    let version = || {
        prop::collection::vec(prop::sample::select(&SAID[..]), 1..4)
            .prop_map(|parts| parts.join("\n\n"))
    };
    prop_oneof![
        3 => prop::sample::select(&SAID[..]).prop_map(str::to_string),
        1 => (version(), version()).prop_map(|(a, b)| block(&a, &b)),
    ]
}

/// The note with each of `added` put in somewhere after its first paragraph.
fn with_added(base: &[String], added: &[(usize, String)]) -> String {
    let mut note = vec!["start".to_string()];
    note.extend_from_slice(base);
    for (at, block) in added {
        note.insert(1 + at % note.len(), block.clone());
    }
    note.join("\n\n") + "\n"
}

proptest! {
    /// Whatever stands above, between and below lists and tables, and whether
    /// it is a block or not: a word a side typed is in the merge, and so is
    /// every word neither side touched.
    #[test]
    fn no_word_is_lost_beside_a_list_or_table(
        shapes in prop::collection::vec((prop::sample::select(&SHAPES[..]), any::<bool>()), 1..6),
        ours in prop::collection::vec((0..64_usize, any::<bool>()), 1..4),
        theirs in prop::collection::vec((0..64_usize, any::<bool>()), 1..4),
    ) {
        let (mut base, mut n) = (String::new(), 0);
        for (shape, tight) in shapes {
            for c in shape.chars() {
                if c == '%' {
                    let _ = write!(base, "w{n}");
                    n += 1;
                } else {
                    base.push(c);
                }
            }
            base.push_str(if tight { "\n" } else { "\n\n" });
        }
        let (ours, theirs) = (edited(&base, "ours", &ours), edited(&base, "theirs", &theirs));
        let out = merge_markdown(&base, &ours, &theirs, NAMES).text;
        prop_assert_eq!(check_clash_pairs(&out), Ok(()), "{}", out);
        let (was, merged) = (own_words(&base), own_words(&out));
        let (one, two) = (own_words(&ours), own_words(&theirs));
        for word in one.union(&two) {
            let kept = one.contains(word) && two.contains(word);
            if kept || !was.contains(word) {
                prop_assert!(
                    merged.contains(word),
                    "lost {:?}\n--- base\n{}\n--- ours\n{}\n--- theirs\n{}\n--- merged\n{}",
                    word, base, ours, theirs, out
                );
            }
        }
    }

    /// Where both sides only add, every line of either is still in the merge,
    /// however often the same text is typed.
    #[test]
    fn every_line_either_side_typed_is_still_there(
        base in prop::collection::vec(added_block(), 0..3),
        ours in prop::collection::vec((0..8_usize, added_block()), 1..4),
        theirs in prop::collection::vec((0..8_usize, added_block()), 1..4),
    ) {
        let (before, ours, theirs) = (
            with_added(&base, &[]),
            with_added(&base, &ours),
            with_added(&base, &theirs),
        );
        let out = merge_markdown(&before, &ours, &theirs, NAMES).text;
        prop_assert_eq!(check_clash_pairs(&out), Ok(()), "{}", out);
        let merged: BTreeSet<&str> = out.lines().collect();
        for line in ours.lines().chain(theirs.lines()) {
            if !line.is_empty() && !line.contains("delu-clash") {
                prop_assert!(
                    merged.contains(line),
                    "lost {:?}\n--- ours\n{}\n--- theirs\n{}\n--- merged\n{}",
                    line, ours, theirs, out
                );
            }
        }
    }

    /// Without pairs, a line the note did not have stands in the merge at least
    /// as often as on the side that has it most: what a person typed twice is
    /// not made one. Of a line the note had already, one repeat can be missing
    /// (§3 "A line the note repeats"), but never all of them: see the test
    /// above.
    #[test]
    fn a_new_line_stands_as_often_as_a_side_typed_it(
        base in prop::collection::vec(prop::sample::select(&SAID[..]), 0..4),
        ours in prop::collection::vec((0..8_usize, prop::sample::select(&SAID[..])), 1..5),
        theirs in prop::collection::vec((0..8_usize, prop::sample::select(&SAID[..])), 1..5),
    ) {
        let owned = |added: &[(usize, &str)]| -> Vec<(usize, String)> {
            added.iter().map(|(at, text)| (*at, (*text).to_string())).collect()
        };
        let base: Vec<String> = base.iter().map(ToString::to_string).collect();
        let (before, ours, theirs) = (
            with_added(&base, &[]),
            with_added(&base, &owned(&ours)),
            with_added(&base, &owned(&theirs)),
        );
        let out = merge_markdown(&before, &ours, &theirs, NAMES).text;
        let times = |text: &str, line: &str| text.lines().filter(|l| *l == line).count();
        for side in [&ours, &theirs] {
            for line in side.lines().filter(|l| !l.is_empty() && times(&before, l) == 0) {
                prop_assert!(
                    times(&out, line) >= times(side, line),
                    "{:?} stands less often\n--- ours\n{}\n--- theirs\n{}\n--- merged\n{}",
                    line, ours, theirs, out
                );
            }
        }
    }
}
