//! One matrix for every BOM, front-matter, line-ending and edit combination, through each
//! writer that has to keep the envelope byte-exact: relink, save, `write_file_with`, and the
//! title-key path.
//!
//! Every generated case asserts that it reaches the code under test (the relink target exists,
//! the save changes bytes, the doc parses), so a green run cannot be vacuous (§6 of
//! `docs/architecture/note-envelope.md`).

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::markdown::{
    Options, front_matter, front_with_title, full_title, parse_file, write_file_with,
};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::path::PathBuf;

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
    }

    impl Dims {
        #[must_use]
        pub fn has_fm(self) -> bool {
            self.fm != Fm::None
        }

        #[must_use]
        pub fn has_body(self) -> bool {
            self.fm != Fm::Only
        }

        #[must_use]
        pub fn fm_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmLfBodyCrlf | EolKind::MixedBodyLines => "\n",
                EolKind::Crlf | EolKind::MixedFmCrlfBodyLf => "\r\n",
            }
        }

        #[must_use]
        pub fn body_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmCrlfBodyLf => "\n",
                EolKind::Crlf | EolKind::MixedFmLfBodyCrlf | EolKind::MixedBodyLines => "\r\n",
            }
        }

        #[must_use]
        pub fn body_eol2(self) -> &'static str {
            match self.eol {
                EolKind::MixedBodyLines => "\n",
                _ => self.body_eol(),
            }
        }

        #[must_use]
        pub fn name(self) -> String {
            format!(
                "bom={} feef={} fm={:?} eol={:?} tail={}",
                self.bom, self.mid_feef, self.fm, self.eol, self.trailing_eol
            )
        }
    }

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
            s.push_str(d.body_eol2());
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

use note_gen::{Dims, FMS, Fm};

fn cases() -> Vec<Dims> {
    let mut out: Vec<Dims> = Vec::new();
    for bom in [false, true] {
        for mid_feef in [false, true] {
            for fm in FMS {
                for eol in note_gen::EOLS {
                    for trailing_eol in [false, true] {
                        let mut d = Dims {
                            bom,
                            mid_feef,
                            fm,
                            eol,
                            trailing_eol,
                        };
                        if d.fm == Fm::Only {
                            d.mid_feef = false;
                            // Only the front matter's EOL exists; collapse body-only variants.
                            d.eol = if d.fm_eol() == "\r\n" {
                                note_gen::EolKind::Crlf
                            } else {
                                note_gen::EolKind::Lf
                            };
                        }
                        if d.fm == Fm::None {
                            // No fences: only the body's EOL exists.
                            d.eol = if d.body_eol() == "\r\n" {
                                note_gen::EolKind::Crlf
                            } else {
                                note_gen::EolKind::Lf
                            };
                        }
                        if !out.contains(&d) {
                            out.push(d);
                        }
                    }
                }
            }
        }
    }
    for seed in 0..512 {
        out.push(seeded(seed));
    }
    // Two dimension combinations can spell the same bytes (no body, so a body EOL does
    // nothing); keep one per note so every row of the matrix is a distinct input.
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|d| seen.insert(note_gen::note(*d)));
    out
}

fn seeded(seed: u64) -> Dims {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bit = |n: u64| -> u64 {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let mut d = Dims {
        bom: bit(2) == 1,
        mid_feef: bit(2) == 1,
        fm: FMS[usize::try_from(bit(4)).unwrap_or(0)],
        eol: note_gen::EOLS[usize::try_from(bit(5)).unwrap_or(0)],
        trailing_eol: bit(2) == 1,
    };
    if d.fm == Fm::Only || d.fm == Fm::None {
        d.mid_feef = false;
        d.eol = if d.fm_eol() == "\r\n" {
            note_gen::EolKind::Crlf
        } else {
            note_gen::EolKind::Lf
        };
    }
    d
}

fn boms(s: &str) -> usize {
    s.matches(BOM).count()
}

fn fences_from_parser(s: &str) -> usize {
    usize::from(delu_md::parse(s).frontmatter().is_some())
}

fn check_bom(c: &Dims, input: &str, output: &str, what: &str) {
    assert_eq!(
        boms(output),
        boms(input),
        "{}: {what} changed the BOM count: {output:?}",
        c.name()
    );
    if c.bom {
        assert!(
            output.starts_with(BOM),
            "{}: {what} moved the BOM: {output:?}",
            c.name()
        );
    }
    assert_eq!(
        fences_from_parser(output),
        fences_from_parser(input),
        "{}: {what} changed the fence count",
        c.name()
    );
}

/// The front-matter part to pass to `write_file_with`: the BOM, or the front matter, or both.
fn front_of(src: &str) -> &str {
    let layout = delu_md::locate(src);
    if layout.front_matter.is_none() {
        layout.bom()
    } else {
        front_matter(src).0
    }
}

struct Lib {
    dir: PathBuf,
    store: Store,
}

/// The tests of one binary run in parallel, and the wall clock's tick is coarser than a test's
/// start: a time-stamped name can be the same for two, which then share one library directory.
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Lib {
    fn new(files: &[(String, String)]) -> Self {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("delu-bom-matrix-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, text) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("folder");
            std::fs::write(p, text).expect("note");
        }
        let mut store = Store::open_at(dir.clone()).expect("open");
        store.list();
        Self { dir, store }
    }
}

impl Drop for Lib {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The file of `id` as the store now names it (a save may rename it for the title).
fn read_note(lib: &mut Lib, id: &str) -> String {
    let rel = lib
        .store
        .list()
        .into_iter()
        .find(|e| e.id == id)
        .expect("entry after save")
        .meta
        .rel;
    std::fs::read_to_string(lib.dir.join(rel)).expect("saved file")
}

fn typed(doc: &Document, text: &str) -> Document {
    let i = doc
        .blocks
        .iter()
        .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
        .expect("a body paragraph");
    let n = doc.blocks[i].text.len();
    let mut core = Core::new(doc.clone());
    let at = core.doc.blocks[i].id;
    core.sel = Selection::caret(Pos::new(at, n));
    core.insert_text(text);
    core.doc.clone()
}

#[test]
fn the_unchanged_document_round_trips_through_write_file_with_and_save() {
    let all = cases();
    for c in &all {
        let src = note_gen::note(*c);
        let doc = parse_file(&src, "case", None);
        assert_eq!(
            doc.blocks
                .iter()
                .filter(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
                .count(),
            if c.has_body() { 2 } else { 0 },
            "{}: parse reached the body",
            c.name()
        );
        let out = write_file_with(
            &doc,
            front_of(&src),
            &Options {
                original: Some(&src),
                in_place: true,
                file: true,
                ..Default::default()
            },
        );
        assert_eq!(out.text, src, "{}: write_file_with bytes", c.name());
        check_bom(c, &src, &out.text, "write_file_with");
    }
}

#[test]
fn a_typed_character_changes_only_its_block_and_keeps_every_eol() {
    let all = cases();
    let mut edited_cases = 0;
    for c in &all {
        let src = note_gen::note(*c);
        if !c.has_body() {
            // Nothing to type into; saving the unchanged document leaves the file alone.
            let doc = parse_file(&src, "case", None);
            let out = write_file_with(
                &doc,
                front_of(&src),
                &Options {
                    original: Some(&src),
                    in_place: true,
                    file: true,
                    ..Default::default()
                },
            );
            assert_eq!(out.text, src, "{}: front-matter-only note", c.name());
            continue;
        }
        let doc = parse_file(&src, "case", None);
        let edited = typed(&doc, "!");
        let out = write_file_with(
            &edited,
            front_of(&src),
            &Options {
                original: Some(&src),
                in_place: true,
                file: true,
                ..Default::default()
            },
        );
        let want = if !src.ends_with('\n') {
            format!("{src}!")
        } else {
            let i = src.rfind('\n').expect("a final line break");
            let at = if i > 0 && src.as_bytes()[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            let mut w = String::with_capacity(src.len() + 1);
            w.push_str(&src[..at]);
            w.push('!');
            w.push_str(&src[at..]);
            w
        };
        assert_eq!(out.text, want, "{}: typed bytes", c.name());
        check_bom(c, &src, &out.text, "typed save");
        edited_cases += 1;
    }
    assert!(edited_cases > 0, "no editable case was generated");
}

#[test]
fn relink_rewrites_only_the_body_links() {
    let all = cases();
    let mut files: Vec<(String, String)> = Vec::new();
    for (i, c) in all.iter().enumerate() {
        files.push((format!("Journal/case_{i:02}.md"), note_gen::note(*c)));
    }
    files.push((
        "Essays/Target.md".to_string(),
        "# Target\n\nThe body.\n".to_string(),
    ));
    let mut lib = Lib::new(&files);
    let target = lib
        .store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Essays/Target.md")
        .expect("target")
        .id;
    lib.store.rename(&target, "Renamed").expect("rename");
    let listed = lib.store.list();
    let mut linked = 0;
    for (i, c) in all.iter().enumerate() {
        let rel = format!("Journal/case_{i:02}.md");
        let original = &files[i].1;
        let got = std::fs::read_to_string(lib.dir.join(&rel)).expect("rewritten case");
        check_bom(c, original, &got, "relink");
        let want = if c.has_body() {
            linked += 1;
            original.replace("[[Target]]", "[[Renamed]]")
        } else {
            original.clone()
        };
        assert_eq!(got, want, "{}: relink bytes", c.name());

        // Saving the loaded document unchanged writes the same bytes back.
        let id = listed
            .iter()
            .find(|e| e.meta.rel == rel)
            .expect("case entry")
            .id
            .clone();
        let doc = lib.store.load_for_edit(&id, false).expect("load case");
        lib.store.save_editor(&id, &doc).expect("save case");
        let written = std::fs::read_to_string(lib.dir.join(&rel)).expect("saved case");
        assert_eq!(written, got, "{}: unchanged save bytes", c.name());
    }
    assert!(linked > 0, "no relink case carried a body link");
}

#[test]
fn frontmatter_set_through_a_save_is_byte_exact() {
    // The store path writes a `delu-title:` key Delu owns; only that line and the BOM reattach
    // may change. The front matter's own CRLF, the closing fence's LF and the body's CRLF stay.
    let src = format!("{BOM}---\ntitle: T\r\nstatus: draft\r\n---\n\r\nOne. Two.\r\n");
    let mut lib = Lib::new(&[("Note.md".to_string(), src.clone())]);
    let id = lib
        .store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Note.md")
        .expect("entry")
        .id;
    let mut doc = lib.store.load_for_edit(&id, false).expect("load");
    doc.title.text = "A: much longer title".to_string();
    lib.store.save(&id, &doc).expect("save");
    let got = read_note(&mut lib, &id);
    let want = format!(
        "{BOM}---\ntitle: T\r\nstatus: draft\r\ndelu-title: \"A: much longer title\"\r\n---\n\r\nOne. Two.\r\n"
    );
    assert_eq!(got, want);
    assert_eq!(got.matches(BOM).count(), 1);

    // Removing the title again gives back the original bytes after a rename.
    let mut doc = lib.store.load_for_edit(&id, false).expect("reload");
    doc.title.text = "Note".to_string();
    lib.store.save(&id, &doc).expect("save again");
    let got = read_note(&mut lib, &id);
    assert!(!got.contains("delu-title"), "{got:?}");
    assert!(got.contains("\r\nOne. Two.\r\n"), "{got:?}");
}

#[test]
fn a_double_bom_note_has_no_front_matter() {
    let double = format!("{BOM}{BOM}---\ntitle: T\n---\nBody\n");
    let single = format!("{BOM}---\ntitle: T\n---\nBody\n");
    let mut lib = Lib::new(&[
        ("Double.md".to_string(), double),
        ("Single.md".to_string(), single),
    ]);
    let id_of = |lib: &mut Lib, rel: &str| {
        lib.store
            .list()
            .into_iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("{rel} is listed"))
            .id
    };
    let double_id = id_of(&mut lib, "Double.md");
    let single_id = id_of(&mut lib, "Single.md");
    // The second U+FEFF is body text: the note starts with no front matter at all.
    assert_eq!(lib.store.front_matter_of(&double_id), "");
    // The single-BOM note keeps its block, without the BOM itself.
    assert_eq!(
        lib.store.front_matter_of(&single_id),
        "---\ntitle: T\n---\n"
    );
}

#[test]
fn the_title_reader_keeps_the_authors_key() {
    let front = "---\ntitle: The author's\n---\n";
    assert_eq!(full_title("", "stem"), "stem");
    // A name that cannot hold the title is not the author's key to touch.
    let layout = delu_md::locate(front);
    let out = front_with_title(front, "A: much longer title", "stem", false, None, &layout);
    assert!(out.contains("title: The author's"), "{out:?}");
    assert!(
        out.contains("delu-title: \"A: much longer title\""),
        "{out:?}"
    );
}

#[test]
fn generated_shapes_are_distinct_and_cover_the_matrix() {
    let all = cases();
    let names: std::collections::BTreeSet<_> = all.iter().map(|d| d.name()).collect();
    assert_eq!(names.len(), all.len(), "two generated shapes share a name");
    let distinct: std::collections::BTreeSet<_> = all.iter().map(|d| note_gen::note(*d)).collect();
    assert_eq!(
        distinct.len(),
        all.len(),
        "two generated notes are identical"
    );
    let fms: std::collections::BTreeSet<_> = all.iter().map(|d| d.fm).collect();
    assert_eq!(fms.len(), 4, "not every front-matter shape is covered");
    let eols: std::collections::BTreeSet<_> = all.iter().map(|d| d.eol).collect();
    assert_eq!(eols.len(), 5, "not every EOL shape is covered");
}
