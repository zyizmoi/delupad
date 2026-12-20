//! "Saving is a splice" (docs/spec/BRIEF.md 4.1): saving a Markdown note leaves every
//! byte the user did not touch as it was. Each fixture of `crates/delu-md/tests/fixtures`
//! is opened in place through `Store`, then (a) saved with no edit and (b) saved after
//! one paragraph was typed into through the editing `Core`.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../delu-md/tests/fixtures");
const TYPED: &str = " EDITED";

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(FIXTURES)
        .expect("fixtures dir")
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

/// A library holding only `name` with `bytes`; the page's id and file.
fn open(tag: &str, name: &str, bytes: &[u8]) -> (Store, String, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fdl-splice-{tag}-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join(name), bytes).expect("write fixture");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let id = s
        .list()
        .into_iter()
        .find(|e| {
            s.file_path(&e.id)
                .is_some_and(|p| p.file_name().is_some_and(|n| n == name))
        })
        .unwrap_or_else(|| panic!("{name} is not listed"))
        .id;
    let file = s.file_path(&id).expect("file path");
    (s, id, file, dir)
}

/// One fixture of a [`Shelf`]: its name and bytes, and the page's id and file in the library.
struct Case {
    name: String,
    bytes: Vec<u8>,
    id: String,
    file: PathBuf,
}

/// A library holding every fixture, opened once (one library per test, as in the preserve
/// matrix, not one per fixture). A case that changes its file needs a shelf of its own:
/// the next pass over the fixtures must start from the original bytes.
struct Shelf {
    store: Store,
    dir: PathBuf,
    cases: Vec<Case>,
}

impl Shelf {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fdl-splice-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let fixtures = fixtures();
        for (name, bytes) in &fixtures {
            std::fs::write(dir.join(name), bytes).expect("write fixture");
        }
        let mut store = Store::open_at(dir.clone()).expect("open");
        let listed = store.list();
        let cases = fixtures
            .into_iter()
            .map(|(name, bytes)| {
                let id = listed
                    .iter()
                    .find(|e| {
                        store
                            .file_path(&e.id)
                            .is_some_and(|p| p.file_name().is_some_and(|n| n == name.as_str()))
                    })
                    .unwrap_or_else(|| panic!("{name} is not listed"))
                    .id
                    .clone();
                let file = store.file_path(&id).expect("file path");
                Case {
                    name,
                    bytes,
                    id,
                    file,
                }
            })
            .collect();
        Self { store, dir, cases }
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The first top-level plain paragraph that has text and nothing inline but plain runs.
fn paragraph_of(doc: &Document, last: bool) -> Option<usize> {
    let plain = |b: &delu_doc::model::Block| {
        matches!(b.kind, BlockKind::Text)
            && b.children.is_empty()
            && !b.text.is_empty()
            && b.text
                .runs
                .iter()
                .all(|r| r.marks.inline.is_none() && r.marks.link.is_none() && !r.marks.code)
    };
    if last {
        doc.blocks.iter().rposition(plain)
    } else {
        doc.blocks.iter().position(plain)
    }
}

/// Where `before` and `after` differ: (common prefix, common suffix), the suffix not overlapping the prefix.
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

fn no_edit_save(s: &mut Store, case: &Case) -> Result<(), String> {
    let Case {
        name,
        bytes,
        id,
        file,
    } = case;
    let doc = s
        .load_for_edit(id, false)
        .map_err(|e| format!("load: {e}"))?;
    s.save(id, &doc).map_err(|e| format!("save: {e}"))?;
    let after = std::fs::read(file).map_err(|e| e.to_string())?;
    if after == *bytes {
        return Ok(());
    }
    let (p, sfx) = diff_span(bytes, &after);
    Err(format!(
        "{name}: changed at byte {p} (suffix {sfx} equal); was {:?}, now {:?}",
        String::from_utf8_lossy(&bytes[p..bytes.len() - sfx]),
        String::from_utf8_lossy(&after[p..after.len() - sfx])
    ))
}

fn one_edit(s: &mut Store, case: &Case, last: bool) -> Result<bool, String> {
    let Case {
        name,
        bytes,
        id,
        file,
    } = case;
    let doc = s
        .load_for_edit(id, false)
        .map_err(|e| format!("load: {e}"))?;
    let Some(at) = paragraph_of(&doc, last) else {
        return Ok(false);
    };
    let (block, end) = (doc.blocks[at].id, doc.blocks[at].text.len());
    let mut core = Core::new(doc);
    core.sel = Selection::caret(Pos::new(block, end));
    core.insert_text(TYPED);
    s.save(id, &core.doc).map_err(|e| format!("save: {e}"))?;
    let after = std::fs::read(file).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(bytes);
    let (p, sfx) = diff_span(bytes, &after);
    let changed = &bytes[p..bytes.len() - sfx];
    let written = &after[p..after.len() - sfx];
    if !String::from_utf8_lossy(&after).contains(TYPED) {
        return Err(format!("{name}: the typed text is not in the file"));
    }
    // The change must sit inside one block of the original: every other byte, gaps included, is as it was.
    let md = delu_md::parse(&text);
    let inside = md
        .blocks()
        .iter()
        .any(|b| b.range.start <= p && p + changed.len() <= b.range.end);
    if !inside || written.len() > changed.len() + TYPED.len() + 8 {
        return Err(format!(
            "{name}: edit spread: {:?} became {:?}",
            String::from_utf8_lossy(changed),
            String::from_utf8_lossy(written)
        ));
    }
    Ok(true)
}

fn run(f: fn(&mut Store, &Case) -> Result<(), String>) {
    let mut shelf = Shelf::new("noedit");
    let fails: Vec<String> = shelf
        .cases
        .iter()
        .filter_map(|c| f(&mut shelf.store, c).err())
        .collect();
    assert!(
        fails.is_empty(),
        "{} failures:\n{}",
        fails.len(),
        fails.join("\n")
    );
}

#[test]
fn there_are_21_fixtures() {
    assert!(Path::new(FIXTURES).is_dir());
    assert_eq!(fixtures().len(), 21);
}

#[test]
fn a_save_with_no_edit_is_byte_identical() {
    run(no_edit_save)
}

#[test]
fn an_edit_to_one_paragraph_leaves_the_rest_byte_identical() {
    let mut edited = 0;
    for last in [false, true] {
        // A shelf per pass: the first pass leaves the typed text in the files.
        let mut shelf = Shelf::new(if last { "edit-last" } else { "edit-first" });
        let fails: Vec<String> = shelf
            .cases
            .iter()
            .filter_map(|c| match one_edit(&mut shelf.store, c, last) {
                Ok(e) => {
                    edited += usize::from(e);
                    None
                }
                Err(e) => Some(e),
            })
            .collect();
        assert!(
            fails.is_empty(),
            "{} failures:\n{}",
            fails.len(),
            fails.join("\n")
        );
    }
    assert!(
        edited >= 24,
        "only {edited} fixtures had a paragraph to edit"
    );
}

/// QA 56 P2: a line typed and marked italic then underlined (the toolbar and ⌘U) is stored as
/// text, not as an inline equation, and closing and reopening it reads it back as the same plain
/// line; saving again does not touch the file.
#[test]
fn a_marked_line_saves_and_reopens_as_plain_text() {
    let (mut s, id, file, dir) = open("marks", "Second.md", b"");
    let doc = s.load_for_edit(&id, false).expect("load");
    let mut c = Core::new(doc);
    let b = c.units()[1].id;
    c.sel = Selection::caret(Pos::new(b, 0));
    for ch in "Second line, with a link-free sentence.".chars() {
        c.insert_text(&ch.to_string());
    }
    let len = c.text_of(b).expect("text").len();
    c.sel = Selection {
        anchor: Pos::new(b, 0),
        head: Pos::new(b, len),
    };
    c.toggle_mark(|m| m.italic, |m, v| m.italic = v);
    c.toggle_mark(|m| m.underline, |m, v| m.underline = v);
    s.save(&id, &c.doc).expect("save");
    let first = std::fs::read(&file).expect("read");
    let first = String::from_utf8(first).expect("utf8");
    assert!(
        first.contains("<u>Second line, with a link-free sentence.</u>"),
        "{first:?}"
    );
    assert!(!first.contains('$'), "not an equation: {first:?}");

    // Leave and reopen the note: the line is the writer's text, with no equation object.
    let back = s.load(&id).expect("reopen");
    assert_eq!(back.blocks.len(), 1);
    assert_eq!(
        back.blocks[0].text.text,
        "Second line, with a link-free sentence."
    );
    assert!(
        back.blocks[0]
            .text
            .runs
            .iter()
            .all(|r| r.marks.inline.is_none()),
        "no inline object"
    );
    assert!(
        back.blocks[0].text.runs.iter().all(|r| r.marks.italic),
        "italics survive"
    );
    assert!(
        back.blocks[0].text.runs.iter().all(|r| r.marks.underline),
        "the underline survives"
    );

    // The untouched file is byte-identical after the reopen's save.
    s.save(&id, &back).expect("save again");
    let second = std::fs::read(&file).expect("read again");
    assert_eq!(String::from_utf8(second).expect("utf8"), first);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}
