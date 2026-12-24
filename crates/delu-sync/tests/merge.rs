//! Realistic merge scenarios and properties for `merge_markdown`.

// Reason: short names keep the scenario setups readable.
#![allow(clippy::many_single_char_names)]

use delu_sync::{ConflictLocation, merge_markdown};

const BASE: &str = "# Trip plan\n\nWe leave on Monday. Pack light.\n\nThe hotel is near the station. Breakfast is included.\n\n- tickets\n- passports\n\nBudget is tight.\n";

fn clean(base: &str, ours: &str, theirs: &str) -> String {
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.is_clean(), "unexpected conflict in: {}", out.text);
    out.text
}

#[test]
fn different_paragraphs_merge() {
    let ours = BASE.replace("We leave on Monday.", "We leave on Tuesday.");
    let theirs = BASE.replace("Budget is tight.", "Budget is 500 euros.");
    let want = BASE
        .replace("We leave on Monday.", "We leave on Tuesday.")
        .replace("Budget is tight.", "Budget is 500 euros.");
    assert_eq!(clean(BASE, &ours, &theirs), want);
    assert_eq!(clean(BASE, &theirs, &ours), want);
}

#[test]
fn adjacent_paragraphs_merge() {
    let ours = BASE.replace("Pack light.", "Pack very light.");
    let theirs = BASE.replace("near the station", "near the old station");
    let got = clean(BASE, &ours, &theirs);
    assert!(got.contains("Pack very light."));
    assert!(got.contains("near the old station"));
}

#[test]
fn same_paragraph_different_sentences_merge() {
    let ours = BASE.replace("Pack light.", "Pack a coat.");
    let theirs = BASE.replace("We leave on Monday.", "We leave on Sunday.");
    assert_eq!(
        clean(BASE, &ours, &theirs),
        BASE.replace("Pack light.", "Pack a coat.")
            .replace("We leave on Monday.", "We leave on Sunday.")
    );
}

#[test]
fn same_sentence_different_words_merge() {
    let base = "The quick brown fox jumps over the lazy dog.\n";
    let ours = "The quick red fox jumps over the lazy dog.\n";
    let theirs = "The quick brown fox jumps over the sleepy dog.\n";
    assert_eq!(
        clean(base, ours, theirs),
        "The quick red fox jumps over the sleepy dog.\n"
    );
}

#[test]
fn same_words_changed_differently_clash() {
    let ours = BASE.replace("We leave on Monday.", "We leave on Tuesday.");
    let theirs = BASE.replace("We leave on Monday.", "We leave on Friday.");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    let c = &out.conflicts[0];
    assert_eq!(c.location, ConflictLocation::Body);
    assert_eq!(c.base, "We leave on Monday.");
    assert_eq!(c.ours, "We leave on Tuesday.");
    assert_eq!(c.theirs, "We leave on Friday.");
    let clash = &out.text[c.range.clone()];
    assert_eq!(
        clash,
        "<!-- delu-clash -->We leave on Tuesday.<!-- delu-clash-also -->We leave on Friday.<!-- /delu-clash -->"
    );
    // Everything around the clash is untouched.
    assert!(out.text.starts_with("# Trip plan\n\n<!-- delu-clash -->"));
    assert!(out.text.ends_with("\n\nThe hotel is near the station. Breakfast is included.\n\n- tickets\n- passports\n\nBudget is tight.\n"));
    // The clash sits inline in its paragraph block.
    let doc = delu_md::parse(&out.text);
    assert!(doc.blocks()[1].text.contains("<!-- delu-clash -->"));
}

#[test]
fn delete_versus_edit_conflicts() {
    let ours = BASE
        .replace("Budget is tight.\n", "")
        .trim_end()
        .to_string()
        + "\n";
    let theirs = BASE.replace("Budget is tight.", "Budget is tight, 500 euros.");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    assert_eq!(out.conflicts[0].ours, "");
    assert_eq!(out.conflicts[0].theirs, "Budget is tight, 500 euros.");
    assert!(out.text.contains(
        "<!-- delu-clash -->\n<!-- delu-clash-also -->\nBudget is tight, 500 euros.\n<!-- /delu-clash -->"
    ));
    assert!(
        out.text
            .trim_end_matches(['\r', '\n'])
            .ends_with("<!-- /delu-clash -->")
    );
    // Swapping sides and names together gives the same bytes.
    let swapped = merge_markdown(BASE, &theirs, &ours, ("phone", "laptop"));
    assert_eq!(swapped.text, out.text);
    assert_eq!(swapped.conflicts[0].ours, "");
}

#[test]
fn delete_in_the_middle_versus_edit_keeps_following_block_separate() {
    let ours = BASE.replace("- tickets\n- passports\n\n", "");
    let theirs = BASE.replace("- passports", "- passports and visas");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    let doc = delu_md::parse(&out.text);
    let last = doc.blocks().last().map(|b| b.text.clone());
    assert_eq!(last.as_deref(), Some("Budget is tight."));
}

#[test]
fn both_delete_the_same_block() {
    let ours = BASE.replace("Budget is tight.\n", "");
    assert_eq!(clean(BASE, &ours, &ours.clone()), ours);
    let theirs = ours.replace("# Trip plan", "# Trip");
    assert_eq!(
        clean(BASE, &ours, &theirs),
        ours.replace("# Trip plan", "# Trip")
    );
}

#[test]
fn insertions_at_different_spots_merge() {
    let ours = BASE.replace("# Trip plan\n\n", "# Trip plan\n\nIntro.\n\n");
    let theirs = format!("{BASE}\nPS: bring snacks.\n");
    let got = clean(BASE, &ours, &theirs);
    assert!(got.starts_with("# Trip plan\n\nIntro.\n\nWe leave"));
    assert!(got.ends_with("Budget is tight.\n\nPS: bring snacks.\n"));
}

#[test]
fn identical_insertions_at_same_spot_merge() {
    let ours = BASE.replace("Budget is tight.", "Intro.\n\nBudget is tight.");
    assert_eq!(clean(BASE, &ours, &ours.clone()), ours);
}

#[test]
fn different_insertions_at_same_spot_both_kept() {
    // §3.3: inserts at one anchor never conflict; ours comes first until device
    // names reach merge_markdown (slice 2).
    let ours = BASE.replace("Budget is tight.", "Ours first.\n\nBudget is tight.");
    let theirs = BASE.replace("Budget is tight.", "Theirs first.\n\nBudget is tight.");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert!(out.is_clean(), "{}", out.text);
    let ours_at = out.text.find("Ours first.").expect("ours kept");
    let theirs_at = out.text.find("Theirs first.").expect("theirs kept");
    assert!(ours_at < theirs_at, "{}", out.text);
    assert!(out.text.ends_with("\n\nBudget is tight.\n"));
}

#[test]
fn inserts_in_one_paragraph_at_same_spot_both_kept() {
    let base = "Hello world.\n";
    let out = merge_markdown(
        base,
        "Hello big world.\n",
        "Hello small world.\n",
        ("laptop", "phone"),
    );
    assert!(out.is_clean(), "{}", out.text);
    assert_eq!(out.text, "Hello big small world.\n");
}

#[test]
fn crlf_notes_keep_crlf() {
    let crlf = |s: &str| s.replace('\n', "\r\n");
    let base = crlf(BASE);
    let ours = crlf(&BASE.replace("Monday", "Tuesday"));
    let theirs = crlf(&BASE.replace("tight", "loose"));
    let got = clean(&base, &ours, &theirs);
    assert_eq!(
        got,
        crlf(&BASE.replace("Monday", "Tuesday").replace("tight", "loose"))
    );
    assert_eq!(got.matches('\n').count(), got.matches("\r\n").count());
}

#[test]
fn crlf_conflict_clash_uses_crlf() {
    let crlf = |s: &str| s.replace('\n', "\r\n");
    let out = merge_markdown(
        &crlf(BASE),
        &crlf(&BASE.replace("Monday", "Tuesday")),
        &crlf(&BASE.replace("Monday", "Friday")),
        ("laptop", "phone"),
    );
    assert_eq!(out.conflicts.len(), 1);
    assert_eq!(
        out.text.matches('\n').count(),
        out.text.matches("\r\n").count()
    );
    assert!(out.text[out.conflicts[0].range.clone()].starts_with("<!-- delu-clash -->"));
}

#[test]
fn mixed_line_endings_follow_ours() {
    let ours = BASE.replace('\n', "\r\n").replace("Monday", "Tuesday");
    let theirs = BASE.replace("tight", "loose");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert!(out.is_clean());
    assert_eq!(
        out.text,
        BASE.replace("Monday", "Tuesday")
            .replace("tight", "loose")
            .replace('\n', "\r\n")
    );
    // Conflict ranges still point at the clash pair after conversion.
    let theirs = BASE.replace("Monday", "Friday");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    assert!(out.text[out.conflicts[0].range.clone()].starts_with("<!-- delu-clash -->"));
}

#[test]
fn untouched_blocks_are_byte_identical() {
    let base = "---\ntitle:   Odd\n---\n\n\n#  Heading with  spaces  \n\n\n\nPara with trailing spaces   \n\n```rust\nfn  main( ) {}\n```\n\n|a|b|\n|-|-|\n|1|2|\n\nLast one.";
    let ours = base.replace("Last one.", "Last one!");
    let theirs = base.replace("Para with", "Paragraph with");
    let want = base
        .replace("Last one.", "Last one!")
        .replace("Para with", "Paragraph with");
    assert_eq!(clean(base, &ours, &theirs), want);
}

#[test]
fn frontmatter_tags_added_on_both_sides() {
    let base = "---\ntitle: Note\ntags:\n  - idea\n---\n\nBody.\n";
    let ours = base.replace("  - idea\n", "  - idea\n  - travel\n");
    let theirs = base
        .replace("  - idea\n", "  - idea\n  - food\n")
        .replace("Body.", "Body text.");
    assert_eq!(
        clean(base, &ours, &theirs),
        "---\ntitle: Note\ntags:\n  - idea\n  - travel\n  - food\n---\n\nBody text.\n"
    );
}

#[test]
fn frontmatter_inline_tags_and_removal() {
    let base = "---\ntags: [a, b]\n---\nText\n";
    let ours = base.replace("[a, b]", "[a, b, c]");
    let theirs = base.replace("[a, b]", "[a]");
    assert_eq!(
        clean(base, &ours, &theirs),
        "---\ntags: [a, c]\n---\nText\n"
    );
}

#[test]
fn frontmatter_different_keys_and_crlf() {
    let base = "---\r\ntitle: A\r\nstatus: draft\r\n---\r\n\r\nBody.\r\n";
    let ours = base.replace("title: A", "title: B");
    let theirs = base.replace("draft", "done");
    assert_eq!(
        clean(base, &ours, &theirs),
        "---\r\ntitle: B\r\nstatus: done\r\n---\r\n\r\nBody.\r\n"
    );
}

#[test]
fn bom_frontmatter_and_divergent_body_merge_stays_byte_exact() {
    for eol in ["\n", "\r\n"] {
        let base = format!("\u{feff}---{eol}title: T{eol}---{eol}{eol}One. Two.{eol}");
        let ours = base.replace("One.", "One!");
        let theirs = base.replace("Two.", "Two!");
        let want = format!("\u{feff}---{eol}title: T{eol}---{eol}{eol}One! Two!{eol}");
        assert_eq!(clean(&base, &ours, &theirs), want, "eol {eol:?}");
    }
}

#[test]
fn bom_frontmatter_and_divergent_keys_merge_stays_byte_exact() {
    for eol in ["\n", "\r\n"] {
        let base =
            format!("\u{feff}---{eol}title: T{eol}status: draft{eol}---{eol}{eol}Body.{eol}");
        let ours = base.replace("title: T", "title: B");
        let theirs = base.replace("draft", "done");
        let want = format!("\u{feff}---{eol}title: B{eol}status: done{eol}---{eol}{eol}Body.{eol}");
        assert_eq!(clean(&base, &ours, &theirs), want, "eol {eol:?}");
    }
}

#[test]
fn a_bom_note_without_frontmatter_does_not_gain_a_second_bom_on_merge() {
    for eol in ["\n", "\r\n"] {
        let base = format!("\u{feff}One. Two.{eol}");
        let ours = base.replace("One.", "OneX.");
        let theirs = base.replace("Two.", "TwoX.");
        let want = format!("\u{feff}OneX. TwoX.{eol}");
        let got = clean(&base, &ours, &theirs);
        assert_eq!(got, want, "eol {eol:?}");
        assert_eq!(got.matches('\u{feff}').count(), 1);
        assert!(got.starts_with('\u{feff}'));
    }
}

#[test]
fn frontmatter_added_on_one_side() {
    let ours = format!("---\ntags: [x]\n---\n\n{BASE}");
    let theirs = BASE.replace("Monday", "Friday");
    let got = clean(BASE, &ours, &theirs);
    assert!(got.starts_with("---\ntags: [x]\n---\n\n# Trip plan"));
    assert!(got.contains("Friday"));
}

#[test]
fn frontmatter_scalar_conflict_keeps_both_values() {
    let base = "---\ntitle: A\n---\n\nBody.\n";
    let ours = base.replace("title: A", "title: B");
    let theirs = base.replace("title: A", "title: C");
    let out = merge_markdown(base, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    let c = &out.conflicts[0];
    assert_eq!(c.location, ConflictLocation::Property("title".into()));
    assert_eq!(
        (c.ours.as_str(), c.theirs.as_str()),
        ("title: B", "title: C")
    );
    assert!(
        out.text
            .starts_with("---\ntitle: B\n---\n<!-- delu-clash -->")
    );
    assert!(out.text[c.range.clone()].contains("title: C"));
    assert!(out.text.ends_with("\n\nBody.\n"));
    // Still a valid note: frontmatter intact, clash token parsed as a block.
    let doc = delu_md::parse(&out.text);
    assert!(doc.frontmatter().is_some());
    assert!(doc.blocks()[0].text.contains("<!-- delu-clash -->"));
}

#[test]
fn empty_and_tiny_inputs() {
    assert_eq!(clean("", "a\n", ""), "a\n");
    assert_eq!(clean("", "", "b\n"), "b\n");
    // Both sides created the whole text: one clash pair around both (§5).
    let out = merge_markdown("", "a\n", "b\n", ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1, "{}", out.text);
    assert_eq!(
        out.text,
        "<!-- delu-clash -->\na\n<!-- delu-clash-also -->\nb\n<!-- /delu-clash -->\n"
    );
    assert_eq!(
        clean("x", "x\n\ny", "z\n\nx".trim_start_matches("z\n\n")),
        "x\n\ny"
    );
}

#[test]
fn unicode_text() {
    let base = "Café ouvert. 日本語のテキスト。\n";
    let ours = base.replace("Café", "Café très");
    let theirs = base.replace("日本語", "日本語と英語");
    assert_eq!(
        clean(base, &ours, &theirs),
        "Café très ouvert. 日本語と英語のテキスト。\n"
    );
}

#[test]
fn conflict_regions_are_ordered_and_disjoint() {
    let ours = BASE.replace("Monday", "Tuesday").replace("tight", "loose");
    let theirs = BASE.replace("Monday", "Friday").replace("tight", "huge");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 2);
    assert!(out.conflicts[0].range.end <= out.conflicts[1].range.start);
    for c in &out.conflicts {
        assert!(out.text[c.range.clone()].starts_with("<!-- delu-clash -->"));
    }
    assert!(out.text.contains("- tickets\n- passports"));
}

// ---- properties, with a tiny deterministic generator ----

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next()).unwrap_or(0) % n.max(1)
    }
}

const WORDS: [&str; 8] = [
    "alpha", "beta", "gamma", "delta", "ink", "river", "stone", "Zebra",
];

fn paragraph(rng: &mut Rng) -> String {
    let sentences = 1 + rng.below(3);
    (0..sentences)
        .map(|_| {
            let n = 2 + rng.below(5);
            let ws: Vec<&str> = (0..n).map(|_| WORDS[rng.below(WORDS.len())]).collect();
            format!("{}.", ws.join(" "))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn note(rng: &mut Rng, eol: &str) -> String {
    let n = 1 + rng.below(6);
    let mut paras: Vec<String> = (0..n).map(|_| paragraph(rng)).collect();
    if rng.below(2) == 0 {
        paras.insert(0, format!("# Title {}", rng.below(100)));
    }
    let fm = if rng.below(3) == 0 {
        "---\ntags: [a, b]\n---\n\n"
    } else {
        ""
    };
    format!("{fm}{}\n", paras.join("\n\n")).replace('\n', eol)
}

fn edit_note(rng: &mut Rng, s: &str) -> String {
    let mut paras: Vec<String> = s.split("\n\n").map(str::to_string).collect();
    match rng.below(3) {
        0 => {
            let i = rng.below(paras.len());
            paras[i].push_str(" Extra words.");
        }
        1 => {
            let i = rng.below(paras.len());
            paras.insert(i, paragraph(rng));
        }
        _ => {
            if paras.len() > 1 {
                paras.remove(rng.below(paras.len()));
            }
        }
    }
    paras.join("\n\n")
}

/// A richer note shape for the swap/nothing-lost properties (review M5):
/// frontmatter scalars, headings, lists, tables, fences and quotes.
fn rich_note(rng: &mut Rng, eol: &str) -> String {
    let mut blocks: Vec<String> = Vec::new();
    if rng.below(3) == 0 {
        let mood = ["calm", "bright", "low"][rng.below(3)];
        blocks.push(format!("---\nmood: {mood}\ntags: [a]\n---"));
    }
    if rng.below(2) == 0 {
        blocks.push(format!("# Title {}", rng.below(100)));
    }
    for _ in 0..=rng.below(4) {
        blocks.push(paragraph(rng));
    }
    if rng.below(2) == 0 {
        blocks.push("- item one\n- item two".to_string());
    }
    if rng.below(3) == 0 {
        blocks.push("| a | b |\n| - | - |\n| 1 | 2 |".to_string());
    }
    if rng.below(3) == 0 {
        blocks.push("```\ncode x\n```".to_string());
    }
    if rng.below(3) == 0 {
        blocks.push("> quoted words here.".to_string());
    }
    format!("{}\n", blocks.join("\n\n")).replace('\n', eol)
}

/// One rich edit: replace a word in place with a unique marker, append a
/// marker sentence, insert a paragraph, or delete a block.
fn edit_rich(rng: &mut Rng, s: &str) -> String {
    let crlf = s.contains("\r\n");
    let flat = s.replace("\r\n", "\n");
    let mut blocks: Vec<String> = flat
        .trim_end_matches('\n')
        .split("\n\n")
        .map(str::to_string)
        .collect();
    if blocks.is_empty() {
        blocks.push(String::new());
    }
    let i = rng.below(blocks.len());
    let marker = format!("zx{}", rng.below(100_000));
    if blocks[i].starts_with("---") {
        // Frontmatter edits change the mood value; appending past the fence
        // would make the head unparsable, which is not a shape sync produces.
        if let Some(pos) = blocks[i].find("mood:") {
            let line_start = blocks[i][..pos].rfind('\n').map_or(0, |p| p + 1);
            let line_end = blocks[i][pos..]
                .find('\n')
                .map_or(blocks[i].len(), |p| pos + p);
            blocks[i].replace_range(line_start..line_end, &format!("mood: {marker}"));
        }
    } else {
        match rng.below(4) {
            0 => {
                let mut words: Vec<&str> = blocks[i].split(' ').collect();
                if words.len() > 1 {
                    let w = rng.below(words.len());
                    words[w] = &marker;
                    blocks[i] = words.join(" ");
                } else {
                    blocks[i] = format!("{} {marker}", blocks[i]);
                }
            }
            1 => {
                use std::fmt::Write as _;
                let _ = write!(blocks[i], " {marker}.");
            }
            2 => blocks.insert(i, paragraph(rng)),
            _ => {
                if blocks.len() > 1 {
                    blocks.remove(i);
                } else {
                    blocks[i] = marker;
                }
            }
        }
    }
    let out = blocks.join("\n\n") + "\n";
    if crlf { out.replace('\n', "\r\n") } else { out }
}

#[test]
fn property_identity_laws() {
    let mut rng = Rng(7);
    for case in 0..300 {
        let eol = if case % 4 == 0 { "\r\n" } else { "\n" };
        let base = note(&mut rng, eol);
        let x = edit_note(&mut rng, &base);
        let y = edit_note(&mut rng, &base);
        assert_eq!(
            merge_markdown(&base, &x, &base, ("laptop", "phone")).text,
            x,
            "merge(base, x, base)"
        );
        assert_eq!(
            merge_markdown(&base, &base, &y, ("laptop", "phone")).text,
            y,
            "merge(base, base, y)"
        );
        assert_eq!(
            merge_markdown(&base, &x, &x, ("laptop", "phone")).text,
            x,
            "merge(base, x, x)"
        );
        assert!(merge_markdown(&base, &x, &x, ("laptop", "phone")).is_clean());
    }
}

#[test]
fn property_edits_to_distant_paragraphs_compose() {
    let mut rng = Rng(99);
    for _ in 0..200 {
        let n = 5 + rng.below(4);
        let paras: Vec<String> = (0..n).map(|_| paragraph(&mut rng)).collect();
        let i = rng.below(n - 2);
        let j = i + 2 + rng.below(n - i - 2);
        let join = |p: &[String]| format!("{}\n", p.join("\n\n"));
        let mut a = paras.clone();
        a[i].push_str(" Ours.");
        let mut b = paras.clone();
        b[j].push_str(" Theirs.");
        let mut both = paras.clone();
        both[i].push_str(" Ours.");
        both[j].push_str(" Theirs.");
        let out = merge_markdown(&join(&paras), &join(&a), &join(&b), ("laptop", "phone"));
        assert!(out.is_clean());
        assert_eq!(out.text, join(&both));
        let out = merge_markdown(&join(&paras), &join(&b), &join(&a), ("laptop", "phone"));
        assert_eq!(out.text, join(&both));
    }
}

#[test]
fn property_merge_never_loses_a_side() {
    // Whatever happens, nothing either side kept is lost: the multiset leg below
    // counts words, and every clash span keeps both versions whole.
    let mut rng = Rng(2024);
    for _ in 0..200 {
        let base = rich_note(&mut rng, "\n");
        let x = edit_rich(&mut rng, &base);
        let y = edit_rich(&mut rng, &base);
        let out = merge_markdown(&base, &x, &y, ("laptop", "phone"));
        // Multiset leg (M5): a word neither side removed survives at least the
        // smaller count, and every word a side added survives at least once.
        let counts = |s: &str| -> std::collections::HashMap<String, usize> {
            let mut m = std::collections::HashMap::new();
            for w in s.split_whitespace() {
                *m.entry(w.to_string()).or_insert(0) += 1;
            }
            m
        };
        let (bc, xc, yc) = (counts(&base), counts(&x), counts(&y));
        let stripped = out
            .text
            .replace("<!-- delu-clash -->", " ")
            .replace("<!-- delu-clash-also -->", " ")
            .replace("<!-- /delu-clash -->", " ");
        let oc = counts(&stripped);
        for (side_counts, other_counts) in [(&xc, &yc), (&yc, &xc)] {
            for (w, c) in side_counts {
                let base_n = bc.get(w).copied().unwrap_or(0);
                let must = if *c >= base_n && other_counts.get(w).copied().unwrap_or(0) >= base_n {
                    (*c).min(*other_counts.get(w).unwrap_or(&0))
                } else {
                    0
                };
                assert!(
                    oc.get(w).copied().unwrap_or(0) >= must,
                    "lost {w}: side={c} other={:?} out={:?}\nbase={base:?}\nx={x:?}\ny={y:?}\nout={:?}",
                    other_counts.get(w),
                    oc.get(w),
                    out.text
                );
                if *c > bc.get(w).copied().unwrap_or(0) {
                    assert!(
                        oc.contains_key(w),
                        "added word {w} lost\nbase={base:?}\nx={x:?}\ny={y:?}\nout={:?}",
                        out.text
                    );
                }
            }
        }
        // Clash spans keep both versions whole once tokens are stripped (§10.3).
        // Clean composition can fuse two sides' edits into one paragraph, so a
        // modified paragraph need not survive verbatim; the multiset leg above
        // is the count check for composed text.
        for c in &out.conflicts {
            assert!(
                c.ours.is_empty() || stripped.contains(&c.ours),
                "clash version lost: {:?}\nbase={base:?}\nx={x:?}\ny={y:?}\nout={:?}",
                c.ours,
                out.text
            );
            assert!(
                c.theirs.is_empty() || stripped.contains(&c.theirs),
                "clash version lost: {:?}\nbase={base:?}\nx={x:?}\ny={y:?}\nout={:?}",
                c.theirs,
                out.text
            );
        }
    }
}

#[test]
fn frontmatter_deleted_on_one_side_keeps_the_fence_line_break() {
    // B10 C03-01: the merged head ends at `---` with no break; a body from the
    // side without frontmatter must not glue onto the fence.
    let base = "---\ntags: [a]\nmood: calm\n---\n\n# Title\n\nText.\n";
    let deleted = "# Title\n\nText.\n";
    let edited = base.replace("mood: calm", "mood: happy");
    for (ours, theirs) in [(deleted, edited.as_str()), (edited.as_str(), deleted)] {
        let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
        assert!(out.is_clean(), "unexpected conflict in: {}", out.text);
        assert_eq!(
            out.text, "---\nmood: happy\n---\n# Title\n\nText.\n",
            "ours={ours:?} theirs={theirs:?}"
        );
        assert_eq!(
            delu_md::frontmatter_get(&out.text, "mood").as_deref(),
            Some("happy")
        );
    }
}

#[test]
fn frontmatter_added_with_first_block_edit_keeps_fence_line_break() {
    // B10 C03-01: the merged head ends at `---` with no break; the body piece
    // after a one-sided head must not glue onto the fence.
    let base = "Milk and eggs.\n";
    let ours = "Oat milk and eggs.\n";
    let theirs = "---\ntags: [shop]\n---\nMilk and eggs.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.is_clean(), "{}", out.text);
    assert_eq!(out.text, "---\ntags: [shop]\n---\nOat milk and eggs.\n");
    assert!(delu_md::parse(&out.text).frontmatter().is_some());
}

#[test]
fn duplicated_frontmatter_key_is_kept_whole_and_reported() {
    // B10 C03-04: key-by-key merging wrote the first entry twice and dropped
    // the second; a duplicated key now stays whole and reports a conflict.
    let base = "---\nnote: first\nnote: second\nmood: calm\n---\n\nBody.\n";
    let ours = base.replace("mood: calm", "mood: happy");
    let theirs = base.replace("mood: calm", "mood: tired");
    let out = merge_markdown(base, &ours, &theirs, ("laptop", "phone"));
    let head = out.text.split("\n---\n").next().unwrap_or("");
    assert_eq!(head.matches("note: first").count(), 1, "{}", out.text);
    assert!(head.contains("note: second"), "{}", out.text);
    assert!(
        out.conflicts
            .iter()
            .any(|c| c.location == ConflictLocation::Property("note".into())),
        "{:?}",
        out.conflicts
    );
}

#[test]
fn two_property_conflicts_are_separated_by_blank_lines() {
    // B10 C03-07: back-to-back property pairs would read as one stretch.
    let base = "---\ntitle: A\nmood: calm\n---\n\nBody.\n";
    let ours = "---\ntitle: B\nmood: happy\n---\n\nBody.\n";
    let theirs = "---\ntitle: C\nmood: tired\n---\n\nBody.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 2);
    assert_eq!(delu_sync::find_clashes(&out.text).len(), 2);
    assert!(
        out.text.contains("\n\n<!-- delu-clash -->\nmood: tired"),
        "{}",
        out.text
    );
}

#[test]
fn indented_block_conflict_clash_is_findable_and_keeps_indent() {
    // B10 C03-03: the clash pair stays findable and both versions keep their
    // first-line indentation.
    let base = "# T\n\n    code one\n\nAfter.\n";
    let ours = "# T\n\n    code ours\n\nAfter.\n";
    let theirs = "# T\n\n    code theirs\n\nAfter.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1, "{}", out.text);
    let found = delu_sync::find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "    code ours");
    assert_eq!(found[0].second, "    code theirs");
    assert_eq!(found[0].range, out.conflicts[0].range);
}

/// Merge asymmetry (found by the prune property leg, inj5): both sides insert
/// different lines at the same anchor against a one-line base, and one side's
/// insert is a prefix of the other's. Fixed by sync-no-conflicts §3.3
/// (slice 1): a pure-insert group never conflicts, and a prefix loses to the
/// longer sequence, so both orders merge clean to the superset.
#[test]
fn superset_same_chunk_insert_agrees_both_orders() {
    let base = "keep header\n";
    let subset = "keep header\nPR-line-one\n";
    let superset = "keep header\nPR-line-one\nPR-line-two\n";
    let ours_superset = merge_markdown(base, superset, subset, ("laptop", "phone"));
    let theirs_superset = merge_markdown(base, subset, superset, ("laptop", "phone"));
    assert!(
        ours_superset.conflicts.is_empty() && theirs_superset.conflicts.is_empty(),
        "superset insert merges clean either way: ours={ours_superset:?} theirs={theirs_superset:?}"
    );
    assert_eq!(ours_superset.text, superset);
    assert_eq!(theirs_superset.text, superset);
}

#[test]
fn property_word_merge_agrees_with_sides_swapped() {
    // Sync-no-conflicts §10.1 (slice 1, word level): merged bytes are identical
    // with sides swapped and names swapped with them, seeded like the other
    // property tests here. The full-note form arrives with device names in
    // merge_markdown (slice 2).
    let mut rng = Rng(2024);
    for _ in 0..200 {
        let base = note(&mut rng, "\n");
        let x = edit_note(&mut rng, &base);
        let y = edit_note(&mut rng, &base);
        let forward = delu_sync::merge_words(&base, &x, &y, ("laptop", "phone"));
        let swapped = delu_sync::merge_words(&base, &y, &x, ("phone", "laptop"));
        assert_eq!(forward, swapped, "base={base:?} x={x:?} y={y:?}");
        let forward = delu_sync::merge_words(&base, &x, &y, ("phone", "laptop"));
        let swapped = delu_sync::merge_words(&base, &y, &x, ("laptop", "phone"));
        assert_eq!(forward, swapped, "base={base:?} x={x:?} y={y:?}");
    }
}

#[test]
fn clash_result_merges_against_itself() {
    // §10.4: re-merging a clash result against itself is clean and byte-exact,
    // and a one-sided edit of it merges cleanly either way round.
    let ours = BASE.replace("Monday", "Tuesday");
    let theirs = BASE.replace("Monday", "Friday");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    let again = merge_markdown(&out.text, &out.text, &out.text, ("laptop", "phone"));
    assert!(again.is_clean());
    assert_eq!(again.text, out.text);
    let edited = out
        .text
        .replace("We leave on Tuesday.", "We leave on Wednesday.");
    assert_eq!(
        merge_markdown(&out.text, &edited, &out.text, ("laptop", "phone")).text,
        edited
    );
    assert_eq!(
        merge_markdown(&out.text, &out.text, &edited, ("laptop", "phone")).text,
        edited
    );
}

#[test]
fn property_full_note_swap_identical_bytes() {
    // §10.1 (slice 2): merged bytes — clash spans included — are identical with
    // sides swapped and names swapped with them, on the seeded generators.
    let mut rng = Rng(2024);
    for case in 0..200 {
        let eol = if case % 4 == 0 { "\r\n" } else { "\n" };
        let base = rich_note(&mut rng, eol);
        let x = edit_rich(&mut rng, &base);
        let y = edit_rich(&mut rng, &base);
        let forward = merge_markdown(&base, &x, &y, ("laptop", "phone"));
        let swapped = merge_markdown(&base, &y, &x, ("phone", "laptop"));
        assert_eq!(
            forward, swapped,
            "case={case} base={base:?} x={x:?} y={y:?}"
        );
        // Equal names fall back to byte order of the texts, still swap-stable.
        let forward = merge_markdown(&base, &x, &y, ("dev", "dev"));
        let swapped = merge_markdown(&base, &y, &x, ("dev", "dev"));
        assert_eq!(forward, swapped, "equal names case={case}");
    }
}

#[test]
fn frontmatter_list_order_is_swap_stable() {
    // §3.6: base items in base order, then additions per side in device-name
    // order, removals from either side applied.
    let base = "---\ntags: [a, b]\n---\n\nBody.\n";
    let ours = "---\ntags: [b, x]\n---\n\nBody.\n";
    let theirs = "---\ntags: [a, y]\n---\n\nBody.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.text.contains("tags: [x, y]"), "{}", out.text);
    let swapped = merge_markdown(base, theirs, ours, ("phone", "laptop"));
    assert_eq!(swapped.text, out.text);

    let ours = "---\ntags: [b, a, c]\n---\n\nBody.\n";
    let theirs = "---\ntags: [a, b, d]\n---\n\nBody ours.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.text.contains("tags: [a, b, c, d]"), "{}", out.text);
}

#[test]
fn clash_cases_keep_both_versions() {
    use delu_sync::find_clashes;
    // Punctuation-only clash lands in the sentence pair.
    let out = merge_markdown("Wait.\n", "Wait!\n", "Wait?\n", ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(
        (found[0].first.as_str(), found[0].second.as_str()),
        ("Wait!", "Wait?")
    );

    // A link edited on both sides keeps each link intact in its own version.
    let out = merge_markdown(
        "See [[Page]].\n",
        "See [[Other]].\n",
        "See [[Third]].\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "See [[Other]].");
    assert_eq!(found[0].second, "See [[Third]].");

    // A list item both sides changed differently pairs as whole items.
    let out = merge_markdown(
        "# T\n\n- uno\n- two\n",
        "# T\n\n- eins\n- two\n",
        "# T\n\n- un\n- two\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "eins");
    assert_eq!(found[0].second, "un");
    assert!(
        out.text.contains("- <!-- delu-clash -->eins"),
        "{}",
        out.text
    );

    // Different items inserted at the same anchor are kept both, clean.
    let out = merge_markdown(
        "# T\n\n- a\n",
        "# T\n\n- a\n- b\n",
        "# T\n\n- a\n- c\n",
        ("laptop", "phone"),
    );
    assert!(out.is_clean(), "{}", out.text);
    assert!(out.text.contains("- b\n- c\n"), "{}", out.text);

    // A table cell clash keeps both whole tables.
    let out = merge_markdown(
        "|a|b|\n|-|-|\n|1|2|\n",
        "|a|b|\n|-|-|\n|9|2|\n",
        "|a|b|\n|-|-|\n|8|2|\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("|9|2|"), "{}", out.text);
    assert!(found[0].second.contains("|8|2|"), "{}", out.text);

    // A code fence clash keeps both fences intact.
    let out = merge_markdown(
        "```\ncode x\n```\n",
        "```\ncode y\n```\n",
        "```\ncode z\n```\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("```\ncode y\n```"), "{}", out.text);
    assert!(found[0].second.contains("```\ncode z\n```"), "{}", out.text);

    // A BOM survives a clash exactly once.
    let out = merge_markdown(
        "\u{feff}One.\n",
        "\u{feff}Ours.\n",
        "\u{feff}Theirs.\n",
        ("laptop", "phone"),
    );
    assert_eq!(out.text.matches('\u{feff}').count(), 1, "{}", out.text);
    assert_eq!(find_clashes(&out.text).len(), 1, "{}", out.text);
}

#[test]
fn mark_round_trips_and_orphans_are_content() {
    use delu_sync::find_clashes;
    // Merge output scans back to the same spans, ranges and versions.
    let ours = BASE.replace("Budget is tight.", "");
    let theirs = BASE.replace("Budget is tight.", "Budget is tight, 500 euros.");
    let out = merge_markdown(BASE, &ours, &theirs, ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), out.conflicts.len());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].range, out.conflicts[0].range);
    assert_eq!(found[0].first, out.conflicts[0].ours);
    assert_eq!(found[0].second, out.conflicts[0].theirs);

    // An unpaired token is an ordinary comment.
    assert_eq!(
        find_clashes("Text.\n\n<!-- delu-clash -->\norphan\n").len(),
        0
    );
    assert_eq!(find_clashes("Text <!-- /delu-clash --> more.\n").len(), 0);
    // Many orphan opens do not stall the scan or hide a later pair (R2-L1):
    // the scan advances one comment start at a time.
    let mut orphans = "<!-- delu-clash -->\n".repeat(10_000);
    orphans.push_str(
        "<!-- delu-clash -->\nfirst\n<!-- delu-clash-also -->\nsecond\n<!-- /delu-clash -->\n",
    );
    let found = find_clashes(&orphans);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].first.as_str(), found[0].second.as_str()),
        ("first", "second")
    );

    // A second divider inside a pair is content of the second version.
    let text = "<!-- delu-clash -->\nfirst\n<!-- delu-clash-also -->\nsecond\n<!-- delu-clash-also -->\nstill second\n<!-- /delu-clash -->\n";
    let found = find_clashes(text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].first, "first");
    assert_eq!(
        found[0].second,
        "second\n<!-- delu-clash-also -->\nstill second"
    );

    // A second open starts a nested pair (matching is nesting-aware, M1); the
    // outer open is then unpaired here and reads as an ordinary comment.
    let text = "<!-- delu-clash -->\nfirst\n<!-- delu-clash -->\nmore first\n<!-- delu-clash-also -->\nsecond\n<!-- /delu-clash -->\n";
    let found = find_clashes(text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].first, "more first");
    assert_eq!(found[0].second, "second");
}

#[test]
fn property_clash_carries_the_other_entry_verbatim() {
    use delu_sync::find_clashes;
    // §10.5/§3.6: the other side's multi-line entry sits byte for byte in the
    // pair and scans back whole.
    let base = "---\nbio: line one\n  line two\n---\n\nBody.\n";
    let ours = base.replace("line two", "line ours");
    let theirs = base.replace("line two", "line theirs");
    let out = merge_markdown(base, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.conflicts.len(), 1);
    assert_eq!(
        out.conflicts[0].location,
        ConflictLocation::Property("bio".into())
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "bio: line one\n  line theirs");
    assert_eq!(found[0].second, "");
    assert_eq!(found[0].range, out.conflicts[0].range);
    // This device's entry stays in the head.
    assert!(
        out.text.contains("bio: line one\n  line ours\n---\n"),
        "{}",
        out.text
    );
}

// ---- independent-review regressions (findings H2, H3, M1, M2, M3, M6, L1, L4) ----

#[test]
fn fence_clash_keeps_both_fences_and_following_text_visible() {
    use delu_sync::find_clashes;
    for (base, ours, theirs) in [
        (
            "~~~\ncode x\n~~~\n\nafter\n",
            "~~~\ncode y\n~~~\n\nafter\n",
            "~~~\ncode z\n~~~\n\nafter\n",
        ),
        (
            "Text.\n```\nx = 1\n```\n",
            "Text.\n```\nx = 2\n```\n",
            "Text.\n```\nx = 3\n```\n",
        ),
    ] {
        let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
        let found = find_clashes(&out.text);
        assert_eq!(found.len(), 1, "{}", out.text);
        assert!(
            found[0].first.contains("code y") || found[0].first.contains("x = 2"),
            "{}",
            out.text
        );
        assert!(
            found[0].second.contains("code z") || found[0].second.contains("x = 3"),
            "{}",
            out.text
        );
        // The following text is its own block again, not swallowed into a fence.
        let doc = delu_md::parse(&out.text);
        assert!(
            doc.blocks()
                .iter()
                .any(|b| b.text == "after" || b.text == "Text."),
            "following text visible: {:?}",
            doc.blocks()
                .iter()
                .map(|b| b.text.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            out.text.matches("```").count() % 2,
            0,
            "backtick fences balanced: {}",
            out.text
        );
    }
}

#[test]
fn heading_quote_and_pipeless_table_clashes_keep_block_form() {
    use delu_sync::find_clashes;
    // Heading: both headings stay headings inside a block pair.
    let out = merge_markdown("# Title\n", "# Mine\n", "# Yours\n", ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "# Mine");
    assert_eq!(found[0].second, "# Yours");
    // Block form: the open token owns its line, the heading its own line after it.
    assert!(
        out.text.contains("<!-- delu-clash -->\n# Mine\n"),
        "{}",
        out.text
    );
    // Blockquote: markers stay with their versions.
    let out = merge_markdown(
        "> quoted words here.\n",
        "> mine words here.\n",
        "> yours words here.\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.starts_with("> mine"), "{}", out.text);
    assert!(found[0].second.starts_with("> yours"), "{}", out.text);
    assert!(
        out.text
            .contains("<!-- delu-clash -->\n> mine words here.\n"),
        "{}",
        out.text
    );
    // Pipeless GFM table: both whole tables kept.
    let out = merge_markdown(
        "a | b\n--|--\n1 | 2\n",
        "a | b\n--|--\n9 | 2\n",
        "a | b\n--|--\n8 | 2\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("9 | 2"), "{}", out.text);
    assert!(found[0].second.contains("8 | 2"), "{}", out.text);
    assert!(
        out.text.contains("<!-- delu-clash -->\na | b\n"),
        "{}",
        out.text
    );
}

#[test]
fn neighbouring_block_edits_compose_without_duplication() {
    // H3: alternating edits on adjacent paragraphs merge clean per block.
    let para = |i: usize, ours: bool, theirs: bool| {
        let mut words: Vec<String> = (0..60).map(|j| format!("p{i}w{j}")).collect();
        if ours {
            words[0] = format!("ours{i}");
        }
        if theirs {
            words[25] = format!("theirs{i}");
        }
        words.join(" ")
    };
    let base = (0..20)
        .map(|i| para(i, false, false))
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n";
    let ours = (0..20)
        .map(|i| para(i, i % 2 == 0, false))
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n";
    let theirs = (0..20)
        .map(|i| para(i, false, i % 2 == 1))
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n";
    let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    assert!(
        out.is_clean(),
        "conflicts: {:?}\n{}",
        out.conflicts,
        out.text
    );
    assert!(
        out.text.contains("ours0") && out.text.contains("theirs1"),
        "{}",
        out.text
    );
    assert!(
        out.text.len() < base.len() + 200,
        "no duplication: {} vs {}",
        out.text.len(),
        base.len()
    );
}

#[test]
fn ten_thousand_word_merge_composes_per_block() {
    // §9 case shape: different words changed on both sides in every paragraph.
    let para = |i: usize, ours: bool, theirs: bool| {
        let mut words: Vec<String> = (0..50).map(|j| format!("p{i}w{j}")).collect();
        if ours {
            words[0] = format!("O{i}");
        }
        if theirs {
            words[25] = format!("T{i}");
        }
        words.join(" ")
    };
    let at = |o: bool, t: bool| {
        (0..200)
            .map(|i| para(i, o, t))
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n"
    };
    let out = merge_markdown(
        &at(false, false),
        &at(true, false),
        &at(false, true),
        ("laptop", "phone"),
    );
    assert!(out.is_clean(), "conflicts: {}", out.conflicts.len());
    assert!(
        out.text.contains("O0") && out.text.contains("T199"),
        "edges kept"
    );
}

#[test]
fn both_created_same_path_is_clash_marked() {
    use delu_sync::find_clashes;
    let out = merge_markdown("", "Mine.\n", "Yours.\n", ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(
        (found[0].first.as_str(), found[0].second.as_str()),
        ("Mine.", "Yours.")
    );
    let out = merge_markdown("", "- item one\n", "Plain text.\n", ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("- item one"), "{}", out.text);
    assert!(found[0].second.contains("Plain text."), "{}", out.text);
}

#[test]
fn hand_nested_block_pairs_scan_as_outer_pair() {
    use delu_sync::find_clashes;
    // The shape a re-merge of a block clash produces (review M1): the inner
    // pair is the first version's content; the outer divider comes after it.
    let text = "<!-- delu-clash -->\n<!-- delu-clash -->\n- a\n- x2\n<!-- delu-clash-also -->\n- a\n- x3\n<!-- /delu-clash -->\n\n<!-- delu-clash-also -->\n- a\n- y\n<!-- /delu-clash -->\n";
    let found = find_clashes(text);
    assert!(!found.is_empty(), "{text}");
    assert!(
        found[0].first.contains("<!-- delu-clash -->") && found[0].first.contains("- x3"),
        "outer first carries the inner pair: {:?}",
        found[0].first
    );
    assert_eq!(found[0].second, "- a\n- y");
}

#[test]
fn list_item_clash_keeps_other_items_once() {
    use delu_sync::find_clashes;
    let base = "# T\n\n- one\n- two\n- three\n- four\n- five\n";
    let ours = base.replace("- three", "- trois");
    let theirs = base.replace("- three", "- tres");
    let out = merge_markdown(base, &ours, &theirs, ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("trois"), "{}", out.text);
    assert!(found[0].second.contains("tres"), "{}", out.text);
    for item in ["one", "two", "four", "five"] {
        assert_eq!(
            out.text.matches(&format!("- {item}\n")).count(),
            1,
            "{item}: {}",
            out.text
        );
    }
}

#[test]
fn frontmatter_list_duplicates_keep_their_count() {
    let base = "---\ntags: [a, a, b]\n---\n\nBody.\n";
    let ours = "---\ntags: [a, a, b, c]\n---\n\nBody.\n";
    let theirs = "---\ntags: [a, a, b, d]\n---\n\nBody.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.text.contains("tags: [a, a, b, c, d]"), "{}", out.text);
}

#[test]
fn nested_clash_pairs_scan_outer_first() {
    use delu_sync::find_clashes;
    // Merge-produced nesting: edit inside each version of a block clash.
    let first = merge_markdown(
        "# Head\n\nstart\n",
        "# Mine\n\nstart\n",
        "# Yours\n\nstart\n",
        ("laptop", "phone"),
    );
    assert_eq!(first.conflicts.len(), 1, "{}", first.text);
    let mut ours2 = first.text.clone();
    ours2 = ours2.replacen("Mine", "Mine edited", 1);
    let mut theirs2 = first.text.clone();
    theirs2 = theirs2.replacen("Yours", "Yours edited", 1);
    let out = merge_markdown(&first.text, &ours2, &theirs2, ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert!(!found.is_empty(), "{}", out.text);
    // The outer pair (earliest open) carries both edited versions whole.
    assert!(
        found[0].first.contains("Mine edited"),
        "first={:?}\n{}",
        found[0].first,
        out.text
    );
    assert!(
        found[0].second.contains("Yours edited"),
        "second={:?}\n{}",
        found[0].second,
        out.text
    );
}

#[test]
fn sentence_separator_follows_the_taken_side() {
    // L1: ours changed the separator after sentence 1 to a newline; when its
    // sentence is taken, the newline survives.
    let out = merge_markdown(
        "One two. Three four.\n",
        "One 2.\nThree four.\n",
        "One two! Three five.\n",
        ("laptop", "phone"),
    );
    assert!(
        out.text.contains("<!-- /delu-clash -->\nThree five."),
        "{}",
        out.text
    );
}

#[test]
fn property_pair_is_followed_by_one_blank_line() {
    let base = "---\ntitle: A\n---\n\nBody.\n";
    let ours = "---\ntitle: B\n---\n\nBody.\n";
    let theirs = "---\ntitle: C\n---\n\nBody.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(
        out.text.contains("<!-- /delu-clash -->\n\nBody.\n"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("\n\n\n\n"), "{}", out.text);
}

/// §9 budget: a 10,000-word note with 10% of words changed on both sides at
/// different words merges cleanly within 100 ms native release. Timed in
/// release (`--release --ignored`); debug timings are not a verdict.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_10k_word_note_within_budget() {
    use std::time::Instant;
    let para = |i: usize, ours: bool, theirs: bool| {
        let mut words: Vec<String> = (0..50).map(|j| format!("p{i}w{j}")).collect();
        if ours {
            for j in [0, 10, 20, 30, 40] {
                words[j] = format!("O{i}x{j}");
            }
        }
        if theirs {
            for j in [5, 15, 25, 35, 45] {
                words[j] = format!("T{i}x{j}");
            }
        }
        words.join(" ")
    };
    let at = |o: bool, t: bool| {
        (0..200)
            .map(|i| para(i, o, t))
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n"
    };
    let (base, ours, theirs) = (at(false, false), at(true, false), at(false, true));
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let out = run();
    assert!(out.is_clean(), "disjoint word edits compose");
    let mut best = std::time::Duration::MAX;
    for _ in 0..10 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(100),
        "10k-word merge: {best:?} over 100 ms"
    );
}

/// §9 budget and review H4: ~550 KB as 50,000 short paragraphs rewritten on
/// both sides stays within 500 ms native release (was 178 s through the
/// quadratic block diff; the bounded diff plus per-block re-merge is linear).
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_many_short_paragraphs_within_budget() {
    use std::time::Instant;
    let at = |mark: &str| {
        (0..50_000)
            .map(|i| format!("kada {mark}{i} word\n"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (base, ours, theirs) = (at("b"), at("o"), at("t"));
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let out = run();
    assert_eq!(out.conflicts.len(), 50_000, "every paragraph pairs");
    assert!(
        out.text.contains("kada o12345 word") && out.text.contains("kada t12345 word"),
        "both versions kept"
    );
    let mut best = std::time::Duration::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(500),
        "50k-paragraph merge: {best:?} over 500 ms"
    );
}

#[test]
fn shifted_blocks_align_by_diff() {
    // R2-L2, step 4: ours deletes the first paragraph and inserts one at the
    // end; theirs edits paragraphs in place. Alignment by diff pairs only the
    // delete-vs-edit on A; every later block composes from its own side.
    use delu_sync::find_clashes;
    let base = "A one.\n\nB two.\n\nC three.\n\nD four.\n\nE five.\n";
    let ours = "B two.\n\nC three!\n\nD four.\n\nE five.\n\nF six.\n";
    let theirs = "A one!\n\nB two!\n\nC three.\n\nD four!\n\nE five!\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert_eq!(found[0].first, "");
    assert_eq!(found[0].second, "A one!");
    for kept in ["B two!", "C three!", "D four!", "E five!", "F six."] {
        assert!(out.text.contains(kept), "{kept}: {}", out.text);
    }
    assert_eq!(out.text.matches("A one!").count(), 1, "{}", out.text);
}

#[test]
fn past_the_cell_bound_one_insert_and_one_edit_merge_clean() {
    // R2-H1 (fallback spec step 1): 2,100 short paragraphs (past the 4M-cell
    // bound on untrimmed sequences), ours inserts one near the top, theirs
    // edits paragraph 2,000. Trimming first makes both middles tiny.
    let para = |i: usize, mark: &str| format!("p{i} {mark} x.");
    let base = (0..2100)
        .map(|i| para(i, "b"))
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n";
    let mut ours_blocks: Vec<String> = (0..2100).map(|i| para(i, "b")).collect();
    ours_blocks.insert(3, "inserted para.".to_string());
    let ours = ours_blocks.join("\n\n") + "\n";
    let mut theirs_blocks: Vec<String> = (0..2100).map(|i| para(i, "b")).collect();
    theirs_blocks[2000] = para(2000, "edited");
    let theirs = theirs_blocks.join("\n\n") + "\n";
    let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    assert!(
        out.is_clean(),
        "conflicts: {} len={}",
        out.conflicts.len(),
        out.text.len()
    );
    assert!(out.text.contains("inserted para."), "insert kept");
    assert!(out.text.contains("p2000 edited x."), "distant edit kept");
    // Inserted block plus the edit's own growth ("edited" for "b"); a duplicated
    // note would be ~2x the base.
    assert!(
        out.text.len() <= base.len() + "inserted para.\n\n".len() + "edited".len(),
        "no duplication: {} vs base {}",
        out.text.len(),
        base.len()
    );
}

#[test]
fn sentence_splice_never_creates_structure() {
    // R2-M1 / fallback spec §6: separators and sentences from different sides
    // must not combine into a heading or list item neither side wrote. The
    // sentence step refuses; the span pairs as a block instead.
    use delu_sync::find_clashes;
    for (base, ours, theirs) in [
        ("A.\n2. x\n", "A. 1. x\n", "A!\n2. x\n"),
        ("A.\nB.\n", "A. # B.\n", "A!\nB.\n"),
        ("A.\nB.\n", "A. - B.\n", "A!\nB.\n"),
    ] {
        let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
        assert_eq!(
            find_clashes(&out.text).len(),
            1,
            "block pair expected: {}",
            out.text
        );
        let doc = delu_md::parse(&out.text);
        assert!(
            doc.blocks().iter().all(|b| !matches!(
                b.kind,
                delu_md::BlockKind::List { .. } | delu_md::BlockKind::Heading { .. }
            )),
            "no invented structure: {:?}",
            doc.blocks()
                .iter()
                .map(|b| b.kind.clone())
                .collect::<Vec<_>>()
        );
    }
}

// ---- fallback-spec oracle (step 3): recorded edits grade coverage/duplication ----

#[derive(Debug)]
struct RecordedEdit {
    text: String,
    touched: std::collections::HashSet<usize>,
    deleted: std::collections::HashSet<usize>,
    inserted_bytes: usize,
}

fn many_blocks(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("p{i} x.")).collect()
}

fn join_blocks(blocks: &[String]) -> String {
    blocks.join("\n\n") + "\n"
}

fn edit_blocks(rng: &mut Rng, base: &[String]) -> RecordedEdit {
    // 1-3 edits per side over origin-tagged blocks: replace a word, insert,
    // delete, append a sentence, or move a block (review R3-M2).
    let mut work: Vec<(Option<usize>, String)> = base
        .iter()
        .enumerate()
        .map(|(i, t)| (Some(i), t.clone()))
        .collect();
    let mut touched = std::collections::HashSet::new();
    let mut deleted = std::collections::HashSet::new();
    let mut inserted_bytes = 0;
    for _ in 0..=rng.below(3) {
        if work.is_empty() {
            break;
        }
        let k = rng.below(work.len());
        match rng.below(5) {
            0 => {
                if let Some(i) = work[k].0 {
                    work[k].1 = format!("p{i} ours{i} x.");
                    touched.insert(i);
                } else {
                    work[k].1.push_str(" more.");
                    inserted_bytes += 6;
                }
            }
            1 => {
                let pos = rng.below(work.len() + 1);
                let nb = format!("new{} x.", rng.below(100_000));
                inserted_bytes += nb.len() + 2;
                work.insert(pos, (None, nb));
            }
            2 => {
                let (origin, _) = work.remove(k);
                if let Some(i) = origin {
                    touched.insert(i);
                    deleted.insert(i);
                }
            }
            3 => {
                let add = format!(" extra{}.", work[k].0.unwrap_or(0));
                inserted_bytes += add.len();
                work[k].1.push_str(&add);
                if let Some(i) = work[k].0 {
                    touched.insert(i);
                }
            }
            _ => {
                let j = rng.below(work.len());
                let item = work.remove(k);
                work.insert(j, item);
                if let Some(i) = work[j].0 {
                    touched.insert(i);
                }
            }
        }
    }
    let blocks: Vec<String> = work.into_iter().map(|(_, t)| t).collect();
    RecordedEdit {
        text: join_blocks(&blocks),
        touched,
        deleted,
        inserted_bytes,
    }
}

fn word_counts(s: &str) -> std::collections::HashMap<String, usize> {
    let mut m = std::collections::HashMap::new();
    for w in s.split_whitespace() {
        *m.entry(w.to_string()).or_insert(0) += 1;
    }
    m
}

/// Block-kind names for the oracle's kind leg.
fn kind_name(kind: &delu_md::BlockKind) -> &'static str {
    match kind {
        delu_md::BlockKind::Heading { .. } => "heading",
        delu_md::BlockKind::Paragraph => "paragraph",
        delu_md::BlockKind::List { .. } => "list",
        delu_md::BlockKind::Quote => "quote",
        delu_md::BlockKind::Callout { .. } => "callout",
        delu_md::BlockKind::CodeBlock { .. } => "code",
        delu_md::BlockKind::Table => "table",
        delu_md::BlockKind::ThematicBreak => "break",
        delu_md::BlockKind::Html => "html",
        delu_md::BlockKind::Math => "math",
        delu_md::BlockKind::Footnote { .. } => "footnote",
        _ => "other",
    }
}

/// The §5.2 oracle: leg 1 nothing lost (multiset), leg 2 nothing settled twice,
/// leg 3 pair coverage against recorded touched sets, leg 4 output size.
#[allow(clippy::too_many_lines)]
fn check_oracle(
    token_of: &dyn Fn(usize) -> Option<String>,
    base_blocks: &[String],
    base: &str,
    ours: &RecordedEdit,
    theirs: &RecordedEdit,
    out: &delu_sync::MergeOutcome,
) {
    let stripped = out
        .text
        .replace("<!-- delu-clash -->", " ")
        .replace("<!-- delu-clash-also -->", " ")
        .replace("<!-- /delu-clash -->", " ");
    let oc = word_counts(&stripped);
    // Leg 1: kept-by-both counts and added-word survival.
    let (bc, xc, yc) = (
        word_counts(base),
        word_counts(&ours.text),
        word_counts(&theirs.text),
    );
    for (side_counts, other_counts) in [(&xc, &yc), (&yc, &xc)] {
        for (w, c) in side_counts {
            let base_n = bc.get(w).copied().unwrap_or(0);
            if *c >= base_n && other_counts.get(w).copied().unwrap_or(0) >= base_n {
                let must = (*c).min(*other_counts.get(w).unwrap_or(&0));
                assert!(
                    oc.get(w).copied().unwrap_or(0) >= must,
                    "leg1 lost {w}: side={c} out={:?}\nbase={base:?}\nours={:?}\ntheirs={:?}\nout={:?}",
                    oc.get(w),
                    ours.text,
                    theirs.text,
                    out.text
                );
            }
            if *c > base_n {
                assert!(oc.contains_key(w), "leg1 added word {w} lost: {}", out.text);
            }
        }
    }
    // Leg 2: unique token per block, by actual presence in each side (recorded
    // touched sets miss displacement by another block's move).
    let spans = delu_sync::find_clashes(&out.text);
    for i in 0..base_blocks.len() {
        let Some(tok) = token_of(i) else {
            continue;
        };
        let count = oc.get(&tok).copied().unwrap_or(0);
        let in_o = xc.get(&tok).copied().unwrap_or(0) > 0;
        let in_t = yc.get(&tok).copied().unwrap_or(0) > 0;
        let settled = !ours.touched.contains(&i) && !theirs.touched.contains(&i);
        match (in_o, in_t) {
            (false, false) => {
                assert_eq!(count, 0, "leg2 absent {tok} x{count}: {}", out.text);
                assert!(
                    ours.deleted.contains(&i) && theirs.deleted.contains(&i),
                    "leg2 absent {tok} not deleted by both"
                );
            }
            (true, false) | (false, true) => {
                assert!(count <= 1, "leg2 one-sided {tok} x{count}: {}", out.text);
                if settled {
                    assert_eq!(count, 1, "leg2 settled {tok} x{count}: {}", out.text);
                }
            }
            (true, true) => {
                assert!(count <= 2, "leg2 both-present {tok} x{count}: {}", out.text);
                if settled {
                    assert_eq!(
                        count, 1,
                        "leg2 settled-present {tok} x{count}: {}",
                        out.text
                    );
                }
                if count == 2 && !(xc.get(&tok) == Some(&1) && yc.get(&tok) == Some(&1)) {
                    assert!(
                        spans.iter().any(|s| {
                            out.text[s.range.clone()]
                                .split_whitespace()
                                .any(|w| w == tok)
                        }),
                        "leg2 second {tok} inside a clash pair: {}",
                        out.text
                    );
                }
            }
        }
    }
    // Leg 3: each pair's base span covers only touched blocks (±1 neighbour).
    for region in &out.conflicts {
        for j in 0..base_blocks.len() {
            let covered =
                token_of(j).is_some_and(|t| region.base.split_whitespace().any(|w| w == t));
            if covered {
                let near = [j, j.wrapping_sub(1), j + 1]
                    .iter()
                    .any(|k| ours.touched.contains(k) || theirs.touched.contains(k));
                assert!(
                    near,
                    "leg3 pair covers settled block {j}: base={:?}",
                    region.base
                );
            }
        }
    }
    // Leg 5 (kind): output block kinds come from the inputs (clash-token
    // blocks aside) — no invented structure (R2-M1/R3-M1).
    let input_kinds: std::collections::HashSet<&'static str> = [base, &ours.text, &theirs.text]
        .iter()
        .flat_map(|s| {
            delu_md::parse(s)
                .blocks()
                .iter()
                .map(|b| kind_name(&b.kind))
                .collect::<Vec<_>>()
        })
        .collect();
    for block in delu_md::parse(&out.text).blocks() {
        let raw = out.text.get(block.range.clone()).unwrap_or_default();
        if raw.contains("delu-clash") {
            continue;
        }
        assert!(
            input_kinds.contains(kind_name(&block.kind)),
            "leg5 invented {:?} block: {}",
            block.kind,
            out.text
        );
    }
    // Legs 6+7 (invented/kept): every output block's words come from one
    // source block per input (by first token), and every block text both
    // sides kept survives at least the smaller count. Gated to small inputs
    // and clean outputs, where invention hides (R5).
    if base_blocks.len() <= 300 || out.conflicts.is_empty() {
        let input_docs: Vec<Vec<String>> = [base, &ours.text, &theirs.text]
            .iter()
            .map(|s| {
                delu_md::parse(s)
                    .blocks()
                    .iter()
                    .map(|b| b.text.clone())
                    .collect()
            })
            .collect();
        let mut by_first: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        for doc in &input_docs {
            for text in doc {
                let mut toks = text.split_whitespace();
                if let Some(first) = toks.next() {
                    by_first
                        .entry(first.to_string())
                        .or_default()
                        .extend(text.split_whitespace().map(str::to_string));
                }
            }
        }
        let out_blocks: Vec<String> = delu_md::parse(&out.text)
            .blocks()
            .iter()
            .filter(|b| !out.text[b.range.clone()].contains("delu-clash"))
            .map(|b| b.text.clone())
            .collect();
        for text in &out_blocks {
            let toks: Vec<&str> = text.split_whitespace().collect();
            let Some(first) = toks.first() else { continue };
            assert!(
                by_first
                    .get(*first)
                    .is_some_and(|allowed| toks.iter().all(|w| allowed.contains(*w))),
                "leg6 invented block {text:?}:\nours={:?}\ntheirs={:?}\nout={}",
                ours.text,
                theirs.text,
                out.text
            );
        }
        let kept = |doc: &[String], text: &str| doc.iter().filter(|t| *t == text).count();
        let out_counts: std::collections::HashMap<&str, usize> = {
            let mut m: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
            for t in &out_blocks {
                *m.entry(t.as_str()).or_insert(0) += 1;
            }
            m
        };
        let mut distinct: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for doc in &input_docs {
            distinct.extend(doc.iter().map(String::as_str));
        }
        for text in distinct {
            let must = kept(&input_docs[1], text).min(kept(&input_docs[2], text));
            let have = out_counts.get(text).copied().unwrap_or(0);
            assert!(
                have >= must,
                "leg7 kept block {text:?} x{have} < min kept {must}: {}",
                out.text
            );
        }
    }

    // Leg 4: no duplication beyond recorded inserts plus per-pair marks.
    let bound =
        base.len() + ours.inserted_bytes + theirs.inserted_bytes + out.conflicts.len() * 80 + 64;
    assert!(
        out.text.len() <= bound,
        "leg4 duplication: out {} > bound {bound}\nbase={base:?}\nours={:?}\ntheirs={:?}",
        out.text.len(),
        ours.text,
        theirs.text
    );
}

#[test]
fn property_oracle_many_blocks() {
    let mut rng = Rng(99);
    for case in 0..200 {
        let n = [5usize, 22, 300, 2000, 2100][case % 5];
        let base_blocks = many_blocks(n);
        let base = join_blocks(&base_blocks);
        let ours = edit_blocks(&mut rng, &base_blocks);
        let theirs = edit_blocks(&mut rng, &base_blocks);
        let out = merge_markdown(&base, &ours.text, &theirs.text, ("laptop", "phone"));
        check_oracle(
            &|i| Some(format!("p{i}")),
            &base_blocks,
            &base,
            &ours,
            &theirs,
            &out,
        );
    }
}

#[test]
fn oracle_block_words_alternating_edits() {
    // The H3 shape under the oracle: 20 paragraphs of 60 words, unique token
    // u{i} per paragraph; ours edits even paragraphs, theirs odd ones.
    let mk_para = |i: usize, ours: bool, theirs: bool| {
        let mut words: Vec<String> = (0..60).map(|j| format!("w{j}")).collect();
        words[0] = format!("u{i}");
        if ours {
            words[30] = format!("ours{i}");
        }
        if theirs {
            words[45] = format!("theirs{i}");
        }
        words.join(" ")
    };
    let base_blocks: Vec<String> = (0..20).map(|i| mk_para(i, false, false)).collect();
    let base = join_blocks(&base_blocks);
    let ours_blocks: Vec<String> = (0..20).map(|i| mk_para(i, i % 2 == 0, false)).collect();
    let theirs_blocks: Vec<String> = (0..20).map(|i| mk_para(i, false, i % 2 == 1)).collect();
    let recorded = |blocks: Vec<String>, touched: std::collections::HashSet<usize>| RecordedEdit {
        text: join_blocks(&blocks),
        touched,
        deleted: std::collections::HashSet::new(),
        inserted_bytes: 200,
    };
    let ours = recorded(ours_blocks, (0..20).filter(|i| i % 2 == 0).collect());
    let theirs = recorded(theirs_blocks, (0..20).filter(|i| i % 2 == 1).collect());
    let out = merge_markdown(&base, &ours.text, &theirs.text, ("laptop", "phone"));
    check_oracle(
        &|i| Some(format!("u{i}")),
        &base_blocks,
        &base,
        &ours,
        &theirs,
        &out,
    );
}

#[test]
fn both_created_shared_heading_occurs_once() {
    // P10 (fallback spec §3 empty base): shared blocks occur once; only the
    // differing middle is paired.
    use delu_sync::find_clashes;
    let out = merge_markdown(
        "",
        "# Plan\n\nAlpha text.\n",
        "# Plan\n\nBeta text.\n",
        ("laptop", "phone"),
    );
    assert_eq!(out.text.matches("# Plan").count(), 1, "{}", out.text);
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("Alpha text."), "{}", out.text);
    assert!(found[0].second.contains("Beta text."), "{}", out.text);
}

#[test]
fn empty_device_name_orders_by_text_bytes() {
    // Fallback step 7: when either name is empty, byte order of the texts
    // decides, so a device that knows the name and one that does not agree.
    use delu_sync::find_clashes;
    let base = "Start.\n";
    let a = "Bravo.\n";
    let b = "Alpha.\n";
    let forward = merge_markdown(base, a, b, ("", "dev"));
    let swapped = merge_markdown(base, b, a, ("dev", ""));
    assert_eq!(forward, swapped);
    let found = find_clashes(&forward.text);
    assert_eq!(found.len(), 1, "{}", forward.text);
    assert_eq!(found[0].first, "Alpha.");
    assert_eq!(found[0].second, "Bravo.");
}

#[test]
fn past_the_bound_insert_plus_far_edit_stays_narrow() {
    // R3-H1: 5,000 paragraphs; ours inserts near the top and edits paragraph
    // 2,500, theirs deletes paragraph 10 and edits paragraph 4,997. Past the
    // cell bound the middle must still narrow per block, never pair whole.
    let para = |i: usize, w: &str| format!("p{i} {w} x.");
    let base_blocks: Vec<String> = (0..5000).map(|i| para(i, "b")).collect();
    let base = join_blocks(&base_blocks);
    let mut ours_blocks = base_blocks.clone();
    ours_blocks.insert(5, "inserted para.".to_string());
    ours_blocks[2501] = para(2500, "edited");
    let ours = join_blocks(&ours_blocks);
    let mut theirs_blocks = base_blocks.clone();
    theirs_blocks.remove(10);
    theirs_blocks[4996] = para(4997, "edited");
    let theirs = join_blocks(&theirs_blocks);
    let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    assert!(
        out.conflicts.is_empty(),
        "conflicts: {:?}\nlen={}",
        out.conflicts.iter().map(|c| &c.base).collect::<Vec<_>>(),
        out.text.len()
    );
    assert!(out.text.contains("inserted para."), "insert kept");
    assert!(out.text.contains("p2500 edited x."), "ours far edit kept");
    assert!(out.text.contains("p4997 edited x."), "theirs far edit kept");
    assert!(!out.text.contains("p10 "), "deleted paragraph gone");
    for kept in ["p11", "p2501", "p4999"] {
        assert_eq!(
            out.text.split_whitespace().filter(|w| *w == kept).count(),
            1,
            "{kept} once: {}",
            out.text.len()
        );
    }
    assert!(
        out.text.len() <= base.len() + "inserted para.\n\n".len() + 16,
        "no duplication: {} vs base {}",
        out.text.len(),
        base.len()
    );
}

#[test]
fn moved_block_at_group_start_does_not_fuse() {
    // R3-M1: ours moves C to the top; theirs edits B. The moved block keeps
    // its own paragraph (no fusion with A) and B's edit survives.
    let base = "A a.\n\nB b.\n\nC c.\n\nD d.\n";
    let ours = "C c.\n\nA a.\n\nB b.\n\nD d.\n";
    let theirs = "A a.\n\nB b edited.\n\nC c.\n\nD d.\n";
    let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
    assert!(out.text.contains("C c.\n\nA a."), "no fusion: {}", out.text);
    assert!(
        out.text.contains("B b edited."),
        "theirs edit kept: {}",
        out.text
    );
    assert!(!out.text.contains("C c.A a."), "not fused: {}", out.text);
}

#[test]
fn oracle_past_bound_insert_delete_far_edits() {
    // R4-M1: deterministic past-bound shape through the oracle legs: ours
    // inserts near the top and edits paragraph 2,500; theirs deletes
    // paragraph 10 and edits paragraph 2,500 too. Reverting the anchor
    // alignment fails this (whole-middle pair duplicates settled blocks).
    let n = 2600;
    let base_blocks = many_blocks(n);
    let base = join_blocks(&base_blocks);
    let mut ours_blocks = base_blocks.clone();
    ours_blocks.insert(5, "new424242 x.".to_string());
    ours_blocks[2501] = "p2500 ours2500 x.".to_string();
    let ours = RecordedEdit {
        text: join_blocks(&ours_blocks),
        touched: [2500].into_iter().collect(),
        deleted: std::collections::HashSet::new(),
        inserted_bytes: "new424242 x.\n\n".len(),
    };
    let mut theirs_blocks = base_blocks.clone();
    theirs_blocks.remove(10);
    theirs_blocks[2499] = "p2500 theirs2500 x.".to_string();
    let theirs = RecordedEdit {
        text: join_blocks(&theirs_blocks),
        touched: [10, 2500].into_iter().collect(),
        deleted: [10].into_iter().collect(),
        inserted_bytes: 0,
    };
    let out = merge_markdown(&base, &ours.text, &theirs.text, ("laptop", "phone"));
    check_oracle(
        &|i| Some(format!("p{i}")),
        &base_blocks,
        &base,
        &ours,
        &theirs,
        &out,
    );
}

/// §9 budget, R4 shape: a 50k-paragraph note reversed on one side (the other
/// edits one paragraph) merges within 500 ms native release.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_reversed_50k_within_budget() {
    use std::time::Instant;
    let base_blocks: Vec<String> = (0..50_000).map(|i| format!("p{i} x.")).collect();
    let base = join_blocks(&base_blocks);
    let mut ours_blocks = base_blocks.clone();
    ours_blocks.reverse();
    let ours = join_blocks(&ours_blocks);
    let mut theirs_blocks = base_blocks.clone();
    theirs_blocks[25_000] = "p25000 edited x.".to_string();
    let theirs = join_blocks(&theirs_blocks);
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    run();
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(500),
        "reversed 50k merge: {best:?} over 500 ms"
    );
}

/// §9 budget, R4 shape: 25k paragraphs with a new paragraph interleaved
/// between every pair on one side merges within 500 ms native release.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_interleaved_inserts_within_budget() {
    use std::time::Instant;
    let base_blocks: Vec<String> = (0..25_000).map(|i| format!("p{i} x.")).collect();
    let base = join_blocks(&base_blocks);
    let mut ours_blocks: Vec<String> = Vec::with_capacity(50_000);
    for (i, b) in base_blocks.iter().enumerate() {
        ours_blocks.push(format!("new{i} x."));
        ours_blocks.push(b.clone());
    }
    let ours = join_blocks(&ours_blocks);
    let mut theirs_blocks = base_blocks.clone();
    theirs_blocks[100] = "p100 edited x.".to_string();
    theirs_blocks.remove(200);
    let theirs = join_blocks(&theirs_blocks);
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    run();
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(500),
        "interleaved inserts merge: {best:?} over 500 ms"
    );
}

/// §9 budget, R4 shape: 50k two-word paragraphs from a 1,000-word vocabulary
/// rewritten on both sides (few unique units, anchoring cannot help).
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_shared_vocab_rewrite_within_budget() {
    use std::time::Instant;
    let para = |i: usize, mark: &str| format!("w{} {} x.", i % 1000, mark);
    let base_blocks: Vec<String> = (0..50_000).map(|i| para(i, "b")).collect();
    let base = join_blocks(&base_blocks);
    let ours_blocks: Vec<String> = (0..50_000).map(|i| para(i, "o")).collect();
    let ours = join_blocks(&ours_blocks);
    let theirs_blocks: Vec<String> = (0..50_000).map(|i| para(i, "t")).collect();
    let theirs = join_blocks(&theirs_blocks);
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let out = run();
    assert_eq!(out.conflicts.len(), 50_000, "every paragraph pairs");
    assert!(
        out.text.contains("w345 o x.") && out.text.contains("w345 t x."),
        "both versions kept"
    );
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(500),
        "shared-vocab rewrite: {best:?} over 500 ms"
    );
}

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// §9 memory row (review R4-M3): peak heap of one 50k-paragraph rewrite merge
/// over its inputs. Ignored measurement; run in release.
#[test]
#[ignore = "measurement, not a check"]
fn merge_peak_memory_50k_rewrite() {
    let at = |mark: &str| {
        (0..50_000)
            .map(|i| format!("kada {mark}{i} word\n"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (base, ours, theirs) = (at("b"), at("o"), at("t"));
    let input = base.len() + ours.len() + theirs.len();
    let _profiler = dhat::Profiler::builder().testing().build();
    let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let stats = dhat::HeapStats::get();
    assert_eq!(out.conflicts.len(), 50_000, "every paragraph pairs");
    assert!(
        stats.max_bytes <= input * 20,
        "peak {} over 20x input {input}",
        stats.max_bytes
    );
    #[allow(clippy::print_stderr)]
    {
        eprintln!(
            "MERGE-PEAK input_bytes={input} peak_extra_bytes={} total_alloc_bytes={}",
            stats.max_bytes, stats.total_bytes
        );
    }
}

#[test]
fn oracle_sweep_unique_fractions_past_bound() {
    // R5 sweep: 0-100% unique paragraphs on 2,500 blocks, ours inserts near
    // the top and edits the last block, theirs deletes block 10 and edits the
    // last block too. Around the old 5% anchoring cutoff the zip pairing
    // invented and dropped paragraphs; every fraction must satisfy the oracle.
    for pct in [0usize, 2, 5, 50, 100] {
        let n = 2500;
        let uniq = n * pct / 100;
        let base_blocks: Vec<String> = (0..n)
            .map(|i| {
                if i < uniq {
                    format!("u{i} x.")
                } else {
                    "shared x.".to_string()
                }
            })
            .collect();
        let base = join_blocks(&base_blocks);
        let last = |w: &str| {
            if 2499 < uniq {
                format!("u2499 {w} x.")
            } else {
                format!("shared {w} x.")
            }
        };
        let mut ours_blocks = base_blocks.clone();
        ours_blocks.insert(5, "new424242 x.".to_string());
        ours_blocks[2500] = last("ours2500");
        let ours = RecordedEdit {
            text: join_blocks(&ours_blocks),
            touched: [2499].into_iter().collect(),
            deleted: std::collections::HashSet::new(),
            inserted_bytes: "new424242 x.\n\n".len(),
        };
        let mut theirs_blocks = base_blocks.clone();
        theirs_blocks.remove(10);
        theirs_blocks[2498] = last("theirs2499");
        let theirs = RecordedEdit {
            text: join_blocks(&theirs_blocks),
            touched: [10, 2499].into_iter().collect(),
            deleted: [10].into_iter().collect(),
            inserted_bytes: 0,
        };
        let out = merge_markdown(&base, &ours.text, &theirs.text, ("laptop", "phone"));
        check_oracle(
            &|i| (i < uniq).then(|| format!("u{i}")),
            &base_blocks,
            &base,
            &ours,
            &theirs,
            &out,
        );
    }
}

#[test]
fn cjk_revisions_merge_clean() {
    // R6-M1: CJK text has no spaces, so overlap measured on whitespace words
    // never sees a revision. Overlap over merge tokens (CJK runs between
    // punctuation) composes disjoint sentence edits again.
    for (base, ours, theirs, want_o, want_t) in [
        (
            "今日は晴れです。明日も晴れるでしょう。\n",
            "今日は曇りです。明日も晴れるでしょう。\n",
            "今日は晴れです。明日は雨になるでしょう。\n",
            "曇りです",
            "雨になる",
        ),
        (
            "きょうははれです。あしたもはれるでしょう。\n",
            "きょうはくもりです。あしたもはれるでしょう。\n",
            "きょうははれです。あしたもふるでしょう。\n",
            "くもりです",
            "ふるでしょう",
        ),
        (
            "今日は晴れです。Tomorrow we hike.\n",
            "今日は曇りです。Tomorrow we hike.\n",
            "今日は晴れです。Tomorrow we swim.\n",
            "曇りです",
            "we swim",
        ),
    ] {
        let out = merge_markdown(base, ours, theirs, ("laptop", "phone"));
        assert!(out.is_clean(), "conflicts in: {}", out.text);
        assert!(out.text.contains(want_o), "ours edit kept: {}", out.text);
        assert!(out.text.contains(want_t), "theirs edit kept: {}", out.text);
    }
    // Token-only case: one sentence of CJK runs separated by 、. Whitespace
    // overlap sees one giant word and finds nothing shared; token overlap
    // (60%+ runs preserved on both sides) lets the word merge compose.
    let runs: Vec<String> = (0..10).map(|i| format!("文{i}です")).collect();
    let cj = |edits: &[(usize, &str)]| {
        let mut r = runs.clone();
        for (i, w) in edits {
            r[*i] = w.to_string();
        }
        r.join("、") + "。\n"
    };
    let out = merge_markdown(
        &cj(&[]),
        &cj(&[(0, "文0曇りです")]),
        &cj(&[(9, "文9雨です")]),
        ("laptop", "phone"),
    );
    assert!(out.is_clean(), "conflicts in: {}", out.text);
    assert!(
        out.text.contains("文0曇りです"),
        "ours run kept: {}",
        out.text
    );
    assert!(
        out.text.contains("文9雨です"),
        "theirs run kept: {}",
        out.text
    );
}

/// §9 budget, R6 shape: one paragraph of 10,000 words edited at both ends
/// merges within 100 ms native release (the revision-overlap check used to be
/// quadratic in paragraph length).
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_long_paragraph_within_budget() {
    use std::time::Instant;
    let words: Vec<String> = (0..10_000).map(|i| format!("w{i}")).collect();
    let base = words.join(" ") + ".\n";
    let mut ours_words = words.clone();
    ours_words[1] = "ours1".to_string();
    let ours = ours_words.join(" ") + ".\n";
    let mut theirs_words = words.clone();
    theirs_words[9998] = "theirs9998".to_string();
    let theirs = theirs_words.join(" ") + ".\n";
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let out = run();
    assert!(out.is_clean(), "disjoint edits compose");
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(100),
        "long paragraph merge: {best:?} over 100 ms"
    );
}

/// §9 budget, R6 shape: a 1 MB single-line note edited at both ends merges
/// within 500 ms native release.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "ignored perf test times the merge; test-only code, never in the wasm build"
)]
#[ignore = "perf: run in release"]
fn merge_one_line_1mb_within_budget() {
    use std::time::Instant;
    let n = 170_000;
    let words: Vec<String> = (0..n).map(|i| format!("w{i}")).collect();
    let base = words.join(" ") + ".\n";
    let mut ours_words = words.clone();
    ours_words[1] = "ours1".to_string();
    let ours = ours_words.join(" ") + ".\n";
    let mut theirs_words = words.clone();
    theirs_words[n - 2] = "theirs_last".to_string();
    let theirs = theirs_words.join(" ") + ".\n";
    let run = || merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
    let out = run();
    assert!(out.is_clean(), "disjoint edits compose");
    assert!(
        out.text.contains("ours1") && out.text.contains("theirs_last"),
        "both edits kept"
    );
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        run();
        best = best.min(t.elapsed());
    }
    assert!(
        best <= std::time::Duration::from_millis(500),
        "1 MB one-line merge: {best:?} over 500 ms"
    );
}

/// A pair under the front matter stays there byte for byte: no side's new first line lands above
/// it, whichever device's name sorts first. A side that settled it takes it out.
#[test]
fn a_later_merge_keeps_a_propertys_pair_under_the_front_matter() {
    let head = "---\nmood: calm\n---\n";
    let pair = "<!-- delu-clash -->\nmood: bright\n<!-- /delu-clash -->\n";
    let note = |mood: &str, top: &str| format!("---\nmood: {mood}\n---\n\n{top}End.\n");
    let clashed = format!("{head}{pair}\nEnd.\n");
    let typed = note("bright", "New top.\n\n");
    for names in [("Air", "laptop"), ("phone", "laptop")] {
        let out = merge_markdown(&note("bright", ""), &typed, &clashed, names).text;
        assert_eq!(
            out,
            format!("{head}{pair}\nNew top.\n\nEnd.\n"),
            "{names:?}"
        );
    }
    // Settled on one device while the other wrote above the body.
    let typed = format!("{head}{pair}\nNew top.\n\nEnd.\n");
    let settled = note("calm", "");
    let out = merge_markdown(&clashed, &typed, &settled, ("Air", "laptop")).text;
    assert_eq!(out, note("calm", "New top.\n\n"));
}

/// Two sides can each hold a pair for one property, and one can settle a pair while the other
/// writes above the body: every value is still there, or was settled.
#[test]
fn a_merge_keeps_each_value_of_a_property_that_was_not_settled() {
    let head = "---\nmood: calm\n---\n";
    let pair = |mood: &str| format!("<!-- delu-clash -->\nmood: {mood}\n<!-- /delu-clash -->\n");
    let (bright, flat) = (pair("bright"), pair("flat"));
    let base = format!("{head}\nEnd.\n");
    let ours = format!("{head}{bright}\nEnd.\n");
    let theirs = format!("{head}{flat}\nEnd.\n");
    for (names, first, second) in [
        (("Air", "laptop"), &bright, &flat),
        (("phone", "laptop"), &flat, &bright),
    ] {
        let out = merge_markdown(&base, &ours, &theirs, names).text;
        assert_eq!(out, format!("{head}{first}\n{second}\nEnd.\n"), "{names:?}");
    }
    // `bright` is taken on one device while the other adds a line on top.
    let typed = format!("{head}{bright}\nNew top.\n\nEnd.\n");
    let settled = "---\nmood: bright\n---\n\nEnd.\n";
    for names in [("Air", "laptop"), ("phone", "laptop")] {
        let out = merge_markdown(&ours, &typed, settled, names).text;
        assert_eq!(
            out, "---\nmood: bright\n---\n\nNew top.\n\nEnd.\n",
            "{names:?}"
        );
    }
}
