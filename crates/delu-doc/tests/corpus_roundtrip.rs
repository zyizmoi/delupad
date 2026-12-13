//! Audit F62: the 1,000-note byte-identical round-trip corpus.
//!
//! A deterministic generator writes 1,000 synthetic UTF-8 Markdown notes plus
//! 10 non-UTF-8 files into a temporary library, covering everything the parser
//! handles (frontmatter, callouts, toggles, columns, tables, code, math,
//! wikilinks, embeds, block ids, footnotes, HTML, CRLF, tabs, trailing
//! spaces, unicode incl. CJK and emoji, very long lines, empty files).
//! Every text is original synthetic prose written for this corpus.
//!
//! The tests are `#[ignore]`d for the local run (`cargo test -p delu-doc`
//! stays seconds-fast) and run in CI's `roundtrip-corpus` step:
//! `cargo test -p delu-doc --test corpus_roundtrip --locked -- --ignored --nocapture`
//!
//! Both tests open the library through `Store` — the app's real open/save
//! path — and assert: (1) open + save with no edit leaves every file
//! byte-identical, non-UTF-8 files untouched and refused; (2) typing into
//! one paragraph changes bytes inside that one block only.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::path::PathBuf;
use std::time::Instant;

const NOTES: usize = 1000;
const BAD: usize = 10;
const TYPED: &str = " EDITED";

fn main_count() -> usize {
    NOTES + BAD
}

/// xorshift64*, the same pocket generator the delu-md round-trip tests use.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

const SENTENCES: &[&str] = &[
    "The ferry crossed at dawn, and nobody on the pier looked up.",
    "She kept the receipts in a biscuit tin, sorted by year and grievance.",
    "A garden behind the station grew thin in the shade of the water tower.",
    "He rewrote the last page three times before the ink dried.",
    "The market opens when the church bell finishes, never before.",
    "Trains to the coast run hourly, weather permitting, crowds permitting too.",
    "The notebook's margins filled with small maps of streets she had not walked.",
    "Winter light through the workshop window made every nail look deliberate.",
    "Someone had chalked a ladder on the wall beside the locked gate.",
    "The recipe calls for patience, which is not sold by weight at any shop I know.",
    "Harbour water slapped the piles and the gulls argued over nothing.",
    "She planted beans in rows too close together and blamed the seed packet.",
    "The archive room smelled of glue, dust, and other people's careful handwriting.",
    "Every bridge in the county has a name the locals refuse to use.",
    "He carried the ladder to the orchard and thought better of the top rung.",
];

const INLINE: &[&str] = &[
    "**bold words**",
    "*italic words*",
    "`code span`",
    "[[Some Other Note]]",
    "[[Some Note|an alias]]",
    "[a relative link](Elsewhere.md)",
    "![a picture](pic.png)",
    "![[embedded-note]]",
    "$x^2 + y^2$",
    "==marked words==",
    "~~struck words~~",
    "中文注脚在这里",
    "emoji 🙂 and 🎉",
    "café e\u{301} combining",
    "<u>underlined</u>",
];

fn paragraph(rng: &mut Rng) -> String {
    let mut s = String::from(rng.pick(SENTENCES));
    if rng.chance(55) {
        s.push(' ');
        s.push_str(rng.pick(INLINE));
        s.push_str(if rng.chance(50) { "." } else { "," });
    }
    if rng.chance(30) {
        s.push(' ');
        s.push_str(rng.pick(SENTENCES));
    }
    if rng.chance(12) {
        s.push_str(" ^block-");
        s.push_str(&rng.below(100_000).to_string());
    }
    s
}

fn frontmatter(rng: &mut Rng) -> String {
    let mut s = String::from("---\n");
    s.push_str("# a comment the editor must not eat\n");
    s.push_str(&format!("title: Corpus note {}\n", rng.below(10_000)));
    s.push_str("tags:\n  - corpus\n  - round-trip\n");
    if rng.chance(50) {
        s.push_str("draft: true\nrating: 4.5\nwhen: 2026-12-13\n");
    }
    if rng.chance(40) {
        s.push_str("nested:\n  key: \"quoted: value\"\n  empty:\n");
    }
    s.push_str("---\n");
    s
}

fn blocks(rng: &mut Rng) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // A heading: ATX usually, setext sometimes.
    if rng.chance(15) {
        out.push(format!(
            "{}\n{}",
            rng.pick(SENTENCES),
            if rng.chance(50) { "===" } else { "---" }
        ));
    } else {
        let level = 1 + rng.below(4);
        out.push(format!("{} {}", "#".repeat(level), rng.pick(SENTENCES)));
    }
    // One guaranteed plain paragraph (the edit test edits it).
    out.push(paragraph(rng));
    for _ in 0..2 + rng.below(4) {
        match rng.below(12) {
            0 => out.push(format!(
                "> [!{}] {}\n> {}\n> {}",
                rng.pick(&["note", "warning", "tip", "example", "quote"]),
                rng.pick(SENTENCES),
                paragraph(rng),
                paragraph(rng)
            )),
            1 => out.push(format!(
                "> [!{}]-\n> {}",
                rng.pick(&["note", "warning", "toggle"]),
                paragraph(rng)
            )),
            2 => out.push(format!(
                "> [!columns]\n> > [!column]\n> > {}\n>\n> > [!column]\n> > {}",
                paragraph(rng),
                paragraph(rng)
            )),
            3 => {
                let a = rng.pick(&[":---", "---:", ":---:"]);
                out.push(format!(
                    "| Name | Count | Note |\n| --- | {} | --- |\n| alpha \\| pipe | {} | {} |\n| beta | {} | {} |",
                    a,
                    rng.below(100),
                    paragraph(rng),
                    rng.below(100),
                    paragraph(rng)
                ));
            }
            4 => out.push(format!(
                "```{}\nfn main_{}() {{\n\tlet x = {};\n\t{}\n}}\n```",
                rng.pick(&["rust", ""]),
                rng.below(10_000),
                rng.below(100),
                paragraph(rng)
            )),
            5 => out.push(format!("$$\nx^2 + y^2 = z^2 + {}\n$$", rng.below(10))),
            6 => out.push(format!(
                "- [ ] first task {}\n- [x] done task\n  - nested item\n- plain item {}",
                paragraph(rng),
                paragraph(rng)
            )),
            7 => out.push(format!(
                "1. numbered one {}\n2. numbered two\n\n> quoted text: {}",
                paragraph(rng),
                paragraph(rng)
            )),
            8 => out.push(format!(
                "<div class=\"corpus\">\n\n{}\n\n</div>\n\n<!-- a comment --> tail text",
                paragraph(rng)
            )),
            9 => out.push(format!(
                "{}[^a]\n\n[^a]: the footnote text {}",
                paragraph(rng),
                paragraph(rng)
            )),
            10 => out.push(rng.pick(&["---", "***", "___"]).to_string()),
            _ => out.push(paragraph(rng)),
        }
    }
    out
}

/// Note `i` of the corpus (0-based). Deterministic in `i` alone.
fn note_bytes(i: usize) -> Vec<u8> {
    if i == 0 {
        return Vec::new(); // the empty file
    }
    if i == 1 {
        return b"---\ntitle: Only frontmatter\ntags: [corpus]\n---\n".to_vec();
    }
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let mut text = String::new();
    if i.is_multiple_of(3) {
        text.push_str(&frontmatter(&mut rng));
    }
    if i == 3 {
        // The very long line: one paragraph of 30,000 characters.
        let unit = "Long line corpus text with 中文 and an emoji 🙂. ";
        let mut long = String::with_capacity(30_000);
        while long.len() < 30_000 {
            long.push_str(unit);
        }
        text.push_str(&long);
        text.push_str("\n\n");
        text.push_str(&paragraph(&mut rng));
    } else {
        for (n, b) in blocks(&mut rng).iter().enumerate() {
            if n > 0 {
                text.push('\n');
            }
            text.push_str(b);
            text.push('\n');
        }
    }
    // Trailing spaces on a few lines, tabs before a code-ish line.
    if i.is_multiple_of(5) {
        text = text
            .lines()
            .enumerate()
            .map(|(n, l)| {
                if n % 4 == 1 {
                    format!("{l}   ")
                } else if n % 7 == 3 {
                    format!("\t{l}")
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    // Strip the final newline before CRLF conversion, so a CRLF note with no
    // trailing newline ends cleanly (never with a lone \r).
    if i.is_multiple_of(4) {
        while text.ends_with('\n') {
            text.pop();
        }
    }
    if i.is_multiple_of(7) {
        text = text.replace('\n', "\r\n");
    }
    let mut bytes = text.into_bytes();
    if i.is_multiple_of(97) {
        // A UTF-8 BOM (i = 0 is empty, so the first BOM note is i = 97… plus this slot).
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.append(&mut bytes);
        return bom;
    }
    bytes
}

fn bad_bytes(i: usize) -> Vec<u8> {
    match i % 3 {
        0 => {
            // UTF-16LE with BOM.
            let mut v = vec![0xFF, 0xFE];
            for u in format!("# Bad {i}\n\nNot text.\n").encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        1 => b"text with \xe9 latin-1 bytes \xfc\xf1\xe9\n".to_vec(),
        _ => vec![0x61, 0x80, 0xFF, 0x0A, 0xFE],
    }
}

/// One temporary library holding the whole corpus.
struct Corpus {
    dir: PathBuf,
    /// (relative path, original bytes); the last `BAD` files are non-UTF-8.
    files: Vec<(String, Vec<u8>)>,
}

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn build_corpus() -> Corpus {
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("delu-corpus-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("corpus dir");
    let mut files: Vec<(String, Vec<u8>)> = Vec::with_capacity(main_count());
    for i in 0..NOTES {
        let name = if i % 101 == 0 && i > 0 {
            format!("笔记{i}.md")
        } else if i % 10 == 9 {
            format!("sub/note-{i:04}.md")
        } else {
            format!("note-{i:04}.md")
        };
        let bytes = note_bytes(i);
        let path = dir.join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("corpus subdir");
        }
        std::fs::write(&path, &bytes).expect("write corpus note");
        files.push((name, bytes));
    }
    for i in 0..BAD {
        let name = format!("bad-{i}.md");
        let bytes = bad_bytes(i);
        std::fs::write(dir.join(&name), &bytes).expect("write bad file");
        files.push((name, bytes));
    }
    Corpus { dir, files }
}

impl Drop for Corpus {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The corpus covers its advertised ground: every category present, the long
/// line long, the specials special.
#[test]
fn corpus_covers_every_advertised_feature() {
    let corpus = build_corpus();
    assert_eq!(corpus.files.len(), NOTES + BAD);
    let text: Vec<String> = corpus.files[..NOTES]
        .iter()
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .collect();
    let has = |needle: &str| text.iter().filter(|t| t.contains(needle)).count();
    let counts = [
        (
            "frontmatter",
            text.iter().filter(|t| t.starts_with("---")).count(),
        ),
        (
            "callout",
            has("[!note]") + has("[!warning]") + has("[!tip]"),
        ),
        (
            "toggle",
            has("[!note]-") + has("[!warning]-") + has("[!toggle]-"),
        ),
        ("columns", has("[!columns]")),
        ("table", has("| ---")),
        ("code fence", has("```")),
        ("math block", has("$$")),
        ("inline math", has("$x^2")),
        ("wikilink", has("[[Some")),
        ("embed", has("![[")),
        ("block id", has(" ^block-")),
        ("footnote", has("[^a]")),
        ("html block", has("<div")),
        ("crlf", text.iter().filter(|t| t.contains("\r\n")).count()),
        (
            "tabs",
            text.iter()
                .filter(|t| t.contains("\tfn") || t.contains("\n\t"))
                .count(),
        ),
        (
            "trailing spaces",
            text.iter()
                .filter(|t| t.lines().any(|l| l.ends_with("   ")))
                .count(),
        ),
        ("cjk", text.iter().filter(|t| t.contains('中')).count()),
        ("emoji", text.iter().filter(|t| t.contains('🙂')).count()),
        (
            "long line",
            text.iter()
                .filter(|t| t.lines().any(|l| l.len() > 10_000))
                .count(),
        ),
        ("empty file", text.iter().filter(|t| t.is_empty()).count()),
        (
            "bom",
            corpus.files[..NOTES]
                .iter()
                .filter(|(_, b)| b.starts_with(&[0xEF, 0xBB, 0xBF]))
                .count(),
        ),
        (
            "no trailing newline",
            corpus.files[..NOTES]
                .iter()
                .filter(|(_, b)| !b.is_empty() && !b.ends_with(b"\n"))
                .count(),
        ),
    ];
    for (name, n) in &counts {
        assert!(*n > 0, "corpus has no note with {name}");
    }
    eprintln!("corpus coverage: {counts:?}");
}

/// Where `before` and `after` differ: (common prefix, common suffix).
fn diff_span(before: &[u8], after: &[u8]) -> (usize, usize) {
    let p = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let s = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take(before.len().min(after.len()) - p)
        .take_while(|(a, b)| a == b)
        .count();
    (p, s)
}

/// The first top-level plain paragraph with text and nothing inline but plain runs.
fn paragraph_of(doc: &Document) -> Option<usize> {
    doc.blocks.iter().position(|b| {
        matches!(b.kind, BlockKind::Text)
            && b.children.is_empty()
            && !b.text.is_empty()
            && b.text
                .runs
                .iter()
                .all(|r| r.marks.inline.is_none() && r.marks.link.is_none() && !r.marks.code)
    })
}

#[test]
#[ignore = "F62 corpus runs in CI's roundtrip-corpus step: cargo test -p delu-doc --test corpus_roundtrip -- --ignored"]
fn corpus_1000_notes_open_save_byte_identical() {
    let started = Instant::now();
    let corpus = build_corpus();
    let mut store = Store::open_at(corpus.dir.clone()).expect("open corpus");
    let by_path: std::collections::HashMap<PathBuf, String> = store
        .list()
        .iter()
        .filter_map(|e| store.file_path(&e.id).map(|p| (p, e.id.clone())))
        .collect();
    let mut fails: Vec<String> = Vec::new();
    let mut checked = 0usize;
    for (rel, bytes) in &corpus.files[..NOTES] {
        let path = corpus.dir.join(rel);
        let Some(id) = by_path.get(&path) else {
            fails.push(format!("{rel}: not listed by the store"));
            continue;
        };
        let id = id.clone();
        let doc = match store.load_for_edit(&id, false) {
            Ok(d) => d,
            Err(e) => {
                fails.push(format!("{rel}: load: {e}"));
                continue;
            }
        };
        if let Err(e) = store.save(&id, &doc) {
            fails.push(format!("{rel}: save: {e}"));
            continue;
        }
        checked += 1;
        let after = std::fs::read(&path).expect("read back");
        if after != *bytes {
            let (p, s) = diff_span(bytes, &after);
            fails.push(format!(
                "{rel}: changed at byte {p}: was {:?}, now {:?}",
                String::from_utf8_lossy(&bytes[p..bytes.len() - s]),
                String::from_utf8_lossy(&after[p..after.len() - s])
            ));
        }
    }
    // The non-UTF-8 files: refused, unlisted, and byte-untouched.
    let refused: Vec<&str> = store.not_utf8().iter().map(|f| f.rel.as_str()).collect();
    for (rel, bytes) in &corpus.files[NOTES..] {
        if !refused.contains(&rel.as_str()) {
            fails.push(format!(
                "{rel}: non-UTF-8 file not refused (refused: {refused:?})"
            ));
        }
        let after = std::fs::read(corpus.dir.join(rel)).expect("read bad back");
        if after != *bytes {
            fails.push(format!("{rel}: non-UTF-8 file was changed"));
        }
    }
    eprintln!(
        "corpus no-edit round trip: {checked} notes + {BAD} refused in {:?}",
        started.elapsed()
    );
    assert_eq!(checked, NOTES, "every UTF-8 note must open and save");
    assert!(
        fails.is_empty(),
        "{} failures:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

#[test]
#[ignore = "F62 corpus runs in CI's roundtrip-corpus step: cargo test -p delu-doc --test corpus_roundtrip -- --ignored"]
fn corpus_1000_notes_one_edit_touches_one_block() {
    let started = Instant::now();
    let corpus = build_corpus();
    let mut store = Store::open_at(corpus.dir.clone()).expect("open corpus");
    let by_path: std::collections::HashMap<PathBuf, String> = store
        .list()
        .iter()
        .filter_map(|e| store.file_path(&e.id).map(|p| (p, e.id.clone())))
        .collect();
    let mut fails: Vec<String> = Vec::new();
    let mut edited = 0usize;
    for (rel, bytes) in &corpus.files[..NOTES] {
        let path = corpus.dir.join(rel);
        let Some(id) = by_path.get(&path).cloned() else {
            continue;
        };
        let doc = match store.load_for_edit(&id, false) {
            Ok(d) => d,
            Err(e) => {
                fails.push(format!("{rel}: load: {e}"));
                continue;
            }
        };
        let Some(at) = paragraph_of(&doc) else {
            continue;
        };
        let (block, end) = (doc.blocks[at].id, doc.blocks[at].text.len());
        let mut core = Core::new(doc);
        core.sel = Selection::caret(Pos::new(block, end));
        core.insert_text(TYPED);
        if let Err(e) = store.save(&id, &core.doc) {
            fails.push(format!("{rel}: save: {e}"));
            continue;
        }
        edited += 1;
        let after = std::fs::read(&path).expect("read back");
        let text = String::from_utf8_lossy(bytes);
        if !String::from_utf8_lossy(&after).contains(TYPED) {
            fails.push(format!("{rel}: typed text not in file"));
            continue;
        }
        let (p, s) = diff_span(bytes, &after);
        let changed = &bytes[p..bytes.len() - s];
        let written = &after[p..after.len() - s];
        // The change must sit inside one block of the original: every other
        // byte, gaps included, is as it was. A BOM shifts lossy-string byte
        // offsets identically in both, so ranges stay comparable.
        let md = delu_md::parse(&text);
        let inside = md
            .blocks()
            .iter()
            .any(|b| b.range.start <= p && p + changed.len() <= b.range.end);
        if !inside || written.len() > changed.len() + TYPED.len() + 8 {
            fails.push(format!(
                "{rel}: edit spread: {:?} became {:?}",
                String::from_utf8_lossy(changed),
                String::from_utf8_lossy(written)
            ));
        }
    }
    eprintln!(
        "corpus one-edit round trip: {edited} notes edited in {:?}",
        started.elapsed()
    );
    assert!(
        edited >= 900,
        "only {edited} of {NOTES} notes had a plain paragraph to edit"
    );
    assert!(
        fails.is_empty(),
        "{} failures:\n{}",
        fails.len(),
        fails.join("\n")
    );
}
// ---- the committed 50-file subset: runs in every local `cargo test` ----

const FIXTURES50: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/corpus50");
const FIXTURE_NOTES: usize = 48;
const FIXTURE_BAD: usize = 2;

fn fixture50_files() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(FIXTURES50)
        .expect("corpus50 fixtures dir")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).expect("read fixture"),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn corpus50_fixture_notes_byte_identical() {
    let files = fixture50_files();
    assert_eq!(
        files.len(),
        FIXTURE_NOTES + FIXTURE_BAD,
        "the committed corpus50 subset"
    );
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("delu-corpus50-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("corpus50 dir");
    for (name, bytes) in &files {
        std::fs::write(dir.join(name), bytes).expect("write fixture");
    }
    let mut fails: Vec<String> = Vec::new();
    {
        let mut store = Store::open_at(dir.clone()).expect("open corpus50");
        let by_path: std::collections::HashMap<PathBuf, String> = store
            .list()
            .iter()
            .filter_map(|e| store.file_path(&e.id).map(|p| (p, e.id.clone())))
            .collect();
        let refused: Vec<String> = store.not_utf8().iter().map(|f| f.rel.clone()).collect();
        for (name, _bytes) in &files {
            let path = dir.join(name);
            if name.starts_with("bad-") {
                if !refused.iter().any(|r| r == name) {
                    fails.push(format!("{name}: not refused as non-UTF-8"));
                }
                continue;
            }
            let Some(id) = by_path.get(&path).cloned() else {
                fails.push(format!("{name}: not listed by the store"));
                continue;
            };
            match store.load_for_edit(&id, false) {
                Ok(doc) => {
                    if let Err(e) = store.save(&id, &doc) {
                        fails.push(format!("{name}: save: {e}"));
                    }
                }
                Err(e) => fails.push(format!("{name}: load: {e}")),
            }
        }
    }
    for (name, bytes) in &files {
        let after = std::fs::read(dir.join(name)).expect("read fixture back");
        if after != *bytes {
            fails.push(format!("{name}: bytes changed on a no-edit save"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        fails.is_empty(),
        "{} failures:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

/// The committed subset is the generator's first notes. With
/// `DELU_WRITE_CORPUS50=1` this test (run explicitly with `--ignored`)
/// rewrites the fixture files; otherwise it asserts they still match, so a
/// generator change without regeneration fails the CI corpus step.
#[test]
#[ignore = "corpus50 regeneration check; CI roundtrip-corpus step runs the assert"]
fn corpus50_fixtures_match_the_generator() {
    let mut generated: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..FIXTURE_NOTES {
        generated.push((format!("note-{i:04}.md"), note_bytes(i)));
    }
    for i in 0..FIXTURE_BAD {
        generated.push((format!("bad-{i}.md"), bad_bytes(i)));
    }
    if std::env::var_os("DELU_WRITE_CORPUS50").is_some() {
        std::fs::create_dir_all(FIXTURES50).expect("create corpus50 dir");
        for (name, bytes) in &generated {
            std::fs::write(PathBuf::from(FIXTURES50).join(name), bytes).expect("write fixture");
        }
        return;
    }
    let committed: std::collections::HashMap<String, Vec<u8>> =
        fixture50_files().into_iter().collect();
    assert_eq!(committed.len(), generated.len(), "corpus50 file count");
    for (name, bytes) in &generated {
        assert_eq!(
            committed.get(name),
            Some(bytes),
            "{name}: committed fixture differs from the generator; regenerate with DELU_WRITE_CORPUS50=1"
        );
    }
}
