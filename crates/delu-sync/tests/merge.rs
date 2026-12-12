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
    // Both sides created the whole text: §3.3 inserts at one anchor keep both, clean.
    let out = merge_markdown("", "a\n", "b\n", ("laptop", "phone"));
    assert!(out.is_clean(), "{}", out.text);
    assert_eq!(out.text, "a\nb\n");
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
    // Whatever happens, every distinct paragraph of ours and theirs appears in the output
    // (either merged in, or kept inside a conflict callout).
    let mut rng = Rng(2024);
    for _ in 0..200 {
        let base = note(&mut rng, "\n");
        let x = edit_note(&mut rng, &base);
        let y = edit_note(&mut rng, &base);
        let out = merge_markdown(&base, &x, &y, ("laptop", "phone"));
        for side in [&x, &y] {
            for para in side.split("\n\n").filter(|p| !base.contains(*p)) {
                let para = para.trim();
                // Clash tokens stripped (§10.3): a paragraph kept inside a clash
                // span appears verbatim once the tokens are gone. Same-anchor
                // inserts can also compose cleanly and fuse a modified paragraph
                // into its neighbour; its words must still all appear, in order.
                let unquoted = out
                    .text
                    .replace("<!-- delu-clash -->", "")
                    .replace("<!-- delu-clash-also -->", "")
                    .replace("<!-- /delu-clash -->", "");
                let words_in_order = |hay: &str| {
                    let mut rest = hay;
                    para.split_whitespace().all(|w| match rest.find(w) {
                        Some(at) => {
                            rest = &rest[at + w.len()..];
                            true
                        }
                        None => false,
                    })
                };
                assert!(
                    para.is_empty()
                        || out.text.contains(para)
                        || unquoted.contains(para)
                        || words_in_order(&out.text)
                        || words_in_order(&unquoted),
                    "lost {para:?}\nbase={base:?}\nx={x:?}\ny={y:?}\nout={:?}",
                    out.text
                );
            }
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
    for _ in 0..200 {
        let base = note(&mut rng, "\n");
        let x = edit_note(&mut rng, &base);
        let y = edit_note(&mut rng, &base);
        let forward = merge_markdown(&base, &x, &y, ("laptop", "phone"));
        let swapped = merge_markdown(&base, &y, &x, ("phone", "laptop"));
        assert_eq!(forward, swapped, "base={base:?} x={x:?} y={y:?}");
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

    // A list item both sides changed differently keeps both items (block pair).
    let out = merge_markdown(
        "# T\n\n- uno\n- two\n",
        "# T\n\n- eins\n- two\n",
        "# T\n\n- un\n- two\n",
        ("laptop", "phone"),
    );
    let found = find_clashes(&out.text);
    assert_eq!(found.len(), 1, "{}", out.text);
    assert!(found[0].first.contains("- eins"), "{}", out.text);
    assert!(found[0].second.contains("- un"), "{}", out.text);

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

    // A second divider inside a pair is content of the second version.
    let text = "<!-- delu-clash -->\nfirst\n<!-- delu-clash-also -->\nsecond\n<!-- delu-clash-also -->\nstill second\n<!-- /delu-clash -->\n";
    let found = find_clashes(text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].first, "first");
    assert_eq!(
        found[0].second,
        "second\n<!-- delu-clash-also -->\nstill second"
    );

    // A second open inside a pair is content of the first version.
    let text = "<!-- delu-clash -->\nfirst\n<!-- delu-clash -->\nmore first\n<!-- delu-clash-also -->\nsecond\n<!-- /delu-clash -->\n";
    let found = find_clashes(text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].first, "first\n<!-- delu-clash -->\nmore first");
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
