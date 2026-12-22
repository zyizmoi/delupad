//! Integration tests: realistic edits, lookalikes, unicode, log round trips, merge laws.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::assert_is_empty
)]

use delu_annot::{
    Anchor, Annotation, Author, Event, Kind, Located, Reply, State, block_hash, fold, locate,
    locate_with, merge_logs, parse_jsonl, quote_in_text, reanchor_all, reanchor_events, remap,
    state_on, to_jsonl,
};

const ESSAY: &str = "# Parking\n\nScrap the mandates and developers will build exactly as much parking as their tenants are willing to pay for.\n\nCities that tried this saw rents fall.\n";

fn find(text: &str, needle: &str) -> (usize, usize) {
    quote_in_text(text, needle).expect("needle present")
}

fn anchor_of(text: &str, needle: &str) -> Anchor {
    let (s, e) = find(text, needle);
    Anchor::from_range(text, s, e)
}

fn ann(id: &str, text: &str, needle: &str) -> Annotation {
    Annotation::new(
        id,
        "note1",
        Kind::Assumption,
        Author::Ai { model: "m".into() },
        anchor_of(text, needle),
        1,
    )
}

/// The owner's move: the quoted run walks across the paragraph and the one
/// space at the source seam changes length. The quote is still in the note
/// once, so it must stay attached.
#[test]
fn moving_an_annotated_run_keeps_it_attached() {
    let old = "I have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.";
    let new = "I have started to think that a. It has walls, which are the fronts of the street is a room without a ceiling buildings.";
    let quote = "street is a room without a ceiling";
    let mut a = ann("long", old, quote);
    a.state = State::Open;
    let out = reanchor_all(&[a], old, new);
    eprintln!("{:?} {:?}", out[0].state, out[0].anchor);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(out[0].anchor.exact, quote);
}

const QUOTE: &str = "developers will build exactly as much parking";

#[test]
fn position_hit_is_exact() {
    let a = anchor_of(ESSAY, QUOTE);
    let (s, e) = find(ESSAY, QUOTE);
    assert_eq!(locate(ESSAY, &a), Located::Exact { start: s, end: e });
}

#[test]
fn insert_before_shifts_position() {
    let a = anchor_of(ESSAY, QUOTE);
    let new = format!("A new opening paragraph.\n\n{ESSAY}");
    let (s, e) = find(&new, QUOTE);
    assert_eq!(locate(&new, &a), Located::Exact { start: s, end: e });
    let r = remap(&a, ESSAY, &new).unwrap();
    assert_eq!((r.start, r.end), (s, e));
    assert_eq!(r.exact, QUOTE);
}

#[test]
fn delete_around_quote() {
    let a = anchor_of(ESSAY, QUOTE);
    let new = "Scrap developers will build exactly as much parking.";
    let r = remap(&a, ESSAY, new).unwrap();
    assert_eq!(r.exact, QUOTE);
    let (s, e) = find(new, QUOTE);
    assert_eq!((r.start, r.end), (s, e));
}

#[test]
fn edit_inside_quote_is_fuzzy_and_remap_updates_exact() {
    let a = anchor_of(ESSAY, QUOTE);
    let new = ESSAY.replace("exactly as much", "precisely as much");
    match locate(&new, &a) {
        Located::Fuzzy { start, end, score } => {
            assert!(score > 0.75 && score < 1.0);
            assert!(
                new.chars()
                    .skip(start)
                    .take(end - start)
                    .collect::<String>()
                    .contains("precisely")
            );
        }
        other => panic!("expected fuzzy, got {other:?}"),
    }
    let r = remap(&a, ESSAY, &new).unwrap();
    assert!(r.exact.contains("precisely"));
}

#[test]
fn quote_deleted_is_not_found_and_detached() {
    let a = anchor_of(ESSAY, QUOTE);
    let new = "# Parking\n\nCompletely different text about bicycles and trains.\n";
    assert_eq!(locate(new, &a), Located::NotFound);
    assert!(remap(&a, ESSAY, new).is_none());
    let out = reanchor_all(&[ann("a", ESSAY, QUOTE)], ESSAY, new);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].state, State::Detached);
    assert_eq!(out[0].anchor, anchor_of(ESSAY, QUOTE));
}

#[test]
fn moved_paragraph_is_found() {
    let old = "First paragraph here.\n\nSecond paragraph, the interesting one.\n\nThird.";
    let new = "Second paragraph, the interesting one.\n\nFirst paragraph here.\n\nThird.";
    let a = anchor_of(old, "the interesting one");
    let (s, e) = find(new, "the interesting one");
    assert_eq!(locate(new, &a), Located::Exact { start: s, end: e });
    let out = reanchor_all(&[ann("a", old, "the interesting one")], old, new);
    assert_eq!((out[0].anchor.start, out[0].anchor.end), (s, e));
    assert_eq!(out[0].state, State::Open);
}

#[test]
fn duplicate_paragraphs_use_context_and_position() {
    let old = "Intro one.\n\nWe should scrap the rule.\n\nOutro A.\n\nIntro two.\n\nWe should scrap the rule.\n\nOutro B.";
    let second = old.rfind("We should scrap").unwrap();
    let second = old[..second].chars().count();
    let a = Anchor::from_range(old, second + 3, second + 21);
    assert_eq!(a.exact, "should scrap the r");
    // Prepend text so the stored position is wrong; context ("Intro two") must pick the second.
    let new = format!("Prefix text that shifts things along a good deal.\n\n{old}");
    let want = new.chars().count() - old.chars().count() + second + 3;
    assert_eq!(
        locate(&new, &a),
        Located::Exact {
            start: want,
            end: want + 18
        }
    );
}

#[test]
fn lookalike_paragraphs_are_uncertain() {
    let old = "Cities that banned parking minimums saw cheaper housing across the board.";
    let a = Anchor::from_range(old, 0, old.chars().count());
    // Two near-identical, equally edited paragraphs, no distinguishing context.
    let p = "Cities that banned parking minimums saw cheaper housing across the country.";
    let new = format!("{p}\n\n{p}");
    match locate(&new, &a) {
        Located::Uncertain { score, .. } => assert!(score > 0.75),
        other => panic!("expected uncertain, got {other:?}"),
    }
}

#[test]
fn doubtful_match_becomes_uncertain_at_the_best_candidate() {
    let old = "Cities that banned parking minimums saw cheaper housing across the board.";
    let p = "Cities that banned parking minimums saw cheaper housing across the country.";
    let new = format!("{p}\n\n{p}");
    let a = Anchor::from_range(old, 0, old.chars().count());
    let Located::Uncertain { start, end, .. } = locate(&new, &a) else {
        panic!("expected uncertain");
    };
    let out = reanchor_all(&[ann("a", old, old)], old, &new);
    assert_eq!(out[0].state, State::Uncertain);
    assert_eq!((out[0].anchor.start, out[0].anchor.end), (start, end));
    assert_eq!(
        out[0].anchor.exact,
        new.chars()
            .skip(start)
            .take(end - start)
            .collect::<String>()
    );
    // A pinned note keeps its state even when the match is doubtful.
    let mut pinned = ann("a", old, old);
    pinned.state = State::Pinned;
    let out = reanchor_all(&[pinned], old, &new);
    assert_eq!(out[0].state, State::Pinned);
}

#[test]
fn clearly_better_candidate_is_not_uncertain() {
    let old = "Cities that banned parking minimums saw cheaper housing across the board.";
    let a = Anchor::from_range(old, 0, old.chars().count());
    let new = "Cities that banned parking minimums saw cheaper housing across the nation.\n\nTotally unrelated filler text goes in this paragraph instead.";
    assert!(matches!(locate(new, &a), Located::Fuzzy { .. }));
}

#[test]
fn case_and_whitespace_normalised() {
    let a = anchor_of("The Quick brown fox jumps.", "Quick brown fox");
    let new = "the   quick\nBROWN fox jumps.";
    match locate(new, &a) {
        Located::Fuzzy { start, end, .. } => assert_eq!(
            new.chars()
                .skip(start)
                .take(end - start)
                .collect::<String>(),
            "quick\nBROWN fox"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn min_score_is_respected() {
    let a = anchor_of("alpha beta gamma delta", "alpha beta gamma");
    let new = "alpha beta gimmy delta";
    assert!(matches!(locate_with(new, &a, 0.6), Located::Fuzzy { .. }));
    assert_eq!(locate_with(new, &a, 0.99), Located::NotFound);
}

#[test]
fn unicode_offsets_are_chars() {
    let text = "Café naïve 日本語のテキスト and more";
    let a = anchor_of(text, "日本語のテキスト");
    assert_eq!((a.start, a.end), (11, 19));
    let new = format!("🙂🙂 {text}");
    assert_eq!(locate(&new, &a), Located::Exact { start: 14, end: 22 });
}

#[test]
fn emoji_and_combining_chars() {
    // "e" + combining acute is two scalar values; family emoji is several joined by ZWJ.
    let text = "cafe\u{301} 👨‍👩‍👧 is nice";
    let a = anchor_of(text, "is nice");
    assert_eq!(a.prefix, "cafe\u{301} 👨‍👩‍👧 ");
    let new = format!("Intro. {text}");
    assert_eq!(
        locate(&new, &a),
        Located::Exact {
            start: a.start + 7,
            end: a.end + 7
        }
    );
    let combining = anchor_of(text, "e\u{301}");
    assert_eq!(combining.end - combining.start, 2);
    let r = remap(&combining, text, &new).unwrap();
    assert_eq!(r.exact, "e\u{301}");
}

#[test]
fn empty_and_degenerate_inputs_do_not_panic() {
    let a = Anchor::from_range("", 0, 0);
    assert_eq!(locate("anything", &a), Located::NotFound);
    let b = Anchor {
        exact: "x".into(),
        prefix: String::new(),
        suffix: String::new(),
        start: 99,
        end: 5,
        block_hash: None,
    };
    assert_eq!(locate("", &b), Located::NotFound);
    assert_eq!(locate("axb", &b), Located::Exact { start: 1, end: 2 });
    assert!(remap(&b, "", "").is_none());
    assert!(reanchor_all(&[], "a", "b").is_empty());
}

/// A line break is one thing whether the text has it as `<br>` or as a backslash.
#[test]
fn a_line_break_spelled_either_way_is_not_a_change() {
    for (old, new) in [
        (
            "The rent is the bill.<br>Nobody checks.\n",
            "The rent is the bill.\\\nNobody checks.\n",
        ),
        (
            "- The rent is the bill.<br>Nobody checks.\n",
            "- The rent is the bill.\\\n    Nobody checks.\n",
        ),
        (
            "> The rent is the bill.<br>Nobody checks.\n",
            "> The rent is the bill.\\\r\n> Nobody checks.\r\n",
        ),
    ] {
        for quote in ["The rent is", "Nobody checks."] {
            let mut x = ann("a", old, quote);
            x.anchor = x.anchor.clone().with_block_hash(old);
            for (from, to) in [(old, new), (new, old)] {
                let mut y = x.clone();
                if from == new {
                    y.anchor = anchor_of(new, quote).with_block_hash(new);
                }
                let out = reanchor_all(std::slice::from_ref(&y), from, to);
                assert_eq!(out[0].state, State::Open, "{quote:?} {from:?} {to:?}");
                assert_eq!(state_on(&y, to), State::Open, "{quote:?} {to:?}");
            }
        }
    }
    // A quote across the break, anchored on either spelling, is found on the other.
    for (old, new) in [
        ("one<br>two\n", "one\\\ntwo\n"),
        ("- one<br>two\n", "- one\\\n  two\n"),
        ("> one<br>two\n", "> one\\\r\n> two\r\n"),
    ] {
        for (from, to) in [(old, new), (new, old)] {
            let quote = &from[from.find("one").unwrap()..from.find("two").unwrap() + 3];
            let mut x = ann("a", from, quote);
            x.anchor = x.anchor.clone().with_block_hash(from);
            let out = reanchor_all(std::slice::from_ref(&x), from, to);
            assert_eq!(out[0].state, State::Open, "{quote:?} {to:?}");
            assert_eq!(state_on(&x, to), State::Open, "{quote:?} {to:?}");
            // Lost by an earlier build, it comes back.
            x.state = State::Detached;
            assert_eq!(state_on(&x, to), State::Open, "{quote:?} {to:?}");
        }
    }
    // A shell line's continuation hashed as it was written still matches its own text.
    let code = "```\nls \\\n  -l\n```\n";
    let mut x = ann("a", code, "ls");
    // fnv1a of the block's own bytes, as earlier builds stored it.
    x.anchor.block_hash = Some(fnv1a(code.trim()));
    assert_eq!(state_on(&x, code), State::Open);
}

fn fnv1a(s: &str) -> String {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("fnv1a:{h:016x}")
}

#[test]
fn stale_when_block_hash_changes() {
    let old = "Para one stays.\n\nThe claim is bold. And more words follow.\n";
    let a = anchor_of(old, "The claim is bold.").with_block_hash(old);
    let mut x = ann("a", old, "The claim is bold.");
    x.anchor = a;
    // Quote intact, rest of its paragraph edited.
    let new = old.replace(
        "And more words follow.",
        "But the rest was rewritten entirely.",
    );
    let out = reanchor_all(std::slice::from_ref(&x), old, &new);
    assert_eq!(out[0].state, State::Stale);
    assert_eq!(out[0].anchor.exact, "The claim is bold.");
    // Quote intact, a different paragraph edited: stays open.
    let new2 = old.replace("Para one stays.", "Para one changed.");
    let out2 = reanchor_all(std::slice::from_ref(&x), old, &new2);
    assert_eq!(out2[0].state, State::Open);
    assert_ne!(out2[0].anchor.block_hash, None);
    // Stale recovers to Open if the text returns.
    let back = reanchor_all(&out, &new, old);
    assert_eq!(back[0].state, State::Open);
}

#[test]
fn split_keeps_annotation_open_and_refreshes_hash() {
    let old = "Para one stays here.\n\nThe claim is bold. And the rent carries the bill for all of us.\n\nLast para stays.\n";
    let mut x = ann("a", old, "The claim is bold.");
    x.anchor = x.anchor.clone().with_block_hash(old);
    let old_hash = x.anchor.block_hash.clone();
    // Split the paragraph after the quote sentence.
    let new = "Para one stays here.\n\nThe claim is bold.\n\nAnd the rent carries the bill for all of us.\n\nLast para stays.\n";
    let out = reanchor_all(std::slice::from_ref(&x), old, new);
    assert_eq!(out[0].state, State::Open, "a split is not a word edit");
    assert_eq!(out[0].anchor.exact, "The claim is bold.");
    assert_eq!(
        out[0].anchor.block_hash,
        Some(block_hash(new, out[0].anchor.start))
    );
    assert_ne!(out[0].anchor.block_hash, old_hash);
    assert_eq!(
        (out[0].anchor.start, out[0].anchor.end),
        find(new, "The claim is bold.")
    );
    // Merge back, then split at a new boundary: two syncs, open throughout.
    let merged_back = reanchor_all(&out, new, old);
    assert_eq!(merged_back[0].state, State::Open);
    let rewrap = "Para one stays here.\n\nThe claim is bold. And the rent carries\n\nthe bill for all of us.\n\nLast para stays.\n";
    let out2 = reanchor_all(&merged_back, old, rewrap);
    assert_eq!(out2[0].state, State::Open);
    assert_eq!(out2[0].anchor.exact, "The claim is bold.");
    assert_eq!(
        out2[0].anchor.block_hash,
        Some(block_hash(rewrap, out2[0].anchor.start))
    );
}

#[test]
fn merge_keeps_both_annotations_open() {
    let old =
        "First para holds the rent claim here.\n\nSecond para holds the transit claim there.\n";
    let mut a = ann("a", old, "rent claim");
    a.anchor = a.anchor.clone().with_block_hash(old);
    let mut b = ann("b", old, "transit claim");
    b.anchor = b.anchor.clone().with_block_hash(old);
    let new = "First para holds the rent claim here. Second para holds the transit claim there.\n";
    let out = reanchor_all(&[a, b], old, new);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(out[1].state, State::Open);
    let hash = Some(block_hash(new, out[0].anchor.start));
    assert_eq!(out[0].anchor.block_hash, hash);
    assert_eq!(out[1].anchor.block_hash, hash, "one enclosing block now");
    assert_eq!(out[1].anchor.exact, "transit claim");
}

#[test]
fn split_inside_quote_keeps_it_attached() {
    let old = "Intro stays.\n\nThe rent carries the bill for every shop on the street.\n";
    let mut x = ann("a", old, "the rent carries the bill");
    x.anchor = x.anchor.clone().with_block_hash(old);
    let new = "Intro stays.\n\nThe rent carries\n\nthe bill for every shop on the street.\n";
    let out = reanchor_all(std::slice::from_ref(&x), old, new);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(
        out[0].anchor.exact, "The rent carries the bill",
        "the readable quote, not a slice holding the blank line"
    );
    assert!(!out[0].anchor.exact.contains("\n\n"));
    assert_eq!(out[0].anchor.start, find(new, "rent").0 - 4);
    assert_eq!(
        out[0].anchor.block_hash,
        Some(block_hash(new, out[0].anchor.start))
    );
}

#[test]
fn hash_less_anchor_split_inside_quote_keeps_readable_quote() {
    // Review finding 3: seeded/imported anchors carry no block_hash (the demo
    // library's cards). A split inside the quote must not bake the new blank
    // line into the stored quote.
    let old = "Intro stays.\n\nThe rent carries the bill for every shop on the street.\n";
    let x = ann("a", old, "the rent carries the bill");
    assert_eq!(x.anchor.block_hash, None, "fixture: hash-less anchor");
    let exact_before = x.anchor.exact.clone();
    let new = "Intro stays.\n\nThe rent carries\n\nthe bill for every shop on the street.\n";
    let out = reanchor_all(std::slice::from_ref(&x), old, new);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(out[0].anchor.exact, exact_before);
    assert!(!out[0].anchor.exact.contains("\n\n"));
    assert_eq!(out[0].anchor.block_hash, None);
    assert_eq!(out[0].anchor.start, find(new, "rent").0 - 4);
}

#[test]
fn paragraph_relative_seeded_anchor_split_inside_quote_keeps_readable_quote() {
    // Review round 2: the demo library's seeded sidecars (demo_library.py
    // `anchor_in_block`) store offsets inside the quote's own paragraph, not
    // note-wide. The old-side block for the structural check must be derived
    // by locating the stored text in the old note, not from those offsets
    // (which name a word in an earlier paragraph of the old note).
    let p1 = "Intro paragraph stays here.";
    let p2 = "The rent carries the bill for every shop on the street.";
    let old = format!("{p1}\n\n{p2}\n");
    let quote = "carries the bill for every shop";
    let rel = p2.find(quote).unwrap();
    let mut x = ann("a", &old, quote);
    x.anchor = delu_annot::Anchor {
        exact: quote.to_owned(),
        prefix: p2[rel.saturating_sub(32)..rel].to_owned(),
        suffix: p2[rel + quote.len()..].to_owned(),
        start: rel,
        end: rel + quote.chars().count(),
        block_hash: None,
    };
    // The fixture really is seed-shaped: the stored start, read note-wide,
    // lands in the first paragraph.
    assert!(
        rel < p1.len(),
        "fixture: relative start inside paragraph one"
    );
    let new = format!("{p1}\n\nThe rent carries\n\nthe bill for every shop on the street.\n");
    let out = reanchor_all(std::slice::from_ref(&x), &old, &new);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(
        out[0].anchor.exact, quote,
        "no blank line baked into the stored quote"
    );
    assert!(!out[0].anchor.exact.contains("\n\n"));
    assert_eq!(out[0].anchor.block_hash, None);
    assert_eq!(out[0].anchor.start, find(&new, "carries").0);
}

#[test]
fn split_inside_quote_then_edit_elsewhere_keeps_readable_quote() {
    // Browser path, second sync: after the split-inside-quote sync above, a
    // later edit in an earlier paragraph re-anchors again. The stored quote
    // must stay readable through that sync too.
    let p1 = "Intro paragraph stays here.";
    let p2 = "The rent carries the bill for every shop on the street.";
    let old = format!("{p1}\n\n{p2}\n");
    let quote = "carries the bill for every shop";
    let rel = p2.find(quote).unwrap();
    let mut x = ann("a", &old, quote);
    x.anchor = delu_annot::Anchor {
        exact: quote.to_owned(),
        prefix: p2[rel.saturating_sub(32)..rel].to_owned(),
        suffix: p2[rel + quote.len()..].to_owned(),
        start: rel,
        end: rel + quote.chars().count(),
        block_hash: None,
    };
    let split = format!("{p1}\n\nThe rent carries\n\nthe bill for every shop on the street.\n");
    let step1 = reanchor_all(std::slice::from_ref(&x), &old, &split);
    assert_eq!(
        step1[0].anchor.exact, quote,
        "step 1 (the split) is readable"
    );
    // A typed edit in the earlier paragraph, then the next sync.
    let edited = "Intro paragraph stays here. Everybody claims nobody ever watches the street at night.\n\nThe rent carries\n\nthe bill for every shop on the street.\n";
    let step2 = reanchor_all(&step1, &split, edited);
    assert_eq!(step2[0].state, State::Open);
    assert_eq!(
        step2[0].anchor.exact, quote,
        "step 2 (edit elsewhere) keeps the readable quote"
    );
    assert!(!step2[0].anchor.exact.contains("\n\n"));
}

#[test]
fn seeded_bench_shape_split_then_edit_keeps_readable_quote() {
    // The browser shape: frontmatter, several paragraphs before the quoted
    // one, the quote starting at its paragraph's first word (seed-relative
    // start 0), a split inside a word of the quote, then a typed edit in an
    // earlier paragraph synced afterwards.
    let front = "---\nid: 01JDEMO\nstatus: draft\n---\n\n# Title\n\n";
    let filler = "Filler paragraph one stays put here.\n\nFiller paragraph two also stays.\n\n";
    let who = "A street is watched by the people who use it, or it is not watched at all.";
    let bench = "Put a bench outside every third doorway and the street would look after itself. It is the cheapest piece of public safety a council can buy.";
    let old = format!("{front}{filler}{who}\n\n{bench}\n");
    let quote = "Put a bench outside every third doorway and the street would look after itself.";
    let mut x = ann("a", &old, quote);
    x.anchor = delu_annot::Anchor {
        exact: quote.to_owned(),
        prefix: String::new(),
        suffix: bench[quote.len()..].to_owned(),
        start: 0,
        end: quote.chars().count(),
        block_hash: None,
    };
    let split = format!(
        "{front}{filler}{who}\n\nPut a bench o\n\nutside every third doorway and the street would look after itself. It is the cheapest piece of public safety a council can buy.\n"
    );
    let step1 = reanchor_all(std::slice::from_ref(&x), &old, &split);
    assert_eq!(step1[0].anchor.exact, quote, "step 1 (the split sync)");
    let edited = format!(
        "{front}{filler}{who} Everybody claims nobody ever watches the street at night and nobody can prove who was there.\n\nPut a bench o\n\nutside every third doorway and the street would look after itself. It is the cheapest piece of public safety a council can buy.\n"
    );
    let step2 = reanchor_all(&step1, &split, &edited);
    assert_eq!(step2[0].state, State::Open);
    assert_eq!(
        step2[0].anchor.exact, quote,
        "step 2 (the edit-elsewhere sync)"
    );
}

#[test]
fn word_edit_still_marks_stale() {
    // A split plus a changed word in the same old block is a real edit.
    let old =
        "Para one stays here.\n\nThe claim is bold. And the rent carries the bill for all of us.\n";
    let mut x = ann("a", old, "The claim is bold.");
    x.anchor = x.anchor.clone().with_block_hash(old);
    let new = "Para one stays here.\n\nThe claim is bold.\n\nAnd the rent carries the tab for all of us.\n";
    let out = reanchor_all(std::slice::from_ref(&x), old, new);
    assert_eq!(out[0].state, State::Stale);
    // A deleted quote is still Detached (covered above too, kept explicit).
    let gone = reanchor_all(std::slice::from_ref(&x), old, "Para one stays here.\n");
    assert_eq!(gone[0].state, State::Detached);
}

#[test]
fn pinned_and_dismissed_keep_state_but_move() {
    let old = "Hello brave new world, indeed.";
    let new = "Oh. Hello brave new world, indeed.";
    for st in [State::Pinned, State::Dismissed, State::Accepted] {
        let mut x = ann("a", old, "brave new world");
        x.state = st;
        let out = reanchor_all(&[x.clone()], old, new);
        assert_eq!(out[0].state, st);
        assert_eq!(out[0].anchor.start, x.anchor.start + 4);
        let gone = reanchor_all(&[x], old, "nothing at all related to that sentence");
        assert_eq!(gone[0].state, st, "never overrides user decisions");
    }
}

#[test]
fn reanchor_events_describe_changes() {
    let old = "Hello brave new world, indeed.";
    let new = "Oh. Hello brave new world, indeed.";
    let before = vec![ann("a", old, "brave new world"), ann("b", old, "indeed")];
    let mut after = reanchor_all(&before, old, new);
    after[1].state = State::Detached;
    let mut n = 0;
    let evs = reanchor_events(&before, &after, 99, || {
        n += 1;
        format!("ev{n}").into()
    });
    assert_eq!(evs.len(), 3);
    let folded = {
        let mut all: Vec<Event> = before
            .iter()
            .map(|b| Event::Created {
                event_id: format!("c{}", b.id).into(),
                at: 1,
                annotation: b.clone(),
            })
            .collect();
        all.extend(evs);
        fold(&all)
    };
    assert_eq!(folded[0].anchor, after[0].anchor);
    assert_eq!(folded[1].state, State::Detached);
}

#[test]
fn quote_validation() {
    assert_eq!(
        quote_in_text(ESSAY, "developers will build"),
        Some(find(ESSAY, "developers will build"))
    );
    assert!(quote_in_text(ESSAY, "DEVELOPERS  will\nbuild").is_some());
    assert!(quote_in_text(ESSAY, "developers will not build").is_none());
}

#[test]
fn block_hash_stable() {
    assert_eq!(block_hash(ESSAY, 20), block_hash(ESSAY, 30));
    assert_ne!(
        block_hash(ESSAY, 20),
        block_hash(ESSAY, ESSAY.chars().count() - 5)
    );
}

fn sample_log() -> Vec<Event> {
    let x = ann("a", ESSAY, QUOTE);
    vec![
        Event::Created {
            event_id: "e1".into(),
            at: 10,
            annotation: x,
        },
        Event::Replied {
            event_id: "e2".into(),
            at: 20,
            id: "a".into(),
            reply: Reply {
                id: "r1".into(),
                author: Author::User,
                body: "hm \"quoted\" ünï 😀".into(),
                at: 20,
            },
        },
        Event::StateChanged {
            event_id: "e3".into(),
            at: 30,
            id: "a".into(),
            state: State::Pinned,
        },
    ]
}

#[test]
fn jsonl_round_trip_and_fold() {
    let evs = sample_log();
    let text = to_jsonl(&evs).unwrap();
    let p = parse_jsonl(&text);
    assert!(p.errors.is_empty());
    assert_eq!(p.events, evs);
    let out = fold(&p.events);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].state, State::Pinned);
    assert_eq!(out[0].replies.len(), 1);
    assert_eq!(out[0].updated_at, 30);
    let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(first["type"], "created");
    assert_eq!(first["annotation"]["kind"], "assumption");
    assert_eq!(first["annotation"]["by"], "ai");
}

#[test]
fn truncated_trailing_line_is_tolerated() {
    let mut text = to_jsonl(&sample_log()).unwrap();
    text.push_str("{\"type\":\"state_changed\",\"event_id\":\"e9\",\"at\"");
    let p = parse_jsonl(&text);
    assert_eq!(p.events.len(), 3);
    assert_eq!(p.errors.len(), 1);
    assert_eq!(p.errors[0].line, 4);
}

#[test]
fn merge_laws() {
    let all = sample_log();
    let a = to_jsonl(&all[..2]).unwrap();
    let b = to_jsonl(&all[1..]).unwrap();
    let ab = merge_logs(&a, &b).unwrap();
    assert_eq!(ab, merge_logs(&b, &a).unwrap());
    assert_eq!(ab, merge_logs(&ab, &ab).unwrap());
    assert_eq!(ab, merge_logs(&ab, &a).unwrap());
    assert_eq!(ab, to_jsonl(&all).unwrap());
    // Associativity with a third log.
    let c = to_jsonl(&[Event::Deleted {
        event_id: "e0".into(),
        at: 5,
        id: "zzz".into(),
    }])
    .unwrap();
    assert_eq!(
        merge_logs(&merge_logs(&a, &b).unwrap(), &c).unwrap(),
        merge_logs(&a, &merge_logs(&b, &c).unwrap()).unwrap()
    );
    // Folding the merge equals folding the union.
    assert_eq!(fold(&parse_jsonl(&ab).events), fold(&all));
}

#[test]
fn concurrent_edits_converge() {
    // Two devices each add a state change offline; after merge both see the same result.
    let base = to_jsonl(&sample_log()[..1]).unwrap();
    let dev1 = format!(
        "{base}{}",
        to_jsonl(&[Event::StateChanged {
            event_id: "d1".into(),
            at: 100,
            id: "a".into(),
            state: State::Dismissed
        }])
        .unwrap()
    );
    let dev2 = format!(
        "{base}{}",
        to_jsonl(&[Event::StateChanged {
            event_id: "d2".into(),
            at: 101,
            id: "a".into(),
            state: State::Accepted
        }])
        .unwrap()
    );
    let m1 = merge_logs(&dev1, &dev2).unwrap();
    let m2 = merge_logs(&dev2, &dev1).unwrap();
    assert_eq!(m1, m2);
    assert_eq!(fold(&parse_jsonl(&m1).events)[0].state, State::Accepted);
}

#[test]
fn fold_order_is_deterministic() {
    let mut evs = sample_log();
    let mut b = ann("b", ESSAY, "rents fall");
    b.created_at = 0;
    evs.push(Event::Created {
        event_id: "e4".into(),
        at: 5,
        annotation: b,
    });
    let f1 = fold(&evs);
    evs.reverse();
    assert_eq!(f1, fold(&evs));
    assert_eq!(f1[0].id.as_str(), "b");
}

#[test]
fn typing_inside_a_seeded_quote_stales_then_recovers() {
    // Beta.2 QA 2 at the store layer, seeded bench shape: a paragraph-relative
    // anchor that gained a block hash (a reattach after a merge) goes Stale
    // when words inside its quote change, and Open again when they return.
    let front = "---\nid: 01JDEMO\nstatus: draft\n---\n\n# Title\n\n";
    let filler = "Filler paragraph one stays put here.\n\nFiller paragraph two also stays.\n\n";
    let who = "A street is watched by the people who use it, or it is not watched at all.";
    let bench = "Put a bench outside every third doorway and the street would look after itself. It is the cheapest piece of public safety a council can buy.";
    let old = format!("{front}{filler}{who}\n\n{bench}\n");
    let quote = "Put a bench outside every third doorway and the street would look after itself.";
    let mut x = ann("a", &old, quote);
    x.anchor = delu_annot::Anchor {
        exact: quote.to_owned(),
        prefix: String::new(),
        suffix: bench[quote.len()..].to_owned(),
        start: 0,
        end: quote.chars().count(),
        block_hash: Some(block_hash(&old, old.find(quote).unwrap())),
    };
    let typed = old.replace("doorway", "doorzqway");
    let step1 = reanchor_all(std::slice::from_ref(&x), &old, &typed);
    assert_eq!(
        step1[0].state,
        State::Stale,
        "words inside the quote changed"
    );
    let back = reanchor_all(&step1, &typed, &old);
    assert_eq!(back[0].state, State::Open, "the text restored");
    assert_eq!(back[0].anchor.exact, quote);
}

#[test]
fn typing_in_a_later_half_after_a_split_stales_then_recovers() {
    // Review r1 finding 5: after a split inside the quote, typing in the
    // second half is a real edit inside the quote, not another rewrap:
    // Stale (not Open, not Detached), and restoring the text reopens it.
    let quote = "Put a bench outside every third doorway and the street would look after itself.";
    let bench = format!("{quote} It is the cheapest piece of public safety a council can buy.");
    let front = "---\nid: X\n---\n\n# Title\n\nFiller paragraph one stays put here.\n\n";
    let old = format!("{front}{bench}\n");
    let mut x = ann("a", &old, quote);
    x.anchor = x.anchor.clone().with_block_hash(&old);
    let (h1, h2all) = bench.split_at(bench.find("every ").unwrap() + 6);
    let split = format!("{front}{h1}\n\n{h2all}\n");
    let s1 = reanchor_all(std::slice::from_ref(&x), &old, &split);
    assert_eq!(s1[0].state, State::Open, "the split alone is structural");
    assert_eq!(
        s1[0].anchor.exact, quote,
        "readable quote kept across the split"
    );
    let typed = split.replacen("third doorway", "zthird doorway", 1);
    let s2 = reanchor_all(&s1, &split, &typed);
    assert_eq!(
        s2[0].state,
        State::Stale,
        "typed inside the quote's second half"
    );
    let back = reanchor_all(&s2, &typed, &split);
    assert_eq!(back[0].state, State::Open, "the text restored");
}

#[test]
fn punctuation_boundary_split_keeps_quote_open_with_hash() {
    // B1: the split lands before the quote's final period. The fuzzy span
    // ends before the period, but the quote's content chars are still
    // contiguous (whitespace aside) overlapping the span: Open, hash refreshed.
    let quote = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";
    let old =
        format!("# Parking\n\n{quote} Nobody ever rides the bus by choice in this town at all.\n");
    let mut x = ann("a", &old, quote);
    x.anchor = x.anchor.clone().with_block_hash(&old);
    let old_hash = x.anchor.block_hash.clone();
    let split = old.replacen("today now. Nobody", "today now\n\n. Nobody", 1);
    let out = reanchor_all(std::slice::from_ref(&x), &old, &split);
    assert_eq!(out[0].state, State::Open, "pure punctuation-boundary split");
    assert_eq!(out[0].anchor.exact, quote);
    assert_ne!(
        out[0].anchor.block_hash, old_hash,
        "hash refreshed to the new block"
    );
    assert_eq!(
        out[0].anchor.block_hash,
        Some(block_hash(&split, out[0].anchor.start))
    );
    let back = reanchor_all(&out, &split, &old);
    assert_eq!(back[0].state, State::Open, "merged back");
    assert_eq!(back[0].anchor.exact, quote);
}

#[test]
fn punctuation_boundary_split_keeps_hashless_quote_open() {
    let quote = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";
    let old =
        format!("# Parking\n\n{quote} Nobody ever rides the bus by choice in this town at all.\n");
    let x = ann("a", &old, quote);
    assert_eq!(x.anchor.block_hash, None);
    let split = old.replacen("today now. Nobody", "today now\n\n. Nobody", 1);
    let out = reanchor_all(std::slice::from_ref(&x), &old, &split);
    assert_eq!(out[0].state, State::Open);
    assert_eq!(out[0].anchor.exact, quote);
    assert_eq!(out[0].anchor.block_hash, None);
    let back = reanchor_all(&out, &split, &old);
    assert_eq!(back[0].state, State::Open);
}

#[test]
fn split_before_punctuation_then_type_inside_quote_stales_then_recovers() {
    let quote = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";
    let old =
        format!("# Parking\n\n{quote} Nobody ever rides the bus by choice in this town at all.\n");
    let split = old.replacen("today now. Nobody", "today now\n\n. Nobody", 1);
    for hashed in [true, false] {
        let mut x = ann("a", &old, quote);
        if hashed {
            x.anchor = x.anchor.clone().with_block_hash(&old);
        }
        let s1 = reanchor_all(std::slice::from_ref(&x), &old, &split);
        assert_eq!(s1[0].state, State::Open, "hashed={hashed}");
        // Letter edit in the first half.
        let t1 = split.replacen("rent carries", "rentz carries", 1);
        let o1 = reanchor_all(&s1, &split, &t1);
        // With a hash the first block changed: Stale. Hash-less anchors carry
        // no stale signal for their first block (pre-existing semantics; the
        // hashless case the spec pins is the later-half one below).
        assert_eq!(
            o1[0].state,
            if hashed { State::Stale } else { State::Open },
            "first-half typing, hashed={hashed}"
        );
        let r1 = reanchor_all(&o1, &t1, &split);
        assert_eq!(r1[0].state, State::Open, "restored, hashed={hashed}");
        // Letter edit in the second half: the period block becomes "z. Nobody".
        let t2 = split.replacen("\n\n. Nobody", "\n\nz. Nobody", 1);
        let o2 = reanchor_all(&s1, &split, &t2);
        assert_eq!(
            o2[0].state,
            State::Stale,
            "second-half typing, hashed={hashed}"
        );
        let r2 = reanchor_all(&o2, &t2, &split);
        assert_eq!(r2[0].state, State::Open, "restored, hashed={hashed}");
    }
}

#[test]
fn punctuation_only_edit_inside_quote_stales() {
    let quote = "Everyone always agrees that the rent carries the bill today now.";
    let old = format!("{quote} Nobody disagrees with anyone about it here.\n");
    let mut x = ann("a", &old, quote);
    x.anchor = x.anchor.clone().with_block_hash(&old);
    for edited in ["today now,", "today now?"] {
        let new = old.replacen("today now.", edited, 1);
        let out = reanchor_all(std::slice::from_ref(&x), &old, &new);
        assert_eq!(out[0].state, State::Stale, "{edited}");
        let back = reanchor_all(&out, &new, &old);
        assert_eq!(back[0].state, State::Open, "restored from {edited}");
    }
}

#[test]
fn case_only_edit_inside_quote_stales() {
    let quote = "Everyone always agrees that the rent carries the bill today now.";
    let old = format!("{quote} Nobody disagrees with anyone about it here.\n");
    let mut x = ann("a", &old, quote);
    x.anchor = x.anchor.clone().with_block_hash(&old);
    let new = old.replacen("Everyone", "everyone", 1);
    let out = reanchor_all(std::slice::from_ref(&x), &old, &new);
    assert_eq!(
        out[0].state,
        State::Stale,
        "case is content, not whitespace"
    );
    let back = reanchor_all(&out, &new, &old);
    assert_eq!(back[0].state, State::Open);
}

#[test]
fn whitespace_only_edit_inside_quote_stays_open() {
    // Deliberate store rule (structural_rewrap): whitespace inside the quote
    // is not an edit. Reversible only as a policy change there, not here.
    let quote = "Everyone always agrees that the rent carries the bill today now.";
    let old = format!("{quote} Nobody disagrees with anyone about it here.\n");
    let mut x = ann("a", &old, quote);
    x.anchor = x.anchor.clone().with_block_hash(&old);
    for edited in [
        old.replacen("the rent", "the  rent", 1),
        old.replacen("the rent", "the\trent", 1),
    ] {
        let out = reanchor_all(std::slice::from_ref(&x), &old, &edited);
        assert_eq!(out[0].state, State::Open, "whitespace-only edit");
        assert_eq!(
            out[0].anchor.block_hash,
            Some(block_hash(&edited, out[0].anchor.start))
        );
    }
    // And after a split (double space inside the first half).
    let split = old.replacen("today now. Nobody", "today now\n\n. Nobody", 1);
    let s1 = reanchor_all(std::slice::from_ref(&x), &old, &split);
    let edited = split.replacen("the rent", "the  rent", 1);
    let out = reanchor_all(&s1, &split, &edited);
    assert_eq!(
        out[0].state,
        State::Open,
        "whitespace-only edit after split"
    );
}

#[test]
fn split_at_word_boundary_mid_word_and_leading_punctuation_stays_open() {
    let cases: [(&str, &str, &str); 3] = [
        // word boundary: "every |third"
        (
            "Put a bench outside every third doorway and the street would look after itself.",
            "Put a bench outside every third doorway and the street would look after itself.",
            "Put a bench outside every\n\nthird doorway and the street would look after itself.",
        ),
        // mid-word: "man|dates"
        (
            "The mandates talk is cheap and always was.",
            "The mandates talk is cheap and always was.",
            "The man\ndates talk is cheap and always was.",
        ),
        // leading punctuation lands in the next block: quote starts "(the ...".
        (
            "He said (the rent carries the bill) and then left for good.",
            "(the rent carries the bill)",
            "He said\n\n(the rent carries the bill) and then left for good.",
        ),
    ];
    for (full, quote, split) in cases {
        let old = format!("{full}\n");
        let mut x = ann("a", &old, quote);
        x.anchor = x.anchor.clone().with_block_hash(&old);
        let out = reanchor_all(std::slice::from_ref(&x), &old, split);
        assert_eq!(out[0].state, State::Open, "split text: {split:?}");
        assert_eq!(out[0].anchor.exact, quote);
        let back = reanchor_all(&out, split, &old);
        assert_eq!(back[0].state, State::Open, "merged back: {split:?}");
    }
}
