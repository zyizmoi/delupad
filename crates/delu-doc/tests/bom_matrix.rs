//! One matrix for every BOM, frontmatter, line-ending and edit combination, through each writer
//! that has to keep the BOM and the author's fences byte-exact.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::path::PathBuf;

const BOM: &str = "\u{feff}";

#[derive(Clone, Copy)]
enum Fm {
    Normal,
    Empty,
    None,
    Only,
}

#[derive(Clone, Copy)]
enum Edit {
    Head,
    Body,
    Both,
}

struct Case {
    bom: bool,
    fm: Fm,
    eol: &'static str,
    trailing: bool,
    edit: Edit,
}

impl Case {
    fn name(&self) -> String {
        let fm = match self.fm {
            Fm::Normal => "full",
            Fm::Empty => "empty",
            Fm::None => "none",
            Fm::Only => "only",
        };
        let edit = match self.edit {
            Edit::Head => "head",
            Edit::Body => "body",
            Edit::Both => "both",
        };
        format!(
            "bom={} fm={fm} eol={:?} tail={} edit={edit}",
            self.bom, self.eol, self.trailing
        )
    }
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for bom in [false, true] {
        for fm in [Fm::Normal, Fm::Empty, Fm::None, Fm::Only] {
            for eol in ["\n", "\r\n"] {
                for trailing in [false, true] {
                    for edit in [Edit::Head, Edit::Body, Edit::Both] {
                        out.push(Case {
                            bom,
                            fm,
                            eol,
                            trailing,
                            edit,
                        });
                    }
                }
            }
        }
    }
    out
}

/// `head`: 0 none, 1 ours, 2 theirs, 3 both. `body` uses the same values.
fn compose(c: &Case, head: u8, body: u8) -> String {
    let eol = c.eol;
    let mut s = if c.bom {
        BOM.to_string()
    } else {
        String::new()
    };
    match c.fm {
        Fm::Normal | Fm::Only => {
            s.push_str("---");
            s.push_str(eol);
            let title = if head == 1 || head == 3 { "TO" } else { "T" };
            let status = if head == 2 || head == 3 {
                "done"
            } else {
                "draft"
            };
            s.push_str(&format!("title: {title}{eol}status: {status}{eol}"));
            s.push_str("---");
            s.push_str(eol);
        }
        Fm::Empty => {
            s.push_str("---");
            s.push_str(eol);
            if head == 1 || head == 3 {
                s.push_str(&format!("title: TO{eol}"));
            }
            if head == 2 || head == 3 {
                s.push_str(&format!("status: done{eol}"));
            }
            s.push_str("---");
            s.push_str(eol);
            s.push_str(eol);
        }
        Fm::None => {}
    }
    if matches!(c.fm, Fm::Normal | Fm::Empty) {
        s.push_str(eol);
        let one = if body == 1 || body == 3 {
            "OneX."
        } else {
            "One."
        };
        let two = if body == 2 || body == 3 {
            "TwoX."
        } else {
            "Two."
        };
        s.push_str(&format!("{one} {two} [[Target]]"));
    }
    if c.trailing {
        s.push_str(eol);
    }
    s
}

fn boms(s: &str) -> usize {
    s.matches(BOM).count()
}

fn fences(s: &str) -> usize {
    s.trim_start_matches(BOM)
        .lines()
        .filter(|l| l.trim_end_matches('\r') == "---")
        .count()
}

fn check_bom(c: &Case, input: &str, output: &str, what: &str) {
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
}

fn body_start(s: &str, bom: bool) -> usize {
    delu_md::frontmatter_end(s).unwrap_or(if bom { BOM.len() } else { 0 })
}

fn trailing_eol(s: &str) -> &str {
    if s.ends_with("\r\n") {
        "\r\n"
    } else if s.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

fn eol_of(s: &str) -> &'static str {
    if s.contains("\r\n") { "\r\n" } else { "\n" }
}

struct Lib {
    dir: PathBuf,
    store: Store,
}

impl Lib {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("delu-bom-matrix-{}", std::process::id()));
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
fn a_bom_and_frontmatter_matrix_never_adds_or_moves_bytes() {
    let all = cases();
    // Merge and the frontmatter key writers are pure string functions.
    for c in &all {
        let (head, body) = match c.edit {
            Edit::Head => (true, false),
            Edit::Body => (false, true),
            Edit::Both => (true, true),
        };
        let base = compose(c, 0, 0);
        let ours = compose(c, u8::from(head), u8::from(body));
        let theirs = compose(c, 2 * u8::from(head), 2 * u8::from(body));
        let want = compose(c, 3 * u8::from(head), 3 * u8::from(body));

        let merged = delu_sync::merge_markdown(&base, &ours, &theirs);
        check_bom(c, &base, &merged.text, "merge");
        assert_eq!(
            fences(&merged.text),
            fences(&base),
            "{}: merge fences",
            c.name()
        );
        assert_eq!(merged.text, want, "{}: merged bytes", c.name());

        // Same inputs twice, and merging an already-merged note, add nothing.
        let twice = delu_sync::merge_markdown(&base, &ours, &theirs);
        assert_eq!(
            twice.text,
            merged.text,
            "{}: merge is deterministic",
            c.name()
        );
        let again = delu_sync::merge_markdown(&merged.text, &merged.text, &merged.text);
        assert_eq!(
            again.text,
            merged.text,
            "{}: second merge adds bytes",
            c.name()
        );
        check_bom(c, &merged.text, &again.text, "second merge");

        let set = delu_md::frontmatter_set(&base, "added", "V");
        check_bom(c, &base, &set, "frontmatter_set");
        let want_fences = if matches!(c.fm, Fm::None) {
            2
        } else {
            fences(&base)
        };
        assert_eq!(fences(&set), want_fences, "{}: set fences", c.name());
        let removed = delu_md::frontmatter_remove(&set, "added");
        check_bom(c, &base, &removed, "frontmatter_remove");
        let want_removed = set.replace(&format!("added: V{}", eol_of(&base)), "");
        assert_eq!(removed, want_removed, "{}: removed key bytes", c.name());

        let original_remove = delu_md::frontmatter_remove(&base, "title");
        check_bom(c, &base, &original_remove, "remove existing key");
        assert_eq!(
            fences(&original_remove),
            fences(&base),
            "{}: remove fences",
            c.name()
        );
        let want_original = if matches!(c.fm, Fm::Normal | Fm::Only) {
            base.replace(&format!("title: T{}", eol_of(&base)), "")
        } else {
            base.clone()
        };
        assert_eq!(
            original_remove,
            want_original,
            "{}: original remove bytes",
            c.name()
        );
    }

    // Relink and save/serialize both work through a real library, once for all cases.
    let mut files: Vec<(String, String)> = Vec::new();
    for (i, c) in all.iter().enumerate() {
        files.push((format!("Journal/case_{i:02}.md"), compose(c, 0, 0)));
    }
    files.push((
        "Essays/Target.md".to_string(),
        "# Target\n\nThe body.\n".to_string(),
    ));
    let entries: Vec<_> = files
        .iter()
        .map(|(rel, text)| (rel.as_str(), text.as_str()))
        .collect();
    let mut lib = Lib::new(&entries);
    let target = lib
        .store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Essays/Target.md")
        .expect("target")
        .id;
    lib.store.rename(&target, "Renamed").expect("rename");
    let listed = lib.store.list();
    for (i, c) in all.iter().enumerate() {
        let rel = format!("Journal/case_{i:02}.md");
        let original = &files[i].1;
        let got = std::fs::read_to_string(lib.dir.join(&rel)).expect("rewritten case");
        check_bom(c, original, &got, "relink");
        assert_eq!(
            fences(&got),
            fences(original),
            "{}: relink fences",
            c.name()
        );
        let start = body_start(original, c.bom);
        let mut want = original.clone();
        want.replace_range(
            start..,
            &original[start..].replace("[[Target]]", "[[Renamed]]"),
        );
        assert_eq!(got, want, "{}: relink bytes", c.name());

        let id = listed
            .iter()
            .find(|e| e.meta.rel == rel)
            .expect("case entry")
            .id
            .clone();
        let doc = lib.store.load_for_edit(&id, false).expect("load case");
        let has_body = doc
            .blocks
            .iter()
            .any(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty());
        let saved = if has_body {
            typed(&doc, "!")
        } else {
            doc.clone()
        };
        lib.store.save_editor(&id, &saved).expect("save case");
        let written = std::fs::read_to_string(lib.dir.join(&rel)).expect("saved case");
        check_bom(c, &got, &written, "save");
        assert_eq!(fences(&written), fences(&got), "{}: save fences", c.name());
        let eol = trailing_eol(&got);
        let wanted = if has_body {
            format!("{}!{}", &got[..got.len() - eol.len()], eol)
        } else {
            got.clone()
        };
        assert_eq!(written, wanted, "{}: saved bytes", c.name());
    }
}
