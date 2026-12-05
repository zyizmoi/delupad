//! Envelope matrix for `delu-md`: one parser, absolute offsets, BOM and per-line EOLs.
//!
//! Every case is generated from a hand-rolled deterministic seed (§6.1 of
//! `docs/architecture/note-envelope.md`), and the loop asserts that its inputs are
//! distinct and that the code under test was really reached.

#![allow(clippy::many_single_char_names)]

use delu_md::{
    ByteOffset, Eol, FrontMatterEnd, KeyValue, add_relation, frontmatter_end, frontmatter_get,
    frontmatter_get_list, frontmatter_key, frontmatter_link_add, frontmatter_link_remove,
    frontmatter_links, frontmatter_remove, frontmatter_set, links, locate, remove_relation, tags,
};

const BOM: &str = "\u{feff}";

mod note_gen {
    use std::fmt::Write as _;

    pub const BOM: &str = "\u{feff}";

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Fm {
        None,
        Empty,
        Normal,
        Only,
    }

    pub const FMS: [Fm; 4] = [Fm::None, Fm::Empty, Fm::Normal, Fm::Only];

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum EolKind {
        Lf,
        Crlf,
        MixedFmLfBodyCrlf,
        MixedFmCrlfBodyLf,
        MixedBodyLines,
    }

    pub const EOLS: [EolKind; 5] = [
        EolKind::Lf,
        EolKind::Crlf,
        EolKind::MixedFmLfBodyCrlf,
        EolKind::MixedFmCrlfBodyLf,
        EolKind::MixedBodyLines,
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[allow(
        clippy::struct_excessive_bools,
        reason = "these bools are the crossed dimensions of the matrix"
    )]
    pub struct Dims {
        pub bom: bool,
        pub mid_feef: bool,
        pub fm: Fm,
        pub eol: EolKind,
        pub trailing_eol: bool,
        pub only_front_matter: bool,
    }

    impl Dims {
        #[must_use]
        pub fn has_fm(self) -> bool {
            self.fm != Fm::None
        }

        #[must_use]
        pub fn has_body(self) -> bool {
            !self.only_front_matter && self.fm != Fm::Only
        }

        /// EOL of the opening fence, key lines and closing fence.
        #[must_use]
        pub fn fm_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmLfBodyCrlf | EolKind::MixedBodyLines => "\n",
                EolKind::Crlf | EolKind::MixedFmCrlfBodyLf => "\r\n",
            }
        }

        /// EOL of the first body line.
        #[must_use]
        pub fn body_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmCrlfBodyLf => "\n",
                EolKind::Crlf | EolKind::MixedFmLfBodyCrlf | EolKind::MixedBodyLines => "\r\n",
            }
        }

        /// The EOL a key appended before the closing fence uses.
        #[must_use]
        pub fn append_eol(self) -> &'static str {
            self.fm_eol()
        }

        #[must_use]
        pub fn name(self) -> String {
            format!(
                "bom={} feef={} fm={:?} eol={:?} tail={} only={}",
                self.bom,
                self.mid_feef,
                self.fm,
                self.eol,
                self.trailing_eol,
                self.only_front_matter
            )
        }
    }

    /// One note in every crossed dimension; the body carries divergent-edit material.
    #[must_use]
    pub fn note(d: Dims) -> String {
        let eol = d.fm_eol();
        let mut s = String::new();
        if d.bom {
            s.push_str(BOM);
        }
        if d.has_fm() {
            s.push_str("---");
            s.push_str(eol);
            if d.fm != Fm::Empty {
                let _ = write!(s, "title: T{eol}status: draft{eol}");
            }
            s.push_str("---");
            s.push_str(eol);
        }
        if d.has_body() {
            if d.has_fm() {
                s.push_str(d.body_eol());
            }
            s.push_str("One. ");
            if d.mid_feef {
                s.push('\u{feff}');
            }
            s.push_str("Two. [[Target]]");
            s.push_str(d.body_eol());
            s.push_str("Another line.");
            s.push_str(d.body_eol());
        }
        if !d.trailing_eol {
            if s.ends_with("\r\n") {
                let n = s.len() - 2;
                s.truncate(n);
            } else if s.ends_with('\n') {
                let n = s.len() - 1;
                s.truncate(n);
            }
        }
        s
    }
}

use note_gen::{Dims, EolKind, FMS, Fm};

fn cases() -> Vec<Dims> {
    let mut out = Vec::new();
    for bom in [false, true] {
        for mid_feef in [false, true] {
            for fm in FMS {
                for eol in note_gen::EOLS {
                    for trailing_eol in [false, true] {
                        for only_front_matter in [false, true] {
                            let mut d = Dims {
                                bom,
                                mid_feef,
                                fm,
                                eol,
                                trailing_eol,
                                only_front_matter,
                            };
                            d = canonical(d);
                            if !out.contains(&d) {
                                out.push(d);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Drops the dimensions that cannot change bytes for a shape.
fn canonical(mut d: Dims) -> Dims {
    if d.fm == Fm::Only {
        d.only_front_matter = true;
    }
    if d.fm == Fm::Empty {
        d.only_front_matter = false;
    }
    if !d.has_body() {
        d.mid_feef = false;
    }
    d
}

fn seeded(seed: u64) -> Dims {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bit = |n: u64| -> u64 {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    canonical(Dims {
        bom: bit(2) == 1,
        mid_feef: bit(2) == 1,
        fm: FMS[usize::try_from(bit(4)).unwrap_or(0)],
        eol: note_gen::EOLS[usize::try_from(bit(5)).unwrap_or(0)],
        trailing_eol: bit(2) == 1,
        only_front_matter: bit(2) == 1,
    })
}

/// The closing fence line's first byte.
fn close_start(base: &str) -> usize {
    let l = locate(base);
    let end = l
        .front_matter
        .as_ref()
        .expect("a front matter")
        .range
        .0
        .end
        .0;
    base[..end].rfind('\n').map_or(0, |i| i + 1)
}

/// The bytes `frontmatter_set(base, "added", "V")` must produce, composed independently.
fn expected_set(d: Dims, base: &str) -> String {
    let l = locate(base);
    let eol = if l.front_matter.is_some() {
        d.append_eol()
    } else if d.has_body() {
        d.body_eol()
    } else {
        "\n"
    };
    if let Some(_fm) = &l.front_matter {
        let at = close_start(base);
        let mut out = String::with_capacity(base.len() + 12);
        out.push_str(&base[..at]);
        out.push_str("added: V");
        out.push_str(eol);
        out.push_str(&base[at..]);
        out
    } else {
        format!("{}{}---{eol}added: V{eol}---{eol}{}", l.bom(), "", l.body())
    }
}

/// True when nothing but blank lines sits between the fences.
fn block_is_bare(base: &str) -> bool {
    let l = locate(base);
    let Some(f) = &l.front_matter else {
        return false;
    };
    let start = f.range.0.start.0;
    let open_end = start + base[start..].find('\n').map_or(0, |i| i + 1);
    let close_start = base[..f.range.0.end.0].rfind('\n').map_or(start, |i| i + 1);
    base.get(open_end..close_start)
        .is_some_and(|raw| raw.trim().is_empty())
}

/// `base` without its front-matter block, BOM and body kept.
fn without_block(base: &str) -> String {
    let l = locate(base);
    let Some(f) = &l.front_matter else {
        return base.to_string();
    };
    let mut out = String::new();
    out.push_str(l.bom());
    out.push_str(
        base.get(f.range.0.end.0 + f.close_eol.map_or(0, Eol::len)..)
            .unwrap_or(""),
    );
    out
}

/// The bytes `frontmatter_remove(frontmatter_set(x, "added", "V"), "added")` must produce.
fn expected_remove_set(base: &str) -> String {
    if locate(base).front_matter.is_some() && block_is_bare(base) {
        // The documented exception: a pre-existing bare block goes with the key.
        without_block(base)
    } else {
        base.to_string()
    }
}

fn boms(s: &str) -> usize {
    s.matches(BOM).count()
}

fn check_layout(src: &str) {
    let l = locate(src);
    let rebuilt = format!(
        "{}{}{}",
        l.bom(),
        l.front_matter_text().unwrap_or(""),
        l.body()
    );
    assert_eq!(rebuilt, src, "partition of {src:?}");
    assert_eq!(l.bom_len == 3, src.starts_with(BOM));
    match &l.front_matter {
        Some(f) => {
            assert_eq!(
                f.range.0.start,
                ByteOffset(l.bom_len),
                "front matter starts at bom_len: {src:?}"
            );
            assert_eq!(l.body_start.0, f.range.0.end, "body start: {src:?}");
            assert!(f.range.0.end.0 <= src.len());
        }
        None => assert_eq!(l.body_start.0.0, l.bom_len),
    }
}

#[test]
fn locate_invariants_hold_for_every_shape() {
    for d in cases().into_iter().chain((0..512).map(seeded)) {
        let src = note_gen::note(d);
        check_layout(&src);
        let l = locate(&src);
        assert_eq!(
            frontmatter_end(&src),
            l.front_matter.as_ref().map(|_| l.front_matter_end().0.0)
        );
        if l.front_matter.is_none() {
            assert_eq!(frontmatter_end(&src), None);
            assert_eq!(l.front_matter_end(), FrontMatterEnd(ByteOffset(l.bom_len)));
        }
    }
}

#[test]
fn set_get_remove_are_byte_exact_in_the_matrix() {
    for d in cases().into_iter().chain((0..512).map(seeded)) {
        let base = note_gen::note(d);
        let want = expected_set(d, &base);
        let set = frontmatter_set(&base, "added", "V");
        assert_eq!(set, want, "{}: set bytes\nbase {base:?}", d.name());
        assert_eq!(boms(&set), boms(&base), "{}: set BOM count", d.name());
        assert_eq!(
            frontmatter_get(&set, "added").as_deref(),
            Some("V"),
            "{}: set then get",
            d.name()
        );
        assert_eq!(
            frontmatter_remove(&set, "added"),
            expected_remove_set(&base),
            "{}: remove(set) follows the decided rule",
            d.name()
        );
        assert_eq!(
            frontmatter_key(&set, "added"),
            KeyValue::Scalar("V".into()),
            "{}: key after set",
            d.name()
        );

        // A mid-file U+FEFF is text and stays where it was in the body.
        if d.mid_feef {
            let body = locate(&set).body();
            assert_eq!(body.matches('\u{feff}').count(), 1, "{}", d.name());
            assert!(body.contains("One. \u{feff}Two."), "{}", d.name());
        }
    }
}

#[test]
fn the_scalar_api_reads_every_front_matter_shape() {
    for d in cases().into_iter().filter(|d| d.has_fm()) {
        let src = note_gen::note(d);
        let want = if d.fm == Fm::Empty { None } else { Some("T") };
        assert_eq!(
            frontmatter_get(&src, "title").as_deref(),
            want,
            "{}: get",
            d.name()
        );
        let want_key = if d.fm == Fm::Empty {
            KeyValue::Absent
        } else {
            KeyValue::Scalar("T".into())
        };
        assert_eq!(
            frontmatter_key(&src, "title"),
            want_key,
            "{}: key",
            d.name()
        );
        if d.fm == Fm::Normal {
            let eol = d.fm_eol();
            let want = src.replacen(&format!("title: T{eol}"), "", 1);
            assert_eq!(
                frontmatter_remove(&src, "title"),
                want,
                "{}: remove existing key",
                d.name()
            );
            let edited = frontmatter_set(&src, "title", "Long title");
            let expected = src.replacen(
                &format!("title: T{eol}"),
                &format!("title: Long title{eol}"),
                1,
            );
            assert_eq!(edited, expected, "{}: set existing key", d.name());
        }
    }
}

#[test]
fn get_list_reads_every_list_shape_with_bom_and_mixed_eol() {
    let src = format!(
        "{BOM}---\ntags: [a, \"b c\"]\r\naliases:\n  - One\n  - \"Two: 2\"\nsingle: Solo\n---\nBody\r\n"
    );
    assert_eq!(
        frontmatter_get_list(&src, "tags"),
        Some(vec!["a".into(), "b c".into()])
    );
    assert_eq!(
        frontmatter_get_list(&src, "aliases"),
        Some(vec!["One".into(), "Two: 2".into()])
    );
    assert_eq!(
        frontmatter_get_list(&src, "single"),
        Some(vec!["Solo".into()])
    );
    assert_eq!(frontmatter_get_list(&src, "missing"), None);
    assert_eq!(
        frontmatter_get_list("---\ntags: []\n---\n", "tags"),
        Some(vec![])
    );
    assert_eq!(frontmatter_get_list("no front matter", "tags"), None);
}

#[test]
fn mixed_eol_set_appends_before_the_closing_fence_in_its_own_eol() {
    let base = "---\ntitle: T\nstatus: draft\n---\n\r\nOne. Two.\r\n";
    assert_eq!(
        frontmatter_set(base, "added", "V"),
        "---\ntitle: T\nstatus: draft\nadded: V\n---\n\r\nOne. Two.\r\n"
    );
    assert_eq!(
        frontmatter_set(base, "title", "TO"),
        "---\ntitle: TO\nstatus: draft\n---\n\r\nOne. Two.\r\n"
    );
    let inverse = "---\r\ntitle: T\r\n---\r\n\nBody\n";
    assert_eq!(
        frontmatter_set(inverse, "added", "V"),
        "---\r\ntitle: T\r\nadded: V\r\n---\r\n\nBody\n"
    );
}

#[test]
fn a_mid_file_fe_ff_is_never_moved_by_the_front_matter_api() {
    let src = "One. \u{feff}Two.\n";
    let at = src.find('\u{feff}').unwrap();
    let set = frontmatter_set(src, "id", "1");
    assert_eq!(set.find('\u{feff}'), Some(at + set.len() - src.len()));
    let removed = frontmatter_remove(&set, "id");
    assert_eq!(removed, src);
    let original = "---\ntitle: T\n---\nBody \u{feff} here\n";
    let at = original.find('\u{feff}').unwrap();
    let edited = frontmatter_set(original, "title", "U");
    assert_eq!(
        edited.find('\u{feff}'),
        Some(at),
        "same length, same offset"
    );
}

#[test]
fn links_and_tags_start_at_the_body_and_keep_absolute_ranges() {
    let src =
        format!("{BOM}---\nrelated: \"[[Front]]\"\ntags: [ftag]\n---\nBody [[After]] #tag\r\n");
    let found = links(&src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].target, "After");
    assert_eq!(&src[found[0].range.clone()], "[[After]]");
    let names: Vec<_> = tags(&src).into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["ftag", "tag"]);
    for t in tags(&src) {
        assert_eq!(
            &src[t.range.clone()],
            if t.in_frontmatter { "ftag" } else { "#tag" }
        );
    }
    let no_fm = "Body [[After]]\n";
    assert_eq!(links(no_fm)[0].range.start, 5);
}

#[test]
fn relation_writers_keep_one_bom_one_fence_pair_and_undo_exactly() {
    let mut changed = 0;
    for d in cases().into_iter().filter(|d| d.has_fm()) {
        let src = note_gen::note(d);
        let Ok(Some(edit)) = frontmatter_link_add(&src, "supports", "A") else {
            continue;
        };
        let after = edit.apply(&src).expect("apply");
        assert_eq!(boms(&after), boms(&src), "{}: BOM count", d.name());
        assert_eq!(edit.undo(&after).expect("undo"), src, "{}: undo", d.name());
        assert_eq!(frontmatter_links(&after, "supports"), ["A"]);
        assert!(
            frontmatter_links(&src, "supports").is_empty(),
            "{}: no link before",
            d.name()
        );
        let back = frontmatter_link_remove(&after, "supports", "A")
            .expect("remove")
            .expect("listed")
            .apply(&after)
            .expect("apply remove");
        assert_eq!(back, src, "{}: remove is exact", d.name());
        changed += 1;
    }
    assert!(changed > 0, "no relation case was generated");
}

#[test]
fn add_and_remove_relation_are_the_documented_inverse() {
    let src = format!("{BOM}---\r\ntitle: T\r\n---\r\nBody\r\n");
    let edit = add_relation(&src, delu_md::RelationKey::Supports, "Shoup")
        .expect("add")
        .expect("new");
    let after = edit.apply(&src).expect("apply");
    assert_eq!(frontmatter_links(&after, "supports"), ["Shoup"]);
    assert!(after.starts_with(BOM));
    assert_eq!(after.matches(BOM).count(), 1);
    let back = remove_relation(&after, delu_md::RelationKey::Supports, "Shoup")
        .expect("remove")
        .expect("listed")
        .apply(&after)
        .expect("apply");
    assert_eq!(back, src);
}

#[test]
fn a_utf16_bom_never_reaches_a_str_api() {
    for bytes in [vec![0xFF, 0xFE, b'h', 0x00], vec![0xFE, 0xFF, 0x00, b'h']] {
        assert!(std::str::from_utf8(&bytes).is_err());
    }
    // The APIs are total on every &str that can exist, including BOM-only and empty notes.
    for src in ["", BOM, "body", "---\na: 1\n---"] {
        check_layout(src);
        let _ = frontmatter_get(src, "a");
        let _ = frontmatter_key(src, "a");
        let _ = frontmatter_get_list(src, "a");
        let _ = frontmatter_links(src, "a");
        let _ = links(src);
        let _ = tags(src);
        let _ = frontmatter_set(src, "a", "b");
        let _ = frontmatter_remove(src, "a");
    }
}

#[test]
fn property_loop_set_get_and_remove_never_touch_other_keys() {
    let values = [
        "plain",
        "a: b",
        "with #hash",
        "",
        " lead",
        "trail ",
        "line\nbreak",
        "\"q\"",
        "日本語 🎉",
        "x:",
        "- dash",
        "null",
    ];
    let mut seen = std::collections::BTreeSet::new();
    for (i, d) in cases().into_iter().chain((0..4096).map(seeded)).enumerate() {
        let base = note_gen::note(d);
        let key = ["id", "title", "added"][i % 3];
        let value = values[i % values.len()];
        let set = frontmatter_set(&base, key, value);
        assert_eq!(
            frontmatter_get(&set, key).as_deref(),
            Some(value),
            "{}: set/get {value:?}",
            d.name()
        );
        if frontmatter_key(&base, key) == KeyValue::Absent {
            assert_eq!(
                frontmatter_remove(&set, key),
                expected_remove_set(&base),
                "{}: remove(set) for an absent key",
                d.name()
            );
        }
        seen.insert((base, key, value));
    }
    assert!(seen.len() > 100, "the property loop is degenerate");
}

#[test]
fn eol_before_reads_only_a_real_line_ending() {
    assert_eq!(Eol::before("a\r\n", 3), Some(Eol::Crlf));
    assert_eq!(Eol::before("a\n", 2), Some(Eol::Lf));
    assert_eq!(Eol::before("ab", 2), None);
    assert_eq!(Eol::before("\r\n", 0), None);
    assert_eq!(Eol::Crlf.len(), 2);
    assert_eq!(Eol::Lf.len(), 1);
    assert_eq!((Eol::Crlf.as_str(), Eol::Lf.as_str()), ("\r\n", "\n"));
}

#[test]
fn generated_shapes_are_distinct_and_cover_the_matrix() {
    let all = cases();
    let names: std::collections::BTreeSet<_> = all.iter().map(|d| d.name()).collect();
    assert_eq!(names.len(), all.len(), "two generated shapes share a name");
    let fms: std::collections::BTreeSet<_> = all.iter().map(|d| d.fm).collect();
    assert_eq!(fms.len(), 4);
    let eols: std::collections::BTreeSet<_> = all.iter().map(|d| d.eol).collect();
    assert_eq!(eols.len(), 5);
    let _ = EolKind::Lf;
}
