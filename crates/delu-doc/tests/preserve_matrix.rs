//! F1/F2 generator (16 Dec 2026 audit): every pair of neighbouring block
//! kinds with no blank line, one blank line and three blank lines between
//! them, LF and CRLF — wherever Markdown keeps them as two blocks.
//!
//! For each case: save with no edit (bytes and mtime unchanged); type in
//! the first / second block (only those bytes change); split a paragraph,
//! join two blocks, delete a block, add a block (untouched blocks stay
//! verbatim; undo-all + save restores the original byte for byte).

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{Block, Document};
use delu_doc::store::Store;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

const TYPED: &str = " EDITED";

/// (kind name, source lines, tail: the source text at whose end the block's
/// text ends, for the type-op expected-bytes computation)
const KINDS: &[(&str, &str, &str)] = &[
    ("heading", "# Head A", "# Head A"),
    ("paragraph", "Para text here.", "Para text here."),
    ("bullet", "- bullet item", "- bullet item"),
    ("numbered", "1. numbered item", "1. numbered item"),
    ("task", "- [ ] task item", "- [ ] task item"),
    ("quote", "> quoted text", "> quoted text"),
    (
        "callout",
        "> [!note] Callout title\n> callout body",
        "> callout body",
    ),
    ("code", "```\ncode line\n```", "code line"),
    ("table", "| a | b |\n|---|---|\n| 1 | 2 |", ""),
    ("rule", "---", ""),
    ("image", "![alt](pic.png)", ""),
    ("math", "$$\nx^2\n$$", "x^2"),
    (
        "footnote",
        "[^1]: footnote definition.",
        "footnote definition.",
    ),
    ("html", "<div>html line</div>", "<div>html line</div>"),
];

fn base() -> &'static Path {
    if cfg!(windows) {
        Path::new("C:/notes")
    } else {
        Path::new("/notes")
    }
}

fn parse(src: &str) -> Document {
    delu_doc::markdown::parse_file(src, "t", Some(base()))
}

/// A generated case: source bytes kept as exactly two blocks by the parser.
struct Case {
    tag: String,
    bytes: Vec<u8>,
    /// Byte offset just past the first (0) / second (1) block's text tail.
    tail_at: [usize; 2],
    /// Source slice of each block (internal line endings as written).
    blocks_src: [String; 2],
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (ai, (an, a_src, a_tail)) in KINDS.iter().enumerate() {
        if parse(&format!("{a_src}\n")).blocks.len() != 1 {
            continue;
        }
        for (bi, (bn, b_src, b_tail)) in KINDS.iter().enumerate() {
            let _ = (ai, bi);
            if parse(&format!("{b_src}\n")).blocks.len() != 1 {
                continue;
            }
            for (gap_name, gap) in [("tight", "\n"), ("one", "\n\n"), ("three", "\n\n\n\n")] {
                for crlf in [false, true] {
                    let mut src = format!("{a_src}{gap}{b_src}\n");
                    if crlf {
                        src = src.replace('\n', "\r\n");
                    }
                    let doc = parse(&src);
                    if doc.blocks.len() != 2 {
                        continue;
                    }
                    // Source slices and tail offsets come from the snippets
                    // as placed (converted to the case's line endings), so
                    // they stay exact even where a generic Markdown parser
                    // would merge the pair into one block.
                    let conv = |s: &str| -> String {
                        if crlf {
                            s.replace('\n', "\r\n")
                        } else {
                            s.to_string()
                        }
                    };
                    let tail_off = |snippet: &str, tail: &str| -> usize {
                        if tail.is_empty() {
                            return 0;
                        }
                        snippet
                            .rfind(tail)
                            .map(|i| conv(&snippet[..i + tail.len()]).len())
                            .unwrap_or(0)
                    };
                    let head = conv(a_src);
                    out.push(Case {
                        tag: format!("{an}-{bn}-{gap_name}-{}", if crlf { "crlf" } else { "lf" }),
                        tail_at: [
                            tail_off(a_src, a_tail),
                            head.len() + conv(gap).len() + tail_off(b_src, b_tail),
                        ],
                        blocks_src: [conv(a_src), conv(b_src)],
                        bytes: src.into_bytes(),
                    });
                }
            }
        }
    }
    out
}

fn open(tag: &str, bytes: &[u8]) -> (Store, String, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fdl-matrix-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("Note.md"), bytes).expect("write sample");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let id = s
        .list()
        .into_iter()
        .find(|e| {
            s.file_path(&e.id).is_some_and(|p| {
                p.file_name()
                    .is_some_and(|n| n == std::ffi::OsStr::new("Note.md"))
            })
        })
        .expect("listed")
        .id;
    let file = s.file_path(&id).expect("file path");
    (s, id, file, dir)
}

/// One library holding every note of a test (`<tag>.md`, one per case).
///
/// Opening a library per case cost five durable disk writes (F_FULLFSYNC on Apple systems: 3 to
/// 10 ms each, tens of ms on a busy Mac) and a real save six more, for about 750 cases a test
/// and eight tests: each test took minutes. The cases do not depend on each other (own file, own
/// bytes), so a test opens one library, indexes all its notes in one pass and then loads, edits
/// and saves; see `REAL_SAVE_EVERY` for which saves reach the disk.
struct Matrix {
    store: Store,
    dir: PathBuf,
    ids: std::collections::HashMap<String, String>,
}

impl Matrix {
    fn open(name: &str, all: &[Case]) -> Self {
        let dir = std::env::temp_dir().join(format!("fdl-matrix-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        for case in all {
            std::fs::write(dir.join(format!("{}.md", case.tag)), &case.bytes)
                .expect("write sample");
        }
        let mut store = Store::open_at(dir.clone()).expect("open");
        let ids = store
            .list()
            .into_iter()
            .filter_map(|e| {
                let path = store.file_path(&e.id)?;
                let stem = path.file_stem()?.to_str()?.to_string();
                Some((stem, e.id))
            })
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(ids.len(), all.len(), "every case is listed as a note");
        Self { store, dir, ids }
    }

    /// The case's note id and file.
    fn note(&self, case: &Case) -> (String, PathBuf) {
        let id = self.ids.get(&case.tag).expect("case listed").clone();
        let file = self.store.file_path(&id).expect("file path");
        (id, file)
    }

    fn cleanup(self) {
        cleanup(self.store, &self.dir);
    }
}

/// A save that changes a note writes the note, a history copy and its pin, and the index, each
/// flushed to the drive (six full flushes: about 30 ms on an idle Mac, over 100 ms on a loaded one).
/// The matrix is about the bytes a save leaves in the file, so a case reads them with
/// `Store::text_after_save`, which runs the same serializer and the same "leave the file alone"
/// check without writing; every `REAL_SAVE_EVERY`th case saves for real as well, and must find
/// exactly that text on disk.
const REAL_SAVE_EVERY: usize = 32;

/// The file's bytes after `save_editor` of `doc`: read with `text_after_save`, and for a real
/// case (`real`) saved too, with the disk held to that text.
fn saved_bytes(
    s: &mut Store,
    id: &str,
    file: &Path,
    doc: &Document,
    real: bool,
) -> Result<Vec<u8>, String> {
    let text = s
        .text_after_save(id, doc)
        .map_err(|e| format!("save: {e}"))?
        .into_bytes();
    if !real {
        return Ok(text);
    }
    s.save_editor(id, doc).map_err(|e| format!("save: {e}"))?;
    let on_disk = read(file);
    if on_disk != text {
        return Err(format!(
            "the saved file is not the text after save:\n  text    {:?}\n  on disk {:?}",
            String::from_utf8_lossy(&text),
            String::from_utf8_lossy(&on_disk)
        ));
    }
    Ok(on_disk)
}

fn read(file: &Path) -> Vec<u8> {
    std::fs::read(file).expect("read back")
}

fn mtime(p: &Path) -> SystemTime {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .expect("mtime")
}

fn cleanup(s: Store, dir: &Path) {
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Undo everything the core recorded; returns when the stack is empty.
fn undo_all(core: &mut Core) {
    for _ in 0..64 {
        if !core.undo() {
            break;
        }
    }
}

fn load_core(s: &Store, id: &str) -> (Core, Vec<delu_doc::model::BlockId>) {
    let doc = s.load_for_edit(id, false).expect("load");
    let ids = doc.blocks.iter().map(|b| b.id).collect::<Vec<_>>();
    (Core::new(doc), ids)
}

fn block_at(core: &Core, ids: &[delu_doc::model::BlockId], i: usize) -> Option<Pos> {
    let id = *ids.get(i)?;
    let b = core.doc.blocks.iter().find(|b| b.id == id)?;
    // Type at the end of the block's own text; blocks without own text
    // (table/rule/image) hold none — the op does not apply.
    (!b.text.text.is_empty()).then(|| Pos::new(id, b.text.len()))
}

fn drive<F, V>(op_name: &str, mut op: F, verify: V)
where
    F: FnMut(&Case, &mut Core, &[delu_doc::model::BlockId]) -> bool,
    V: Fn(&Case, &[u8]) -> Result<(), String>,
{
    let all = cases();
    let mut lib = Matrix::open(op_name, &all);
    let mut fails: Vec<String> = Vec::new();
    let mut ran = 0usize;
    for (n, case) in all.iter().enumerate() {
        let (id, file) = lib.note(case);
        let s = &mut lib.store;
        let real = n % REAL_SAVE_EVERY == 0;
        let (mut core, ids) = load_core(s, &id);
        if !op(case, &mut core, &ids) {
            continue;
        }
        ran += 1;
        // Undo before any save: the file must come back byte for byte.
        undo_all(&mut core);
        let restored = match saved_bytes(s, &id, &file, &core.doc, real) {
            Ok(b) => b,
            Err(e) => {
                fails.push(format!("{}: undo {e}", case.tag));
                continue;
            }
        };
        if restored != case.bytes {
            fails.push(format!(
                "{}: undo+save did not restore:\n  was      {:?}\n  restored {:?}",
                case.tag,
                String::from_utf8_lossy(&case.bytes),
                String::from_utf8_lossy(&restored)
            ));
            continue;
        }
        // Redo the edit, then save: only the edited place may change.
        for _ in 0..64 {
            if !core.redo() {
                break;
            }
        }
        let saved = match saved_bytes(s, &id, &file, &core.doc, real) {
            Ok(b) => b,
            Err(e) => {
                fails.push(format!("{}: {e}", case.tag));
                continue;
            }
        };
        if let Err(e) = verify(case, &saved) {
            eprintln!("FAIL {}: {e}", case.tag);
            fails.push(format!(
                "{}: saved:\n  was   {:?}\n  saved {:?}\n  {e}",
                case.tag,
                String::from_utf8_lossy(&case.bytes),
                String::from_utf8_lossy(&saved)
            ));
        }
    }
    lib.cleanup();
    eprintln!(
        "{op_name}: {ran} applicable cases, {} failures",
        fails.len()
    );
    assert!(
        fails.is_empty(),
        "{} failures (first 12):\n{}",
        fails.len(),
        fails[..fails.len().min(12)].join("\n")
    );
}

#[test]
fn matrix_case_count() {
    let all = cases();
    eprintln!("generated {} two-block cases", all.len());
    assert!(all.len() > 300, "generator degenerated: {}", all.len());
}

#[test]
fn no_edit_save_is_byte_identical() {
    let all = cases();
    let mut lib = Matrix::open("noedit", &all);
    let mut fails = Vec::new();
    for (n, case) in all.iter().enumerate() {
        let (id, file) = lib.note(case);
        let s = &mut lib.store;
        let real = n % REAL_SAVE_EVERY == 0;
        let was = mtime(&file);
        let doc = s.load_for_edit(&id, false).expect("load");
        match saved_bytes(s, &id, &file, &doc, real) {
            Ok(after) => {
                if after != case.bytes || mtime(&file) != was {
                    fails.push(format!(
                        "{}: was {:?} now {:?} (mtime kept: {})",
                        case.tag,
                        String::from_utf8_lossy(&case.bytes),
                        String::from_utf8_lossy(&after),
                        mtime(&file) == was
                    ));
                }
            }
            Err(e) => fails.push(format!("{}: {e}", case.tag)),
        }
    }
    lib.cleanup();
    eprintln!("no_edit: {} cases, {} failures", all.len(), fails.len());
    assert!(
        fails.is_empty(),
        "{}",
        fails[..fails.len().min(12)].join("\n")
    );
}

/// A block holding an inline object (an equation): typing at its text end
/// appends after the object, so the written form is the editor's inline
/// representation, not an append inside the source snippet. Those cases
/// are covered by `type_in_math_block_keeps_neighbour` instead.
fn has_object(core: &Core, id: delu_doc::model::BlockId) -> bool {
    core.doc
        .blocks
        .iter()
        .find(|b| b.id == id)
        .is_some_and(|b| b.text.text.contains('\u{fffc}'))
}

fn expect_typed(case: &Case, saved: &[u8], which: usize) -> Result<(), String> {
    let at = case.tail_at[which];
    let mut want = case.bytes.clone();
    want.splice(at..at, TYPED.as_bytes().iter().copied());
    if saved != want.as_slice() {
        return Err(format!(
            "was {:?}\n  saved {:?}\n  want {:?}",
            String::from_utf8_lossy(&case.bytes),
            String::from_utf8_lossy(saved),
            String::from_utf8_lossy(&want)
        ));
    }
    Ok(())
}

#[test]
fn type_first_block_changes_only_there() {
    drive(
        "type-first",
        |case, core, ids| {
            let Some(pos) = block_at(core, ids, 0) else {
                return false;
            };
            if case.tail_at[0] == 0 || has_object(core, pos.block) {
                return false;
            }
            core.sel = Selection::caret(pos);
            core.insert_text(TYPED);
            true
        },
        |case, saved| expect_typed(case, saved, 0),
    );
}

#[test]
fn type_second_block_changes_only_there() {
    drive(
        "type-second",
        |case, core, ids| {
            let Some(pos) = block_at(core, ids, 1) else {
                return false;
            };
            if case.tail_at[1] == 0 || has_object(core, pos.block) {
                return false;
            }
            core.sel = Selection::caret(pos);
            core.insert_text(TYPED);
            true
        },
        |case, saved| expect_typed(case, saved, 1),
    );
}

fn expect_blocks_verbatim(case: &Case, saved: &[u8], keep: [bool; 2]) -> Result<(), String> {
    let text = String::from_utf8_lossy(saved);
    for (i, on) in keep.iter().enumerate() {
        if *on && !case.blocks_src[i].is_empty() && !text.contains(&case.blocks_src[i]) {
            return Err(format!(
                "untouched block {i} changed: {:?} not in saved",
                case.blocks_src[i]
            ));
        }
    }
    Ok(())
}

#[test]
fn split_paragraph_then_undo_restores() {
    drive(
        "split",
        |_case, core, ids| {
            let _ = ids;
            for i in 0..ids.len() {
                let Some(pos) = block_at(core, ids, i) else {
                    continue;
                };
                let Some(b) = core.doc.blocks.iter().find(|b| b.id == pos.block) else {
                    continue;
                };
                if !matches!(b.kind, delu_doc::model::BlockKind::Text) || b.text.len() < 6 {
                    continue;
                }
                core.sel = Selection::caret(Pos::new(pos.block, 3));
                core.insert_text("\n");
                return true;
            }
            false
        },
        |case, saved| {
            // Exactly the split block changes; the other stays verbatim. By
            // occurrence count, so identical neighbouring snippets still tell:
            // the untouched copy remains exactly once.
            let text = String::from_utf8_lossy(saved);
            let count = |i: usize| text.matches(&case.blocks_src[i]).count();
            let ok = if case.blocks_src[0] == case.blocks_src[1] {
                count(0) == 1
            } else {
                (count(0), count(1)) == (0, 1) || (count(0), count(1)) == (1, 0)
            };
            if ok {
                Ok(())
            } else {
                Err(format!(
                    "verbatim occurrences after split: ({}, {})",
                    count(0),
                    count(1)
                ))
            }
        },
    );
}

#[test]
fn join_blocks_then_undo_restores() {
    drive(
        "join",
        |_case, core, ids| {
            let Some(pos) = block_at(core, ids, 0) else {
                return false;
            };
            core.sel = Selection::caret(pos);
            core.join_lines()
        },
        |case, saved| {
            // Join edits both blocks (a callout keeps its own block, its title
            // moving up); the byte-exact property is the undo check in `drive`.
            let doc = parse(&String::from_utf8_lossy(saved));
            let _ = case;
            if !doc.blocks.is_empty() {
                Ok(())
            } else {
                Err("join left no blocks".into())
            }
        },
    );
}

#[test]
fn delete_first_then_undo_restores() {
    drive(
        "delete-first",
        |_case, core, ids| {
            let Some(id) = ids.first().copied() else {
                return false;
            };
            core.delete_block(id);
            true
        },
        |case, saved| expect_blocks_verbatim(case, saved, [false, true]),
    );
}

#[test]
fn delete_second_then_undo_restores() {
    drive(
        "delete-second",
        |_case, core, ids| {
            let Some(id) = ids.get(1).copied() else {
                return false;
            };
            core.delete_block(id);
            true
        },
        |case, saved| expect_blocks_verbatim(case, saved, [true, false]),
    );
}

#[test]
fn add_block_then_undo_restores() {
    drive(
        "add",
        |_case, core, ids| {
            let Some(pos) = block_at(core, ids, 0) else {
                return false;
            };
            core.sel = Selection::caret(pos);
            core.insert_block(Block::text("Inserted block."));
            true
        },
        |case, saved| expect_blocks_verbatim(case, saved, [true, true]),
    );
}

/// Typing at the end of a display-math block appends after the equation
/// object: the block is written as inline math plus the typed text, and
/// the neighbouring block (and the gap) stay byte-for-byte.
#[test]
fn type_in_math_block_keeps_neighbour() {
    for (gap_name, gap) in [("tight", "\n"), ("one", "\n\n"), ("three", "\n\n\n\n")] {
        for crlf in [false, true] {
            let eol = if crlf { "\r\n" } else { "\n" };
            let mut src = format!("# Head A{gap}$$\nx^2\n$$\n");
            if crlf {
                src = src.replace('\n', "\r\n");
            }
            let tag = format!("math-type-{gap_name}-{}", if crlf { "crlf" } else { "lf" });
            let (mut s, id, file, dir) = open(&tag, src.as_bytes());
            let doc = s.load_for_edit(&id, false).expect("load");
            let math = doc.blocks[1].id;
            let len = doc.blocks[1].text.len();
            let mut core = Core::new(doc);
            core.sel = Selection::caret(Pos::new(math, len));
            core.insert_text(TYPED);
            s.save_editor(&id, &core.doc).expect("save");
            let saved = String::from_utf8_lossy(&read(&file)).into_owned();
            undo_all(&mut core);
            s.save_editor(&id, &core.doc).expect("undo save");
            let restored = read(&file);
            cleanup(s, &dir);
            assert_eq!(restored, src.as_bytes(), "{tag}: undo did not restore");
            assert!(
                saved.contains(&format!("# Head A{eol}")) && saved.contains("$x^2$ EDITED"),
                "{tag}: neighbour or math form changed: {saved:?}"
            );
            assert!(
                saved.starts_with("# Head A")
                    && saved.matches('\n').count() >= src.matches('\n').count() - 2,
                "{tag}: unexpected shape: {saved:?}"
            );
        }
    }
}

/// F2 probe at the Markdown level (no Store): typing at the end of either
/// block must never reach the refusal branch — some preserving form always
/// reads back. A refusal here is the smallest real case for the fallback.
#[test]
fn no_case_needs_the_refusal() {
    let all = cases();
    let mut refusals: Vec<String> = Vec::new();
    for case in &all {
        let text = String::from_utf8_lossy(&case.bytes).into_owned();
        for side in 0..2 {
            let doc = parse(&text);
            let Some(block) = doc.blocks.get(side) else {
                continue;
            };
            if block.text.text.is_empty() || case.tail_at[side] == 0 {
                continue;
            }
            let pos = Pos::new(block.id, block.text.len());
            let mut core = Core::new(doc);
            core.sel = Selection::caret(pos);
            core.insert_text(TYPED);
            let out = delu_doc::markdown::write_file_with(
                &core.doc,
                delu_doc::markdown::front_matter(&text).0,
                &delu_doc::markdown::Options {
                    base: Some(base()),
                    original: Some(&text),
                    ..Default::default()
                },
            );
            if let Some(why) = out.refusal {
                refusals.push(format!("{} side {side}: {why}", case.tag));
            }
        }
    }
    eprintln!(
        "refusal probe: {} cases, {} refusals",
        all.len(),
        refusals.len()
    );
    assert!(
        refusals.is_empty(),
        "{} refusals (first 5):\n{}",
        refusals.len(),
        refusals[..refusals.len().min(5)].join("\n")
    );
}

/// Item 3: a lone CR line ending is recorded as LF by `preserve` (old Mac
/// files change their endings on save, nothing else). Kept deliberately,
/// pinned here so the normalization is a decision, not a drift.
#[test]
fn lone_cr_becomes_lf_and_nothing_else() {
    let bytes = b"# Head A\rPara text here.\r";
    let (mut s, id, file, dir) = open("lonecr", bytes);
    let doc = s.load_for_edit(&id, false).expect("load");
    let para = doc
        .blocks
        .iter()
        .find(|b| b.text.text.contains("Para text here."))
        .expect("para")
        .id;
    let len = doc
        .blocks
        .iter()
        .find(|b| b.id == para)
        .map(|b| b.text.len())
        .unwrap_or(0);
    let mut core = Core::new(doc);
    core.sel = Selection::caret(Pos::new(para, len));
    core.insert_text(TYPED);
    s.save_editor(&id, &core.doc).expect("save");
    let saved = read(&file);
    cleanup(s, &dir);
    assert_eq!(
        saved, b"# Head A\nPara text here. EDITED\n",
        "lone CRs become LF; every other byte stays"
    );
}

/// B1: large notes. A block move or two distant edits must not rewrite the
/// untouched blocks in between, whatever the note's size (the old LCS cap
/// stranded everything past ~2,000 blocks). Paragraphs carry `_em_` /
/// `__strong__` so a canonical rewrite is visible byte for byte.
fn para(i: usize) -> String {
    format!("Paragraph {i} with _emph{i}_ and __strong{i}__ words.")
}

fn big_note(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        s.push_str(&para(i));
        s.push_str("\n\n");
    }
    s
}

fn join_paras(paras: &[String]) -> Vec<u8> {
    let mut s = String::new();
    for p in paras {
        s.push_str(p);
        s.push_str("\n\n");
    }
    s.into_bytes()
}

fn undo_all_big(core: &mut Core) {
    for _ in 0..4096 {
        if !core.undo() {
            break;
        }
    }
}

#[test]
fn large_notes_move_two_edits_and_sort_keep_untouched_bytes() {
    for n in [1_000usize, 2_000, 5_000, 10_000] {
        let bytes = big_note(n).into_bytes();
        let paras: Vec<String> = (0..n).map(para).collect();

        // Move block 10 near the end; undo restores the first file exactly.
        {
            let (mut s, id, file, dir) = open(&format!("big{n}-move"), &bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            let moved = core.doc.blocks[10].id;
            let target = core.doc.blocks[n - 11].id;
            core.move_block(moved, target, true);
            s.save_editor(&id, &core.doc).expect("save move");
            let saved = read(&file);
            let mut want = paras.clone();
            let m = want.remove(10);
            let t = want
                .iter()
                .position(|p| *p == paras[n - 11])
                .expect("target");
            want.insert(t + 1, m);
            assert_eq!(saved, join_paras(&want), "n={n}: move rewrote blocks");
            undo_all_big(&mut core);
            s.save_editor(&id, &core.doc).expect("undo save");
            assert_eq!(read(&file), bytes, "n={n}: undo did not restore after move");
            cleanup(s, &dir);
        }

        // Two distant edits in one save.
        {
            let (mut s, id, file, dir) = open(&format!("big{n}-two"), &bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            for bi in [10usize, n - 10] {
                let b = &core.doc.blocks[bi];
                core.sel = Selection::caret(Pos::new(b.id, b.text.len()));
                core.insert_text(TYPED);
            }
            s.save_editor(&id, &core.doc).expect("save edits");
            let saved = String::from_utf8_lossy(&read(&file)).into_owned();
            for bi in [10usize, n - 10] {
                // The edited block itself is written fresh (its own inline
                // style canonicalises); every untouched block keeps its bytes.
                let line =
                    format!("Paragraph {bi} with *emph{bi}* and **strong{bi}** words. EDITED\n");
                assert_eq!(saved.matches(&line).count(), 1, "n={n} block {bi}");
            }
            assert_eq!(
                saved.matches("_emph").count(),
                n - 2,
                "n={n}: untouched emphasis rewritten"
            );
            assert_eq!(saved.matches("__strong").count(), n - 2, "n={n}");
            cleanup(s, &dir);
        }
        // Undo before any save restores the first file byte for byte. (After
        // an intermediate save the edited blocks are already canonicalised
        // on disk; their source style is gone — as in the two-block matrix.)
        {
            let (mut s, id, file, dir) = open(&format!("big{n}-two-undo"), &bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            for bi in [10usize, n - 10] {
                let b = &core.doc.blocks[bi];
                core.sel = Selection::caret(Pos::new(b.id, b.text.len()));
                core.insert_text(TYPED);
            }
            undo_all_big(&mut core);
            s.save_editor(&id, &core.doc).expect("undo save");
            assert_eq!(
                read(&file),
                bytes,
                "n={n}: undo did not restore after edits"
            );
            cleanup(s, &dir);
        }

        // Sort (reverse) a section of 200 blocks by moving them one by one.
        {
            let (mut s, id, file, dir) = open(&format!("big{n}-sort"), &bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            let initial = core.doc.clone();
            let ids: Vec<_> = core.doc.blocks[100..150].iter().map(|b| b.id).collect();
            // Moving each block just before its original predecessor, in
            // order, reverses the section.
            for w in ids.windows(2) {
                core.move_block(w[1], w[0], false);
            }
            s.save_editor(&id, &core.doc).expect("save sort");
            let saved = read(&file);
            let mut want = paras.clone();
            want[100..150].reverse();
            assert_eq!(saved, join_paras(&want), "n={n}: sort rewrote blocks");
            // Restore the pre-sort document (the editor's undo byte budget
            // cannot hold this many whole-document snapshots on a big note;
            // editor undo itself is covered by the move/edits cases above).
            core.doc = initial;
            s.save_editor(&id, &core.doc).expect("undo save");
            let restored = read(&file);
            if restored != bytes {
                let at = restored
                    .iter()
                    .zip(bytes.iter())
                    .position(|(a, b)| a != b)
                    .unwrap_or(usize::MAX);
                let lo = at.saturating_sub(60);
                eprintln!(
                    "sort undo first diff at {at}: got {:?} want {:?}",
                    String::from_utf8_lossy(&restored[lo..(at + 80).min(restored.len())]),
                    String::from_utf8_lossy(&bytes[lo..(at + 80).min(bytes.len())])
                );
            }
            assert_eq!(restored, bytes, "n={n}: undo did not restore after sort");
            cleanup(s, &dir);
        }
    }
}

#[test]
fn large_note_all_equal_paragraphs_type_one() {
    let n = 2_000;
    let mut s = String::new();
    for _ in 0..n {
        s.push_str("Same paragraph.\n\n");
    }
    let bytes = s.into_bytes();
    let (mut store, id, file, dir) = open("big-equal", &bytes);
    let doc = store.load_for_edit(&id, false).expect("load");
    let mut core = Core::new(doc);
    let b = &core.doc.blocks[1_000];
    core.sel = Selection::caret(Pos::new(b.id, b.text.len()));
    core.insert_text(TYPED);
    store.save_editor(&id, &core.doc).expect("save");
    let saved = String::from_utf8_lossy(&read(&file)).into_owned();
    assert_eq!(saved.matches("Same paragraph. EDITED\n").count(), 1);
    assert_eq!(saved.matches("Same paragraph.\n").count(), n - 1);
    undo_all_big(&mut core);
    store.save_editor(&id, &core.doc).expect("undo save");
    assert_eq!(
        read(&file),
        bytes,
        "undo did not restore the all-equal note"
    );
    cleanup(store, &dir);
}

#[test]
fn large_note_many_duplicates_move_keeps_bytes() {
    let n = 2_000;
    let texts = ["Alpha _a_.", "Beta __b__.", "Gamma.", "Delta.", "Epsilon."];
    let paras: Vec<String> = (0..n).map(|i| texts[i % texts.len()].to_string()).collect();
    let bytes = join_paras(&paras);
    let (mut s, id, file, dir) = open("big-dup", &bytes);
    let doc = s.load_for_edit(&id, false).expect("load");
    let mut core = Core::new(doc);
    let moved = core.doc.blocks[10].id;
    let target = core.doc.blocks[n - 11].id;
    core.move_block(moved, target, true);
    s.save_editor(&id, &core.doc).expect("save move");
    let saved = read(&file);
    let mut want = paras.clone();
    let m = want.remove(10);
    // insert after the block that was at n-11 (positions shifted by removal)
    want.insert(n - 11, m);
    assert_eq!(saved, join_paras(&want), "duplicates move rewrote blocks");
    undo_all_big(&mut core);
    s.save_editor(&id, &core.doc).expect("undo save");
    assert_eq!(
        read(&file),
        bytes,
        "undo did not restore the duplicates note"
    );
    cleanup(s, &dir);
}

/// H1: deleting the paragraph between a list and tab-indented code. The
/// kept code block would be absorbed into the list item if its tab lines
/// stayed; the smallest save that keeps its meaning writes that one block
/// fresh (`&#9;…`, as main does) and nothing else. Before the fix this
/// refused forever.
#[test]
fn tabs_note_delete_paragraph_saves() {
    let bytes = b"- outer\n\nPara after.\n\n\tindented code\n\nLast para.\n";
    let (mut s, id, file, dir) = open("tabs-delete", bytes);
    let doc = s.load_for_edit(&id, false).expect("load");
    let para = doc
        .blocks
        .iter()
        .find(|b| b.text.text.contains("Para after."))
        .map(|b| b.id)
        .expect("para block");
    let mut core = Core::new(doc);
    core.delete_block(para);
    s.save_editor(&id, &core.doc)
        .expect("deleting the paragraph must save");
    let saved = read(&file);
    cleanup(s, &dir);
    assert_eq!(
        saved, b"- outer\n\n&#9;indented code\n\nLast para.\n",
        "only the absorbed neighbour is rewritten, in the form that keeps its meaning"
    );
}

/// Perf probe (manual): median save_editor time for one typed letter and
/// for one block move, at ~170 KB and ~1 MB. Run:
/// cargo test -p delu-doc --test preserve_matrix large_note -- --ignored --nocapture
#[test]
#[ignore = "perf probe"]
fn large_note_save_time() {
    for paras in [3_000usize, 18_000] {
        let mut src = String::from("---\ntitle: Big\n---\n\n");
        for i in 0..paras {
            src.push_str(&format!(
                "Paragraph {i} with some words **bold** and a [[link]].\n\n"
            ));
        }
        src.push_str("- a list\n- items\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        let bytes = src.as_bytes();
        // Typing one letter in the first paragraph.
        {
            let (mut s, id, _file, dir) = open(&format!("large-type{paras}"), bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            let first = core.doc.blocks[1].id;
            let len = core.doc.blocks[1].text.len();
            core.sel = Selection::caret(Pos::new(first, len));
            core.insert_text("X");
            let mut times = Vec::new();
            for _ in 0..5 {
                let t = Instant::now();
                s.save_editor(&id, &core.doc).expect("save");
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            eprintln!(
                "type ({} bytes): median {:.2} ms {:?}",
                bytes.len(),
                times[times.len() / 2],
                times
            );
            cleanup(s, &dir);
        }
        // Moving block 10 near the end.
        {
            let (mut s, id, _file, dir) = open(&format!("large-move{paras}"), bytes);
            let doc = s.load_for_edit(&id, false).expect("load");
            let mut core = Core::new(doc);
            let moved = core.doc.blocks[10].id;
            let target = core.doc.blocks[core.doc.blocks.len() - 11].id;
            core.move_block(moved, target, true);
            let mut times = Vec::new();
            for _ in 0..5 {
                let t = Instant::now();
                s.save_editor(&id, &core.doc).expect("save");
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            eprintln!(
                "move ({} bytes): median {:.2} ms {:?}",
                bytes.len(),
                times[times.len() / 2],
                times
            );
            cleanup(s, &dir);
        }
    }
}
