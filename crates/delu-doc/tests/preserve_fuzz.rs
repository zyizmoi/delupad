//! Reviewer's fuzz (fixed seeds), sized to run in well under 20 s: hostile
//! base notes x line-ending variants, random op sequences (type, split,
//! join, delete, insert, move, kind-change) through the editor model.
//!
//! Invariants per sequence:
//! - the save is never refused (audit H1: 100 refusals in 20,000 sequences
//!   before the fresh-neighbour forms);
//! - undo-all (editor undo where the ops allow it, else the initial
//!   document snapshot) + save restores the first file byte for byte;
//! - read-back equality (canonical forms agree) for sequences without a
//!   direct kind-change (the kind-change canonical-instability classes are
//!   pre-existing on main and counted, not asserted).

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{Block, BlockKind, Document};
use std::path::Path;
use std::time::Instant;

fn base_dir() -> &'static Path {
    if cfg!(windows) {
        Path::new("C:/notes")
    } else {
        Path::new("/notes")
    }
}

fn parse(src: &str) -> Document {
    delu_doc::markdown::parse_file(src, "t", Some(base_dir()))
}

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
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

const BASES: &[&str] = &[
    "Same line.\n\nSame line.\n\nOther _em_ line.\n\nSame line.\n",
    "<!-- a comment -->\n\n[^9]: looks like a footnote def\n\n[x]: looks like a ref def\n",
    "* outer\n  * inner\n+ plus item\n\n1. one\n1) paren\n2. two\n",
    "| a | b |\n|---|---|\n| x\\|y | z |\n\nPara after table.\n",
    "Claim one.[^1] Claim two.[^long]\n\n[^1]: first note\n[^long]: second note\n",
    "<div>\nraw html\n</div>\n\nAfter html para.\n",
    "See [the site][id] and [other][].\n\n[id]: https://example.com \"T\"\n[other]: https://example.org\n",
    "---\n# comment\ntitle: \"Quoted: Title\"\ntags:\n  - one\n  - two\n---\n\nBody paragraph.\n\nSecond para.\n",
    "Line one  \nline two\\\nline three\n\nNext para.   \n",
    "- outer\n\nPara after.\n\n\tindented code\n\nLast para.\n",
    "Before NUL.\n\nHas \u{0}nul byte.\n\nAfter.\n",
    "这是中文段落 with English。\n\nمرحبا بالعالم para.\n\nCombining e\u{301} mark and 👨‍👩‍👧 emoji.\n",
    "```rust\nlet x = 1;  \n\n```\n\n~~~\ntilde fence\n~~~\n",
    "> [!warning] Watch out\n> quoted body\n\n> plain quote\n\nPara.\n",
];

const SEQS_PER_VARIANT: usize = 120;

fn variants() -> Vec<String> {
    let mut out = Vec::new();
    for b in BASES {
        out.push((*b).to_string()); // LF
        out.push(b.replace('\n', "\r\n")); // CRLF
        // mixed endings: alternate per line
        let mut mixed = String::new();
        for (i, part) in b.split_inclusive('\n').enumerate() {
            if i % 2 == 0 {
                mixed.push_str(part);
            } else {
                mixed.push_str(&part.replace('\n', "\r\n"));
            }
        }
        out.push(mixed);
        out.push(b.trim_end_matches('\n').to_string()); // no final newline
        out.push(format!("\u{feff}{b}")); // BOM body (LF)
    }
    out
}

fn write(src: &str, doc: &Document) -> String {
    delu_doc::markdown::write_file_with(
        doc,
        delu_doc::markdown::front_matter(src).0,
        &delu_doc::markdown::Options {
            base: Some(base_dir()),
            original: Some(src),
            ..Default::default()
        },
    )
    .text
}

fn canon(doc: &Document) -> String {
    delu_doc::markdown::write_file(doc, "", Some(base_dir()))
}

#[test]
fn fuzz_sequences_never_refuse_and_undo_restores() {
    let started = Instant::now();
    let vars = variants();
    let mut refusals = 0usize;
    let mut undo_mismatch = 0usize;
    let mut readback_fail = 0usize;
    let mut readback_kindchange = 0usize;
    let mut total = 0usize;
    let mut first_refusal: Option<String> = None;

    for (vi, src) in vars.iter().enumerate() {
        for seq in 0..SEQS_PER_VARIANT {
            total += 1;
            let mut rng =
                Rng(0x5eed_0001 ^ ((vi as u64) << 32) ^ (seq as u64).wrapping_mul(0x9e37));
            if rng.0 == 0 {
                rng.0 = 1;
            }
            let initial = parse(src);
            let mut core = Core::new(initial.clone());
            let mut editor_undoable = true;
            let mut kind_changed = false;
            let ops = 1 + rng.below(6);
            for _ in 0..ops {
                if core.doc.blocks.is_empty() {
                    break;
                }
                match rng.below(7) {
                    0 => {
                        // type at a random block's end
                        let i = rng.below(core.doc.blocks.len());
                        let b = &core.doc.blocks[i];
                        if b.text.text.is_empty() {
                            continue;
                        }
                        core.sel = Selection::caret(Pos::new(b.id, b.text.len()));
                        core.insert_text(" x");
                    }
                    1 => {
                        // split a text block in the middle (on a char boundary)
                        let i = rng.below(core.doc.blocks.len());
                        let b = &core.doc.blocks[i];
                        let chars: Vec<usize> =
                            b.text.text.char_indices().map(|(at, _)| at).collect();
                        if chars.len() < 4 {
                            continue;
                        }
                        let at = chars[chars.len() / 2];
                        let id = b.id;
                        core.sel = Selection::caret(Pos::new(id, at));
                        core.insert_text("\n");
                    }
                    2 => {
                        let i = rng.below(core.doc.blocks.len());
                        let b = &core.doc.blocks[i];
                        core.sel = Selection::caret(Pos::new(b.id, b.text.len()));
                        core.join_lines();
                    }
                    3 => {
                        let i = rng.below(core.doc.blocks.len());
                        let id = core.doc.blocks[i].id;
                        core.delete_block(id);
                    }
                    4 => {
                        let i = rng.below(core.doc.blocks.len());
                        let id = core.doc.blocks[i].id;
                        core.sel = Selection::caret(Pos::new(id, 0));
                        core.insert_block(Block::text("Inserted block."));
                    }
                    5 => {
                        // move a block: direct document reorder (not an
                        // editor-undoable op here)
                        editor_undoable = false;
                        let n = core.doc.blocks.len();
                        if n < 2 {
                            continue;
                        }
                        let from = rng.below(n);
                        let to = rng.below(n);
                        let b = core.doc.blocks.remove(from);
                        core.doc.blocks.insert(to, b);
                    }
                    _ => {
                        // direct kind-change on a childless block
                        editor_undoable = false;
                        kind_changed = true;
                        let i = rng.below(core.doc.blocks.len());
                        let kind = match rng.below(3) {
                            0 => BlockKind::Text,
                            1 => BlockKind::Bullet,
                            _ => BlockKind::Ordered { seq: None },
                        };
                        let b = &mut core.doc.blocks[i];
                        if !b.children.is_empty() {
                            continue;
                        }
                        b.kind = kind;
                    }
                }
            }

            let saved = write(src, &core.doc);
            let out = delu_doc::markdown::write_file_with(
                &core.doc,
                delu_doc::markdown::front_matter(src).0,
                &delu_doc::markdown::Options {
                    base: Some(base_dir()),
                    original: Some(src),
                    ..Default::default()
                },
            );
            if out.refusal.is_some() {
                refusals += 1;
                if first_refusal.is_none() {
                    first_refusal = Some(format!("variant {vi} seq {seq}: {src:?} => {saved:?}"));
                }
            }
            // Read-back: the saved text parses to the edited document.
            if canon(&parse(&saved)) != canon(&core.doc) {
                if kind_changed {
                    readback_kindchange += 1;
                } else {
                    readback_fail += 1;
                }
            }
            // Undo: editor undo where possible, else the initial snapshot.
            let restored = if editor_undoable {
                for _ in 0..64 {
                    if !core.undo() {
                        break;
                    }
                }
                write(src, &core.doc)
            } else {
                write(src, &initial)
            };
            // The BOM rides in the frontmatter parameter when there is
            // front matter and is the Store's to reattach otherwise; compare
            // without it either way.
            let restored_nb = restored.strip_prefix('\u{feff}').unwrap_or(&restored);
            let src_nb = src.strip_prefix('\u{feff}').unwrap_or(src);
            if restored_nb != src_nb {
                undo_mismatch += 1;
            }
        }
    }

    eprintln!(
        "fuzz: {total} sequences in {:?}; refusals={refusals} undo_mismatch={undo_mismatch} \
         readback_fail={readback_fail} readback_kindchange={readback_kindchange}",
        started.elapsed()
    );
    assert_eq!(refusals, 0, "refusals remain: {first_refusal:?}");
    assert_eq!(undo_mismatch, 0);
    assert_eq!(readback_fail, 0, "read-back failures without kind-change");
}
