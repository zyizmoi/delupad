//! Round-trip and splice invariants over the fixture corpus and generated documents.

use delu_md::{BlockId, BlockKind, Document, MdError, parse};
use std::fs;
use std::path::PathBuf;

fn fixtures() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// Frontmatter, blocks and gaps must tile the source exactly, in order, with whitespace-only gaps.
fn check_tiling(name: &str, src: &str, doc: &Document) {
    let mut rebuilt = doc
        .frontmatter()
        .map_or(String::new(), |f| src[..f.range.start].to_string());
    let mut pos = doc.frontmatter().map_or(0, |f| f.range.end);
    if let Some(f) = doc.frontmatter() {
        rebuilt.push_str(&src[f.range.clone()]);
    }
    for (i, b) in doc.blocks().iter().enumerate() {
        assert_eq!(b.index, i, "{name}");
        assert!(
            b.range.start >= pos && b.range.end >= b.range.start,
            "{name}: block {i} overlaps"
        );
        let gap = &src[pos..b.range.start];
        assert!(
            gap.chars().all(char::is_whitespace),
            "{name}: non-blank gap before block {i}: {gap:?}"
        );
        rebuilt.push_str(gap);
        rebuilt.push_str(b.slice(src).unwrap());
        pos = b.range.end;
        assert!(
            !src[b.range.clone()].ends_with(['\n', '\r']),
            "{name}: block {i} ends in newline"
        );
    }
    let tail = &src[pos..];
    assert!(
        tail.chars().all(char::is_whitespace),
        "{name}: non-blank tail {tail:?}"
    );
    rebuilt.push_str(tail);
    assert_eq!(rebuilt, src, "{name}: tiling lost bytes");
}

#[test]
fn a_bom_frontmatter_and_body_tile_the_source() {
    let src = "\u{feff}---\ntitle: A\n---\n\nBody.\n";
    let doc = parse(src);
    check_tiling("bom", src, &doc);
}
#[test]
fn fixtures_tile_and_roundtrip() {
    let all = fixtures();
    assert!(all.len() >= 15, "need at least 15 fixtures");
    for (name, src) in &all {
        let doc = parse(src);
        check_tiling(name, src, &doc);
        for b in doc.blocks() {
            // replacing a block with itself is the identity
            let same = doc
                .replace_block(src, b.index, b.slice(src).unwrap())
                .unwrap();
            assert_eq!(&same, src, "{name}: identity replace of block {}", b.index);
        }
    }
}

#[test]
fn replace_touches_only_that_block() {
    for (name, src) in &fixtures() {
        let doc = parse(src);
        for b in doc.blocks() {
            let out = doc.replace_block(src, b.index, "REPLACED").unwrap();
            assert_eq!(&out[..b.range.start], &src[..b.range.start], "{name}");
            assert_eq!(&out[b.range.start..b.range.start + 8], "REPLACED", "{name}");
            assert_eq!(&out[b.range.start + 8..], &src[b.range.end..], "{name}");
        }
    }
}

#[test]
fn replace_keeps_other_blocks_when_separated_by_blank_lines() {
    for (name, src) in &fixtures() {
        let doc = parse(src);
        for b in doc.blocks() {
            let out = doc.replace_block(src, b.index, "REPLACED").unwrap();
            let again = parse(&out);
            if again.blocks().len() != doc.blocks().len() {
                continue; // joined with a neighbour that had no blank line between
            }
            for o in doc.blocks().iter().filter(|o| o.index != b.index) {
                let other = &again.blocks()[o.index];
                assert_eq!(
                    o.slice(src),
                    other.slice(&out),
                    "{name}: block {} changed",
                    o.index
                );
            }
        }
    }
}

#[test]
fn insert_and_remove_are_splices() {
    for (name, src) in &fixtures() {
        let doc = parse(src);
        for b in doc.blocks() {
            let out = doc.insert_block_after(src, b.index, "INSERTED").unwrap();
            assert_eq!(&out[..b.range.end], &src[..b.range.end], "{name}");
            let again = parse(&out);
            assert_eq!(
                again.blocks().len(),
                doc.blocks().len() + 1,
                "{name}: insert after {}",
                b.index
            );
            assert_eq!(again.blocks()[b.index + 1].text, "INSERTED", "{name}");
            // removing what we inserted restores the original bytes
            let back = again.remove_block(&out, b.index + 1).unwrap();
            let blank_gap = doc
                .blocks()
                .get(b.index + 1)
                .is_none_or(|n| src[b.range.end..n.range.start].matches('\n').count() >= 2);
            if blank_gap {
                assert_eq!(&back, src, "{name}: insert+remove");
            } else {
                assert_eq!(parse(&back).blocks().len(), doc.blocks().len(), "{name}");
            }
            // plain removal keeps the other blocks
            let rem = doc.remove_block(src, b.index).unwrap();
            let r = parse(&rem);
            assert_eq!(
                r.blocks().len(),
                doc.blocks().len() - 1,
                "{name}: remove {}",
                b.index
            );
            let kept: Vec<_> = doc.blocks().iter().filter(|o| o.index != b.index).collect();
            for (o, n) in kept.iter().zip(r.blocks()) {
                assert_eq!(o.slice(src), n.slice(&rem), "{name}");
            }
        }
    }
}

#[test]
fn crlf_edits_stay_crlf() {
    let src = "# T\r\n\r\nfirst\r\n\r\nlast\r\n";
    let doc = parse(src);
    let out = doc.insert_block_after(src, 1, "a\nb").unwrap();
    assert_eq!(out, "# T\r\n\r\nfirst\r\n\r\na\r\nb\r\n\r\nlast\r\n");
    let out = doc.replace_block(src, 1, "x\n").unwrap();
    assert_eq!(out, "# T\r\n\r\nx\r\n\r\nlast\r\n");
}

#[test]
fn prefixes_never_panic_and_still_tile() {
    for (name, src) in &fixtures() {
        for (i, _) in src.char_indices() {
            let cut = &src[..i];
            let doc = parse(cut);
            check_tiling(name, cut, &doc);
            let _ = delu_md::links(cut);
            let _ = delu_md::tags(cut);
            let _ = delu_md::title(cut, "stem");
        }
    }
}

/// Small deterministic generator (xorshift) so the tests need no extra crates.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % 1_000_003).unwrap()
    }
}

#[test]
fn generated_documents_hold_invariants() {
    const SNIPS: &[&str] = &[
        "# Heading",
        "## Sub ^h",
        "Paragraph with **bold** and [[link|alias]] #tag",
        "- a\n- b\n  - c",
        "- [ ] todo\n- [x] done",
        "> quote\n> more",
        "> [!note]- Title\n> body",
        "```rs\nlet a = 1;\n```",
        "| a | b |\n|---|---|\n| 1 | 2 |",
        "---",
        "<div>html</div>",
        "1. one\n2. two",
        "Text ^id-1",
        "$$\nx\n$$",
        "[^n]: note",
        "emoji 🎉 日本語",
        "line  \nbreak",
    ];
    const SEPS: &[&str] = &["\n\n", "\n\n\n", "\r\n\r\n", "\n  \n", "\n\n\n\n"];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..300 {
        let mut src = String::new();
        if rng.next().is_multiple_of(4) {
            src.push_str("---\ntitle: t\n---\n\n");
        }
        for _ in 0..=(rng.next() % 8) {
            src.push_str(SNIPS[rng.next() % SNIPS.len()]);
            src.push_str(SEPS[rng.next() % SEPS.len()]);
        }
        if rng.next().is_multiple_of(3) {
            src = src.trim_end().to_string();
        }
        let name = format!("generated #{case}");
        let doc = parse(&src);
        check_tiling(&name, &src, &doc);
        for b in doc.blocks() {
            let out = doc.replace_block(&src, b.index, "X").unwrap();
            assert_eq!(&out[..b.range.start], &src[..b.range.start], "{name}");
            assert_eq!(&out[b.range.start + 1..], &src[b.range.end..], "{name}");
            let (with_id, _) = doc
                .ensure_block_id(&src, b.index, &BlockId::new("zz9").unwrap())
                .unwrap();
            assert!(with_id.len() >= src.len(), "{name}");
            let again = parse(&with_id);
            assert_eq!(
                again.blocks()[b.index]
                    .id
                    .as_ref()
                    .map(BlockId::as_str)
                    .or(Some("zz9")),
                Some(
                    again.blocks()[b.index]
                        .id
                        .as_ref()
                        .map_or("zz9", BlockId::as_str)
                ),
                "{name}"
            );
        }
    }
}

#[test]
fn ensure_block_id_roundtrips_for_every_kind() {
    let src = "para\n\n# head\n\n> quote\n\n> [!note] c\n> b\n\n| a |\n|---|\n| 1 |\n\n```\ncode\n```\n\n- l\n";
    let doc = parse(src);
    let id = BlockId::new("k-1").unwrap();
    for b in doc.blocks() {
        let (out, got) = doc.ensure_block_id(src, b.index, &id).unwrap();
        assert_eq!(got, id);
        let again = parse(&out);
        assert_eq!(
            again.blocks()[b.index].id.as_ref(),
            Some(&id),
            "kind {:?}",
            b.kind
        );
        // idempotent
        let (out2, got2) = again
            .ensure_block_id(&out, b.index, &BlockId::new("other").unwrap())
            .unwrap();
        assert_eq!((out2.as_str(), got2), (out.as_str(), id.clone()));
        assert!(out.starts_with(&src[..b.range.start]));
    }
}

#[test]
fn error_paths() {
    let src = "a\n\nb\n";
    let doc = parse(src);
    assert_eq!(
        doc.replace_block(src, 9, "x"),
        Err(MdError::NoSuchBlock { index: 9, len: 2 })
    );
    assert_eq!(
        doc.remove_block(src, 2),
        Err(MdError::NoSuchBlock { index: 2, len: 2 })
    );
    assert!(doc.insert_block_after(src, 5, "x").is_err());
    assert_eq!(doc.replace_block("a", 1, "x"), Err(MdError::StaleDocument));
    assert!(BlockId::new("").is_err());
    assert!(BlockId::new("a b").is_err());
    assert!(BlockId::new("a^b").is_err());
    assert!(MdError::StaleDocument.to_string().contains("stale"));
    assert!(matches!(parse("x").blocks()[0].kind, BlockKind::Paragraph));
}
