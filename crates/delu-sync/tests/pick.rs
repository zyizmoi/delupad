//! Pick core over the public API only (history-scrub spec sections 4 and 6):
//! the property that guards the product rule — a composed result is made of
//! byte ranges copied whole from one of the two texts, nothing taken renders
//! B byte for byte, everything taken renders A, and the bytes outside taken
//! hunks are B's.
use delu_sync::{Grain, HunkId, compose, find_clashes, hunks, merge_markdown, render};
use std::collections::BTreeSet;

/// Deterministic generator (core tests take no randomness source; the seed
/// is the case index).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or_default()
    }

    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

const WORDS: &[&str] = &[
    "the",
    "cat",
    "sat.",
    "softly",
    "你好。",
    "world!",
    "😀",
    "end?",
    "x,",
    "**bold**",
    "plain",
];

fn sentence(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..3 + rng.below(6) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(WORDS[rng.below(WORDS.len())]);
    }
    out
}

fn paragraph(rng: &mut Rng) -> String {
    let mut out = sentence(rng);
    if rng.chance(50) {
        out.push(' ');
        out.push_str(&sentence(rng));
    }
    out
}

/// A note as paragraphs plus optional frontmatter lines, serialised with
/// the given line ending and optional BOM.
fn serialise(paras: &[String], fm: Option<&[String]>, crlf: bool, bom: bool) -> String {
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut out = String::new();
    if bom {
        out.push('\u{feff}');
    }
    if let Some(lines) = fm {
        out.push_str("---");
        out.push_str(eol);
        for line in lines {
            out.push_str(line);
            out.push_str(eol);
        }
        out.push_str("---");
        out.push_str(eol);
    }
    for (i, p) in paras.iter().enumerate() {
        if i > 0 {
            out.push_str(eol);
        }
        out.push_str(p);
        out.push_str(eol);
    }
    out
}

fn note(rng: &mut Rng) -> (Vec<String>, Option<Vec<String>>) {
    let paras: Vec<String> = (0..2 + rng.below(4)).map(|_| paragraph(rng)).collect();
    let fm = rng.chance(40).then(|| {
        ["mood: calm", "tag: one", "n: 3"]
            .iter()
            .filter(|_| rng.chance(60))
            .map(|s| (*s).to_string())
            .collect::<Vec<_>>()
    });
    (paras, fm)
}

/// A(maybe) mutated copy of a note's parts: words swapped, paragraphs
/// dropped, added and reordered, frontmatter keys changed or dropped.
fn mutate(
    rng: &mut Rng,
    paras: &[String],
    fm: Option<&Vec<String>>,
) -> (Vec<String>, Option<Vec<String>>) {
    let mut paras: Vec<String> = paras.to_vec();
    for p in &mut paras {
        if rng.chance(35) {
            *p = paragraph(rng);
        }
    }
    if rng.chance(25) && paras.len() > 1 {
        paras.remove(rng.below(paras.len()));
    }
    if rng.chance(25) {
        let at = rng.below(paras.len() + 1);
        paras.insert(at, paragraph(rng));
    }
    if rng.chance(15) && paras.len() > 2 {
        let a = rng.below(paras.len());
        let b = rng.below(paras.len());
        paras.swap(a, b);
    }
    let mut fm = fm.cloned();
    if rng.chance(30) {
        match &mut fm {
            Some(lines) => {
                for line in lines.iter_mut() {
                    if rng.chance(40) {
                        *line = format!("{}: changed", line.split(':').next().unwrap_or_default());
                    }
                }
                if rng.chance(30) {
                    lines.push("extra: new".to_string());
                }
                if rng.chance(20) && !lines.is_empty() {
                    lines.remove(rng.below(lines.len()));
                }
            }
            None => {
                fm = Some(vec!["mood: calm".to_string()]);
            }
        }
    }
    if rng.chance(8) {
        fm = None;
    }
    (paras, fm)
}

fn all_ids(h: &delu_sync::Hunks) -> BTreeSet<HunkId> {
    h.as_slice().iter().map(|x| x.id).collect()
}

#[test]
fn seeded_random_picks_hold_the_invariants() {
    for seed in 0..2000_u64 {
        let mut rng = Rng(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
        let (bps, bfm) = note(&mut rng);
        let (aps, afm) = mutate(&mut rng, &bps, bfm.as_ref());
        let b = serialise(&bps, bfm.as_deref(), rng.chance(40), rng.chance(15));
        let a = serialise(&aps, afm.as_deref(), rng.chance(40), rng.chance(15));
        let ctx = format!("seed {seed}\na={a:?}\nb={b:?}");

        let h = hunks(&a, &b);
        let ac = h.a_text();

        // Hunks are in reading order, monotonic in both texts, on char
        // boundaries, ids matching positions.
        let (mut pa, mut pb) = (0_usize, 0_usize);
        for (i, hunk) in h.as_slice().iter().enumerate() {
            assert_eq!(hunk.id.index(), i, "{ctx}");
            assert!(
                hunk.a.start >= pa && hunk.b.start >= pb,
                "monotonic: {ctx} {hunk:?}"
            );
            assert!(
                hunk.a.start <= hunk.a.end && hunk.b.start <= hunk.b.end,
                "{ctx}"
            );
            assert!(
                ac.is_char_boundary(hunk.a.start) && ac.is_char_boundary(hunk.a.end),
                "{ctx}"
            );
            assert!(
                b.is_char_boundary(hunk.b.start) && b.is_char_boundary(hunk.b.end),
                "{ctx}"
            );
            assert!(hunk.a.end <= ac.len() && hunk.b.end <= b.len(), "{ctx}");
            pa = hunk.a.end;
            pb = hunk.b.end;
        }

        // Random take-set; the render must equal an independent splice built
        // from the public hunk list alone: B everywhere except taken hunks,
        // which contribute their A bytes.
        let take: BTreeSet<HunkId> = h
            .as_slice()
            .iter()
            .filter(|_| rng.chance(50))
            .map(|x| x.id)
            .collect();
        let pieces = compose(&h, &take);
        for piece in &pieces {
            let (text, ok) = match piece.side {
                delu_sync::Side::A => (ac, piece.range.end <= ac.len()),
                delu_sync::Side::B => (b.as_str(), piece.range.end <= b.len()),
            };
            assert!(
                ok && text.is_char_boundary(piece.range.start),
                "piece in bounds: {ctx} {piece:?}"
            );
        }
        let rendered = render(ac, &b, &pieces).expect("composed pieces render");
        let mut expect = String::new();
        let mut cb = 0_usize;
        for hunk in h.as_slice() {
            expect.push_str(b.get(cb..hunk.b.start).unwrap_or_default());
            if take.contains(&hunk.id) {
                expect.push_str(ac.get(hunk.a.clone()).unwrap_or_default());
            } else {
                expect.push_str(b.get(hunk.b.clone()).unwrap_or_default());
            }
            cb = hunk.b.end;
        }
        expect.push_str(b.get(cb..).unwrap_or_default());
        assert_eq!(rendered, expect, "random picks splice exactly: {ctx}");

        // Nothing taken is B byte for byte (BOM, CRLF, frontmatter included);
        // everything taken is the converted A.
        let none = render(ac, &b, &compose(&h, &BTreeSet::new())).unwrap();
        assert_eq!(none, b, "none taken: {ctx}");
        let every = render(ac, &b, &compose(&h, &all_ids(&h))).unwrap();
        assert_eq!(every, ac, "all taken: {ctx}");
    }
}

#[test]
fn clash_pick_splice_takes_either_version_wholesale() {
    let merged = merge_markdown(
        "# T\n\nBase words here.\n",
        "# T\n\nOurs changed the words.\n",
        "# T\n\nTheirs other words entirely.\n",
        ("laptop", "phone"),
    );
    assert_eq!(
        merged.conflicts.len(),
        1,
        "same paragraph edited both ways clashes"
    );
    let found = find_clashes(&merged.text);
    assert_eq!(found.len(), 1);
    let c = &found[0];
    // A is the second version, B (the base for hunks) is the first version.
    let h = hunks(&c.second, &c.first);
    let splice = |take: &BTreeSet<HunkId>| {
        let picked = render(h.a_text(), &c.first, &compose(&h, take)).unwrap();
        format!(
            "{}{}{}",
            &merged.text[..c.range.start],
            picked,
            &merged.text[c.range.end..]
        )
    };
    let wholesale = |version: &str| {
        format!(
            "{}{}{}",
            &merged.text[..c.range.start],
            version,
            &merged.text[c.range.end..]
        )
    };
    assert_eq!(splice(&BTreeSet::new()), wholesale(&c.first));
    assert_eq!(splice(&all_ids(&h)), wholesale(&c.second));
}

#[test]
fn grains_cover_the_picker_gestures() {
    // One changed word inside a paragraph: a Words hunk in that block.
    let h = hunks("Keep.\n\nNew word here.\n", "Keep.\n\nOld word here.\n");
    assert_eq!(h.len(), 1);
    assert_eq!(h.as_slice()[0].grain, Grain::Words);
    // A paragraph only in A: a Block hunk.
    let h = hunks("Kept.\n\nAdded para.\n", "Kept.\n");
    assert_eq!(h.len(), 1);
    assert_eq!(h.as_slice()[0].grain, Grain::Block);
    assert!(h.as_slice()[0].b.is_empty());
    // A frontmatter key only in A: a FrontmatterKey hunk.
    let h = hunks("---\na: 1\nb: 2\n---\nBody.\n", "---\na: 1\n---\nBody.\n");
    assert_eq!(h.len(), 1);
    assert_eq!(h.as_slice()[0].grain, Grain::FrontmatterKey);
}
