//! Slice 1c deterministic gates: allocation counts of the editor hot paths, counted with
//! dhat in testing mode (the delu-graph `live_query_alloc` / delu-annot `merge_cost`
//! pattern). These are integers -- identical on any machine for a given toolchain and
//! input, zero flake, unlike wall-clock frame benches. CI runs this file: `cargo test
//! --workspace --exclude delu-pad` in cicd/ci.yaml includes delu-doc's tests, and this
//! test is not ignored. dhat is a dev-dependency of the test binary only; nothing here
//! reaches a normal build (CONSTITUTION: instrumentation zero-cost unless dev-only).
//!
//! Hot paths measured, each on a warmed-up fixture so one-time lazy growth (undo stacks,
//! caches) is not counted:
//! - typing: `Core::insert_text` for one char and for one word (the keystroke path; the
//!   checkpoint/undo snapshot inside it is exactly the cost a regression would silently
//!   multiply, e.g. a full-document clone per key instead of per typing group);
//! - layout/open: `markdown::parse_file` (note open) and `editor::core::units` (the flat
//!   unit layout every navigation/paint walks);
//! - glyph flow navigation: `next_grapheme`/`prev_grapheme`/`word_at` over a paragraph --
//!   the per-glyph caret movement the glyph-flow reflow rides on. These pure functions
//!   must stay allocation-free: exactly 0 blocks.
//!
//! What is deliberately not counted here: the GPUI-side shaped-glyph clustering
//! (`build_flow_glyphs`/`clusters` in delu-pad). Their inputs come from the platform text
//! system (counts vary by OS and font stack, so an exact count would flake by platform),
//! and delu-pad's binary already owns its global allocator (big_alloc), so dhat cannot be
//! installed in its test binary without replacing the allocator under the whole suite.
//! The allocation-free core they navigate by is gated above instead; see
//! docs/development/profiling.md.
//!
//! Exact counts, no tolerance: REPORT section 5 measured dhat counts as machine-stable
//! integers, and nothing in these four paths legitimately varies run-to-run (hash-map
//! iteration order can change which bucket grows first, never how many blocks a fixed
//! sequence allocates). A failure here means the measured sequence really allocates
//! differently -- update the pinned number only with the new count named in the commit.
#![allow(
    clippy::unwrap_used,
    clippy::print_stderr, // the ALLOC line below is the measurement record, as in delu-graph
)]

use delu_doc::editor::core::{Core, next_grapheme, prev_grapheme, units, word_at};
use delu_doc::markdown::parse_file;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const TEXT: &str = "# Notes\n\n\
Rent caps reduce housing supply in cities where tenants struggle to pay.\n\n\
Second paragraph with a few plain words for typing and glyph navigation.";

fn blocks(f: impl FnOnce()) -> u64 {
    let before = dhat::HeapStats::get().total_blocks;
    f();
    dhat::HeapStats::get().total_blocks - before
}

#[test]
fn hot_path_allocations_stay_exact() {
    // Pinned from the measured run (ALLOC line below): parse 30, units 2, char 13, word 14.
    // Typing +3 vs the pre-clash pin: the clash-token clamp on the keystroke
    // path (round-1 review H4) looks the caret block up by path twice (head
    // and anchor) plus once in the deletion guard.
    const PARSE_BLOCKS: u64 = 30;
    const UNITS_BLOCKS: u64 = 2;
    const TYPE_CHAR_BLOCKS: u64 = 13;
    const TYPE_WORD_BLOCKS: u64 = 14;

    let doc = parse_file(TEXT, "Notes", None);
    assert!(!doc.blocks.is_empty(), "fixture parses to blocks");

    let mut core = Core::new(parse_file(TEXT, "Notes", None));
    // Warm the typing path once (undo stack growth, first checkpoint) before counting.
    core.insert_text("a");
    // (The caret unit is not units[0]: that is the title. The sanity check below scans.)

    let _profiler = dhat::Profiler::builder().testing().build();

    let mut parsed_blocks = 0;
    let parse_blocks = blocks(|| {
        let parsed = parse_file(TEXT, "Notes", None);
        parsed_blocks = parsed.blocks.len();
    });
    assert!(parsed_blocks > 0, "measured parse produced blocks");

    let unit_count = units(&doc).len();
    let units_blocks = blocks(|| {
        assert_eq!(units(&doc).len(), unit_count);
    });

    let type_char_blocks = blocks(|| core.insert_text("b"));
    let type_word_blocks = blocks(|| core.insert_text(" hello"));

    // Glyph navigation: walk the paragraph by grapheme both ways and by word; the pure
    // core allocates nothing, however long the paragraph.
    let nav_blocks = blocks(|| {
        let mut pos = 0;
        let mut forward = 0usize;
        while pos < TEXT.len() {
            pos = next_grapheme(TEXT, pos);
            forward += 1;
        }
        assert_eq!(pos, TEXT.len());
        let mut backward = 0usize;
        while pos > 0 {
            pos = prev_grapheme(TEXT, pos);
            backward += 1;
        }
        assert_eq!(backward, forward);
        let mut at = 0;
        while at < TEXT.len() {
            let word = word_at(TEXT, at);
            at = if word.end > at { word.end } else { at + 1 };
        }
    });

    eprintln!(
        "ALLOC parse_blocks={parse_blocks} units_blocks={units_blocks} \
         type_char_blocks={type_char_blocks} type_word_blocks={type_word_blocks} \
         nav_blocks={nav_blocks} units={unit_count}"
    );

    // The typing assertions are meaningless if nothing was typed: some unit of the
    // warmed-up core must hold the warm char, then b, then the word.
    let landed = core
        .units()
        .iter()
        .filter_map(|u| core.text_of(u.id))
        .any(|t| t.plain_text().contains("ab hello"));
    assert!(landed, "typing landed in some unit");

    assert_eq!(
        parse_blocks, PARSE_BLOCKS,
        "note-open parse allocations changed"
    );
    assert_eq!(
        units_blocks, UNITS_BLOCKS,
        "unit layout allocations changed"
    );
    assert_eq!(
        type_char_blocks, TYPE_CHAR_BLOCKS,
        "one-char typing allocations changed"
    );
    assert_eq!(
        type_word_blocks, TYPE_WORD_BLOCKS,
        "one-word typing allocations changed"
    );
    assert_eq!(nav_blocks, 0, "glyph navigation must stay allocation-free");
}
