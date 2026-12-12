//! Envelope merge matrix: BOM, front matter, and per-line EOLs through `merge_markdown`.
//!
//! The generator is hand-rolled and deterministic (§6.1 of
//! `docs/architecture/note-envelope.md`): a seed picks every dimension, and the explicit
//! case list crosses the small ones. Every case asserts that the merge really reaches
//! `split` (no early return), so a green run is not vacuous.

// Reason: short names keep the scenario setups readable.
#![allow(clippy::many_single_char_names)]

use delu_sync::merge_markdown;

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

    /// One cell of the matrix.
    #[derive(Clone, Copy, Debug)]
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
        /// 0 none, 1 ours, 2 theirs, 3 both.
        pub head_edit: u8,
        /// 0 none, 1 ours, 2 theirs, 3 both.
        pub body_edit: u8,
    }

    impl Dims {
        #[must_use]
        pub fn has_fm(self) -> bool {
            self.fm != Fm::None
        }

        #[must_use]
        pub fn has_head(self) -> bool {
            matches!(self.fm, Fm::Normal | Fm::Only)
        }

        #[must_use]
        pub fn has_body(self) -> bool {
            !self.only_front_matter && self.fm != Fm::Only
        }

        fn eols(self) -> Eols {
            match self.eol {
                EolKind::Lf => Eols {
                    open: "\n",
                    key: "\n",
                    close: "\n",
                    body: "\n",
                    body2: "\n",
                },
                EolKind::Crlf => Eols {
                    open: "\r\n",
                    key: "\r\n",
                    close: "\r\n",
                    body: "\r\n",
                    body2: "\r\n",
                },
                EolKind::MixedFmLfBodyCrlf => Eols {
                    open: "\n",
                    key: "\n",
                    close: "\n",
                    body: "\r\n",
                    body2: "\r\n",
                },
                EolKind::MixedFmCrlfBodyLf => Eols {
                    open: "\r\n",
                    key: "\r\n",
                    close: "\r\n",
                    body: "\n",
                    body2: "\n",
                },
                EolKind::MixedBodyLines => Eols {
                    open: "\n",
                    key: "\n",
                    close: "\n",
                    body: "\r\n",
                    body2: "\n",
                },
            }
        }
    }

    struct Eols {
        open: &'static str,
        key: &'static str,
        close: &'static str,
        body: &'static str,
        body2: &'static str,
    }

    pub struct Case {
        pub name: String,
        pub dims: Dims,
        pub base: String,
        pub ours: String,
        pub theirs: String,
        pub want: String,
    }

    impl Dims {
        #[must_use]
        pub fn name(self) -> String {
            format!(
                "bom={} feef={} fm={:?} eol={:?} tail={} only={} head={} body={}",
                self.bom,
                self.mid_feef,
                self.fm,
                self.eol,
                self.trailing_eol,
                self.only_front_matter,
                self.head_edit,
                self.body_edit
            )
        }
    }

    /// Builds one note. `head` and `body` are bit sets of edits: 1 ours, 2 theirs.
    #[must_use]
    pub fn note(d: Dims, head: u8, body: u8) -> String {
        let e = d.eols();
        let mut s = String::new();
        if d.bom {
            s.push_str(BOM);
        }
        if d.has_fm() {
            s.push_str("---");
            s.push_str(e.open);
            if d.fm != Fm::Empty {
                let title = if head & 1 != 0 { "TO" } else { "T" };
                let status = if head & 2 != 0 { "done" } else { "draft" };
                let _ = write!(s, "title: {title}{}status: {status}{}", e.key, e.key);
            }
            s.push_str("---");
            s.push_str(e.close);
        }
        if d.has_body() {
            if d.has_fm() {
                s.push_str(e.body);
            }
            let one = if body & 1 != 0 { "OneX." } else { "One." };
            let two = if body & 2 != 0 { "TwoX." } else { "Two." };
            s.push_str(one);
            s.push(' ');
            if d.mid_feef {
                s.push('\u{feff}');
            }
            s.push_str(two);
            s.push_str(" [[Target]]");
            s.push_str(e.body);
            s.push_str("Another line.");
            s.push_str(e.body2);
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

    /// Zeroes the edits that cannot change bytes, then makes the case divergent: one of
    /// the sides has an edit the other lacks, and the expected union differs from both.
    #[must_use]
    pub fn normalize(mut d: Dims) -> Dims {
        if !d.has_head() {
            d.head_edit = 0;
        }
        if !d.has_body() {
            d.body_edit = 0;
        }
        let (head, body) = (d.head_edit, d.body_edit);
        // A pair reaches a real merge only when each side changes something the other does
        // not, so no side is already the expected result.
        let divergent = matches!((head, body), (3, _) | (_, 3) | (1, 2) | (2, 1));
        if !divergent {
            if d.has_body() {
                d.body_edit = 3;
                d.head_edit = 0;
            } else {
                d.head_edit = 3;
                d.body_edit = 0;
            }
        }
        d
    }
}

use note_gen::{Case, Dims, EolKind, FMS, Fm};

fn make(mut d: Dims) -> Case {
    // Redundant dimensions collapse: only-front-matter for a note with no body is the same
    // case whether the flag is set or not, and an empty front matter cannot carry an edit.
    // Canonical shapes: None and Empty always carry a body (they have no keys to edit),
    // Normal always has one, and Only never does.
    if d.fm == Fm::Only {
        d.only_front_matter = true;
    }
    if d.fm == Fm::None || d.fm == Fm::Empty {
        d.only_front_matter = false;
    }
    if d.fm == Fm::Normal && d.only_front_matter {
        d.fm = Fm::Only;
    }
    if d.only_front_matter {
        d.mid_feef = false;
    }
    let d = note_gen::normalize(d);
    let base = note_gen::note(d, 0, 0);
    let ours = note_gen::note(d, d.head_edit & 1, d.body_edit & 1);
    let theirs = note_gen::note(d, d.head_edit & 2, d.body_edit & 2);
    // The expected note is the union of both sides' edits.
    let want = note_gen::note(d, d.head_edit, d.body_edit);
    Case {
        name: d.name(),
        dims: d,
        base,
        ours,
        theirs,
        want,
    }
}

/// Every small dimension crossed, with the edit pairs that give a divergent merge.
fn cases() -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    for bom in [false, true] {
        for mid_feef in [false, true] {
            for fm in FMS {
                for eol in note_gen::EOLS {
                    for trailing_eol in [false, true] {
                        for only_front_matter in [false, true] {
                            for (head_edit, body_edit) in
                                [(0, 3), (3, 0), (1, 2), (2, 1), (3, 1), (1, 3)]
                            {
                                out.push(make(Dims {
                                    bom,
                                    mid_feef,
                                    fm,
                                    eol,
                                    trailing_eol,
                                    only_front_matter,
                                    head_edit,
                                    body_edit,
                                }));
                            }
                        }
                    }
                }
            }
        }
    }
    // Equivalent dimensions (an edit pair that a front-matter shape cannot express) would
    // repeat a case; keep one per input triple so every row of the matrix is distinct.
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|c| seen.insert((c.base.clone(), c.ours.clone(), c.theirs.clone())));
    out
}

/// One deterministic case per seed, from the same crossed dimensions.
fn seeded(seed: u64) -> Case {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bit = |n: u64| -> u64 {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let d = Dims {
        bom: bit(2) == 1,
        mid_feef: bit(2) == 1,
        fm: FMS[usize::try_from(bit(4)).unwrap_or(0)],
        eol: note_gen::EOLS[usize::try_from(bit(5)).unwrap_or(0)],
        trailing_eol: bit(2) == 1,
        only_front_matter: bit(2) == 1,
        head_edit: u8::try_from(bit(4)).unwrap_or(0),
        body_edit: u8::try_from(bit(4)).unwrap_or(0),
    };
    make(d)
}

fn boms(s: &str) -> usize {
    s.matches(BOM).count()
}

/// 1 when the note has a leading front-matter block, counted from the parser.
fn fm_blocks(s: &str) -> usize {
    usize::from(delu_md::parse(s).frontmatter().is_some())
}

/// The front-matter range starts at byte 0 or 3, never inside the note, and holds exactly
/// the fences it reports.
fn check_envelope(c: &Case, before: &str, after: &str, what: &str) {
    assert_eq!(boms(after), boms(before), "{}: {what} BOM count", c.name);
    if c.dims.bom {
        assert!(after.starts_with(BOM), "{}: {what} moved the BOM", c.name);
    } else {
        assert!(!after.starts_with(BOM), "{}: {what} added a BOM", c.name);
    }
    assert_eq!(
        fm_blocks(after),
        fm_blocks(before),
        "{}: {what} fence count",
        c.name
    );
    if let Some(fm) = delu_md::parse(after).frontmatter() {
        let bom = usize::from(after.starts_with(BOM)) * 3;
        assert_eq!(fm.range.start, bom, "{}: {what} fence moved", c.name);
    }
}

fn assert_reaches_split(c: &Case) {
    assert_ne!(c.base, c.ours, "{}: base == ours", c.name);
    assert_ne!(c.base, c.theirs, "{}: base == theirs", c.name);
    assert_ne!(c.ours, c.theirs, "{}: ours == theirs", c.name);
    assert_ne!(c.want, c.ours, "{}: want == ours", c.name);
    assert_ne!(c.want, c.theirs, "{}: want == theirs", c.name);
}

/// A further, genuinely divergent edit of an already-merged note, on one side only.
fn diverge(text: &str, side: u8) -> String {
    if text.contains("title: ") && text.contains("status: ") {
        return if side == 1 {
            text.replacen("title: ", "title: A", 1)
        } else {
            text.replacen("status: ", "status: B", 1)
        };
    }
    if side == 1 {
        text.replacen("One", "OneA", 1)
    } else {
        text.replacen("Two", "TwoB", 1)
    }
}

#[test]
fn every_generated_case_merges_to_its_expected_composition() {
    let all: Vec<Case> = cases().into_iter().chain((0..4096).map(seeded)).collect();
    for c in &all {
        assert_reaches_split(c);
        let out = merge_markdown(&c.base, &c.ours, &c.theirs, ("laptop", "phone"));
        assert!(out.is_clean(), "{}: unexpected conflict", c.name);
        assert_eq!(out.text, c.want, "{}: merged bytes", c.name);
        check_envelope(c, &c.base, &out.text, "merge");

        // §6.2.5: an identical merge returns the note unchanged.
        assert_eq!(
            merge_markdown(&c.base, &c.base, &c.base, ("laptop", "phone")).text,
            c.base,
            "{}: merge(x,x,x)",
            c.name
        );

        // §6.2.6: idempotent, and a genuinely divergent second merge never compounds.
        let merged = &out.text;
        assert_eq!(
            merge_markdown(merged, merged, merged, ("laptop", "phone")).text,
            *merged,
            "{}: merge(merged,merged,merged)",
            c.name
        );
        let ours2 = diverge(merged, 1);
        let theirs2 = diverge(merged, 2);
        assert_ne!(ours2, theirs2, "{}: ours2 == theirs2", c.name);
        assert_ne!(ours2, *merged, "{}: ours2 == merged", c.name);
        assert_ne!(theirs2, *merged, "{}: theirs2 == merged", c.name);
        let second = merge_markdown(merged, &ours2, &theirs2, ("laptop", "phone"));
        assert!(second.is_clean(), "{}: second merge conflict", c.name);
        check_envelope(c, merged, &second.text, "second merge");
        assert_eq!(
            boms(&second.text),
            boms(merged),
            "{}: second merge compounded the BOM",
            c.name
        );

        // §6.2.9: a mid-file U+FEFF survives at the same place in the body.
        if c.dims.mid_feef {
            assert_eq!(
                boms(&second.text),
                usize::from(c.dims.bom) + 1,
                "{}: mid U+FEFF",
                c.name
            );
            let body = second.text.trim_start_matches(BOM);
            assert!(
                body.contains("One") && body.contains("Two"),
                "{}: body lost text: {body:?}",
                c.name
            );
        }
    }
    assert!(!all.is_empty(), "the matrix must not be empty");
}

#[test]
fn fm_none_reaches_split_with_a_divergent_body() {
    let mut reached = 0;
    for c in cases().into_iter().filter(|c| c.dims.fm == Fm::None) {
        assert_reaches_split(&c);
        assert_ne!(c.base, c.ours, "{}: Fm::None must carry a body", c.name);
        let out = merge_markdown(&c.base, &c.ours, &c.theirs, ("laptop", "phone"));
        assert_eq!(out.text, c.want, "{}: merged bytes", c.name);
        assert_ne!(
            out.text, c.ours,
            "{}: Fm::None took an early return",
            c.name
        );
        assert_ne!(
            out.text, c.theirs,
            "{}: Fm::None took an early return",
            c.name
        );
        reached += 1;
    }
    assert!(reached > 0, "no Fm::None case was generated");
}

#[test]
fn mixed_eol_key_merge_keeps_the_untouched_opening_fence() {
    // FINDING A, §3.4, both directions.
    for (base, want) in [
        (
            format!("{BOM}---\ntitle: T\nstatus: draft\n---\n\r\nOne. Two.\r\n"),
            format!("{BOM}---\ntitle: TO\nstatus: done\n---\n\r\nOne. Two.\r\n"),
        ),
        (
            format!("{BOM}---\r\ntitle: T\r\nstatus: draft\r\n---\r\n\nOne. Two.\n"),
            format!("{BOM}---\r\ntitle: TO\r\nstatus: done\r\n---\r\n\nOne. Two.\n"),
        ),
    ] {
        let ours = base.replace("title: T", "title: TO");
        let theirs = base.replace("draft", "done");
        let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
        assert!(out.is_clean(), "{out:?}");
        assert_eq!(out.text, want, "base {base:?}");
    }
}

#[test]
fn every_line_ending_is_kept_on_a_mixed_body() {
    let base = "---\ntitle: T\n---\n\r\nOne. Two.\r\nThird line\nFourth.\r\n";
    let ours = base.replace("One.", "One!");
    let theirs = base.replace("Two.", "Two!");
    let want = "---\ntitle: T\n---\n\r\nOne! Two!\r\nThird line\nFourth.\r\n";
    let out = merge_markdown(base, &ours, &theirs, ("laptop", "phone"));
    assert_eq!(out.text, want);
    assert!(out.is_clean());
}

#[test]
fn a_bom_and_a_fence_pair_are_never_duplicated() {
    for eol in ["\n", "\r\n"] {
        let base = format!("{BOM}---{eol}title: T{eol}---{eol}{eol}One. Two.{eol}");
        let ours = base.replace("One.", "OneX.");
        let theirs = base.replace("Two.", "TwoX.");
        let want = format!("{BOM}---{eol}title: T{eol}---{eol}{eol}OneX. TwoX.{eol}");
        let out = merge_markdown(&base, &ours, &theirs, ("laptop", "phone"));
        assert_eq!(out.text, want, "eol {eol:?}");
        assert_eq!(out.text.matches(BOM).count(), 1);
        assert_eq!(fm_blocks(&out.text), 1);
    }
}

#[test]
fn utf8_bom_only_and_empty_notes_round_trip_through_merge() {
    for note in ["", BOM] {
        assert_eq!(
            merge_markdown(note, note, note, ("laptop", "phone")).text,
            note
        );
        let ours = format!("{note}x");
        let theirs = format!("{note}y");
        let out = merge_markdown(note, &ours, &theirs, ("laptop", "phone"));
        assert_eq!(boms(&out.text), boms(note), "{note:?}");
    }
}

#[test]
fn generated_cases_are_distinct() {
    // The inputs of the matrix must not collapse into one case, or the coverage is fiction.
    let all = cases();
    let mut distinct: Vec<_> = all
        .iter()
        .map(|c| (c.base.as_str(), c.ours.as_str(), c.theirs.as_str()))
        .collect();
    distinct.sort_unstable();
    let before = distinct.len();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        before,
        "two generated cases have the same (base, ours, theirs) inputs"
    );
    let names: std::collections::BTreeSet<_> = all.iter().map(|c| c.name.clone()).collect();
    assert_eq!(names.len(), all.len(), "two generated cases share a name");
    let mut bases: Vec<_> = all.iter().map(|c| c.base.as_str()).collect();
    bases.sort_unstable();
    bases.dedup();
    assert!(
        bases.len() * 100 / all.len() >= 20,
        "only {}% of generated bases are distinct: the matrix is degenerate",
        bases.len() * 100 / all.len()
    );
    let eols: std::collections::BTreeSet<_> = all.iter().map(|c| c.dims.eol).collect();
    assert_eq!(
        eols.len(),
        note_gen::EOLS.len(),
        "not every EOL shape is covered"
    );
    let fms: std::collections::BTreeSet<_> = all.iter().map(|c| c.dims.fm).collect();
    assert_eq!(
        fms.len(),
        4,
        "not every front-matter shape is covered: {fms:?}"
    );
    let _ = EolKind::Lf;
}
