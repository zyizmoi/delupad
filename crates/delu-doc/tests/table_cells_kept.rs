//! An edited table keeps the file's bytes for every cell nobody edited, whatever is in it.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::editor::table_ops::{CellSel, CellSelKind};
use delu_doc::model::{Align, BlockId, BlockKind, Table};
use delu_doc::store::Store;
use proptest::prelude::*;

/// Cells the writer says otherwise than the file does.
const TITLED: &str = r#"![a](b.png "Figure 1")"#;
const SIZED: &str = r#"<img src="a.png" width="50%" height="40" alt="x">"#;
const CLASSED: &str = r#"<img src="a.png" width="200" alt="Old" title="Before" class="shot"/>"#;
const BARE: &str = r#"<IMG SRC=a.png>"#;
const ODD: &[&str] = &[
    TITLED,
    SIZED,
    CLASSED,
    BARE,
    "__bold__ _it_",
    r#"[n](http://a.com "Title")"#,
    "a \\| b",
    "one<br/>two",
    r#"words<br>![c](d.png "T")"#,
    "&amp; &copy; &#32;",
    "`a<br>b`",
    "~~s~~   spaced    out",
    "![[note]]",
    "a[^1]",
    // (a formula the writer cannot say again)
    r"$\$",
    "",
];

/// A note's file, open in an editor.
struct Open {
    store: Store,
    core: Core,
    id: String,
    file: std::path::PathBuf,
}

impl Open {
    fn new(body: &str) -> Self {
        let dir = delu_doc::test_dir::test_dir("delu-table-cells");
        let file = dir.join("n.md");
        std::fs::write(&file, body).unwrap();
        let mut store = Store::open_at(dir).unwrap();
        let id = store.list().first().unwrap().id.clone();
        let core = Core::new(store.load_for_edit(&id, false).unwrap());
        Open {
            store,
            core,
            id,
            file,
        }
    }

    fn saved(&mut self) -> String {
        self.store.save_editor(&self.id, &self.core.doc).unwrap();
        std::fs::read_to_string(&self.file).unwrap()
    }

    /// The note's table number `n`, at any depth.
    fn table(&self, n: usize) -> (BlockId, &Table) {
        fn walk<'a>(bs: &'a [delu_doc::model::Block], out: &mut Vec<(BlockId, &'a Table)>) {
            for b in bs {
                if let BlockKind::Table(t) = &b.kind {
                    out.push((b.id, t));
                }
                walk(&b.children, out);
            }
        }
        let mut out = vec![];
        walk(&self.core.doc.blocks, &mut out);
        out[n]
    }

    /// Types `words` at the end of the first text of the cell.
    fn type_in(&mut self, row: usize, col: usize, words: &str) {
        let (_, t) = self.table(0);
        let block = t.rows[row][col]
            .blocks
            .iter()
            .find(|b| b.kind.has_text())
            .unwrap();
        let end = Pos::new(block.id, block.text.len());
        self.core.sel = Selection {
            anchor: end,
            head: end,
        };
        self.core.insert_text(words);
    }

    fn select(&mut self, kind: CellSelKind, at: usize) {
        let (table, _) = self.table(0);
        let slot = match kind {
            CellSelKind::Rows => (at, 0),
            _ => (0, at),
        };
        self.core.select_cells(CellSel {
            table,
            anchor: slot,
            head: slot,
            kind,
        });
    }
}

/// `rows` as a table with a space around each cell.
fn table_of(rows: &[&[&str]]) -> String {
    let line = |r: &[&str]| format!("| {} |\n", r.join(" | "));
    let mut out = line(rows[0]);
    out.push_str(&format!("|{}\n", " --- |".repeat(rows[0].len())));
    out.extend(rows[1..].iter().map(|r| line(r)));
    out
}

const HEAD: &[&str] = &["Shot", "Note", "Kind"];
const FIRST: &[&str] = &[TITLED, "__one__", SIZED];
const SECOND: &[&str] = &[CLASSED, "two &amp; more", BARE];

fn body() -> String {
    table_of(&[HEAD, FIRST, SECOND])
}

#[test]
fn a_typed_cell_leaves_every_other_cell_as_written() {
    let body = body();
    let mut note = Open::new(&body);
    note.type_in(0, 1, " more");
    assert_eq!(note.saved(), body.replace("Note", "Note more"));
}

/// The writer's backslash in a cell is no edit, though the saved line may do without it.
#[test]
fn a_cell_with_a_needed_backslash_keeps_it_when_another_is_typed() {
    let body = "| h|$\\$  |\n|---|---|\n| row0|x |\n";
    let mut note = Open::new(body);
    note.type_in(0, 0, " more");
    assert_eq!(note.saved(), body.replace("| h|", "| h more|"));
}

#[test]
fn a_cell_changed_back_leaves_the_file_as_it_was() {
    let body = body();
    let mut note = Open::new(&body);
    note.type_in(0, 1, "s");
    assert_ne!(note.saved(), body);
    note.core.backspace();
    assert_eq!(note.saved(), body);
}

#[test]
fn a_row_added_moved_or_deleted_keeps_the_others_cells() {
    let body = body();
    let lines: Vec<&str> = body.lines().collect();
    let (head, rule, first, second) = (lines[0], lines[1], lines[2], lines[3]);

    let mut note = Open::new(&body);
    let (table, _) = note.table(0);
    note.core.table_insert(table, false, 1);
    assert_eq!(
        note.saved(),
        format!("{head}\n{rule}\n|  |  |  |\n{first}\n{second}\n")
    );
    assert!(note.core.undo());
    assert_eq!(note.saved(), body, "undo");
    assert!(note.core.redo());
    assert!(
        note.saved().ends_with(&format!("\n{first}\n{second}\n")),
        "redo"
    );

    let mut note = Open::new(&body);
    note.select(CellSelKind::Rows, 2);
    assert!(note.core.table_move_selected(1));
    assert_eq!(note.saved(), format!("{head}\n{rule}\n{second}\n{first}\n"));

    let mut note = Open::new(&body);
    note.select(CellSelKind::Rows, 1);
    note.core.table_delete_selected();
    assert_eq!(note.saved(), format!("{head}\n{rule}\n{second}\n"));
    assert!(note.core.undo());
    assert_eq!(note.saved(), body, "undo after a save");
}

#[test]
fn a_column_added_moved_or_deleted_keeps_the_others_cells() {
    let body = body();

    let mut note = Open::new(&body);
    let (table, _) = note.table(0);
    note.core.table_insert(table, true, 1);
    assert_eq!(
        note.saved(),
        table_of(&[
            &["Shot", "", "Note", "Kind"],
            &[TITLED, "", "__one__", SIZED],
            &[CLASSED, "", "two &amp; more", BARE],
        ])
    );
    assert!(note.core.undo());
    assert_eq!(note.saved(), body, "undo");

    let mut note = Open::new(&body);
    note.select(CellSelKind::Cols, 2);
    assert!(note.core.table_move_selected(0));
    assert_eq!(
        note.saved(),
        table_of(&[
            &["Kind", "Shot", "Note"],
            &[SIZED, TITLED, "__one__"],
            &[BARE, CLASSED, "two &amp; more"],
        ])
    );

    let mut note = Open::new(&body);
    note.select(CellSelKind::Cols, 1);
    note.core.table_delete_selected();
    assert_eq!(
        note.saved(),
        table_of(&[&["Shot", "Kind"], &[TITLED, SIZED], &[CLASSED, BARE]])
    );
}

#[test]
fn an_aligned_column_changes_the_rule_alone() {
    let body = body();
    let mut note = Open::new(&body);
    note.select(CellSelKind::Cols, 1);
    note.core.table_align_columns(Align::Right);
    assert_eq!(
        note.saved(),
        body.replace("| --- | --- | --- |", "| --- | ---: | --- |")
    );
}

#[test]
fn rows_of_odd_shapes_stay_as_written() {
    for (body, col, from, to) in [
        // one column, a bar on one side
        ("|a|\n|-|\n|**#*\n**#*|\n", 0, "|a|", "|a more|"),
        // a row of a bar alone
        ("| a | b |\n|---|---|\n|\n", 1, "| b |", "| b more |"),
    ] {
        let mut note = Open::new(body);
        note.type_in(0, col, " more");
        assert_eq!(note.saved(), body.replace(from, to));
    }
}

#[test]
fn a_quoted_tables_unmarked_row_keeps_its_cells() {
    let body = "> foo | bar\n> --- | ---\nyolo | swag\n";
    let mut note = Open::new(body);
    note.type_in(0, 0, " more");
    let saved = note.saved();
    assert_eq!(saved, "> foo more | bar\n> --- | ---\n> yolo | swag\n");
}

#[test]
fn a_column_marked_left_keeps_its_mark() {
    let body = "| a | b |\n|:------|:----:|\n| x | y |\n";
    let mut note = Open::new(body);
    note.type_in(1, 0, " more");
    assert_eq!(note.saved(), body.replace("| x |", "| x more |"));
}

#[test]
fn rows_without_outer_bars_and_in_a_quote_stay_as_written() {
    for body in [
        format!("Shot|Note\n---|---\n{TITLED}  |  x\n"),
        format!("> | Shot | Note |\n> |---|---|\n> |{SIZED}|x|\n"),
        format!("- item\n\n    | Shot | Note |\n    | --- | --- |\n    | {CLASSED} | x |\n"),
        format!("| Shot | Note |\r\n| --- | --- |\r\n| {BARE} | x | extra |\r\n"),
        format!("| Shot | Note |\n| --- | --- |\n| {TITLED} |\n"),
        format!("> Shot|Note\n> ---|---\n> {TITLED}|x\n"),
    ] {
        let mut note = Open::new(&body);
        note.type_in(0, 1, " more");
        assert_eq!(note.saved(), body.replace("Note", "Note more"), "{body}");
    }
}

/// A table in a quote is saved by the rule that keeps a list's lines: its rows' cells are kept too.
#[test]
fn a_row_typed_in_a_quoted_table_keeps_its_other_cells() {
    for body in [
        format!("> h|{TITLED}\n> ---|---\n> row|{SIZED}\n"),
        format!("> | h | x |\n> | --- | --- |\n> | row | {CLASSED} |\n"),
    ] {
        let mut note = Open::new(&body);
        let BlockKind::Table(t) = &note.core.doc.blocks[0].children[0].kind else {
            panic!("no table");
        };
        let block = &t.rows[1][0].blocks[0];
        let end = Pos::new(block.id, block.text.len());
        note.core.sel = Selection {
            anchor: end,
            head: end,
        };
        note.core.insert_text(" more");
        assert_eq!(note.saved(), body.replace("row", "row more"), "{body}");
    }
}

#[test]
fn words_typed_beside_a_cells_picture_keep_the_picture() {
    let cell = r#"see<br>![c](d.png "T")"#;
    let body = table_of(&[&["a", "b"], &[cell, TITLED]]);
    let mut note = Open::new(&body);
    note.type_in(1, 0, " this");
    assert_eq!(note.saved(), body.replace("see", "see this"));
}

#[test]
fn a_resized_picture_is_written_anew_and_comes_back_with_the_old_size() {
    let body = table_of(&[&["a", "b"], &[TITLED, SIZED]]);
    let mut note = Open::new(&body);
    let before = note.core.doc.clone();
    let BlockKind::Table(t) = &mut note.core.doc.blocks[0].kind else {
        panic!("no table");
    };
    let BlockKind::Image { width, .. } = &mut t.rows[1][0].blocks[0].kind else {
        panic!("no picture");
    };
    *width = Some(120.);
    // The title has no place in a note: the resized picture alone loses it.
    assert_eq!(
        note.saved(),
        body.replace(TITLED, r#"<img src="b.png" alt="a" width="120">"#)
    );
    note.core.doc = before;
    assert_eq!(note.saved(), body);
}

#[test]
fn a_table_pasted_into_a_note_leaves_its_own_tables_cells() {
    let body = body();
    let mut from = Open::new(&body);
    let (_, t) = from.table(0);
    let copied = delu_doc::model::Block::new(BlockKind::Table(t.clone()), Default::default());
    let into = format!("{body}\nend\n");
    let mut note = Open::new(&into);
    let last = note.core.doc.blocks.last().unwrap();
    let end = Pos::new(last.id, last.text.len());
    note.core.sel = Selection {
        anchor: end,
        head: end,
    };
    note.core.paste_blocks(vec![copied.fresh_ids()]);
    let out = note.saved();
    assert!(out.starts_with(&body), "{out}");
    // The copy takes the cells it says from the table it matches.
    assert_eq!(out.matches(TITLED).count(), 2, "{out}");
    assert_eq!(out.matches(CLASSED).count(), 2, "{out}");
    let _ = from.saved();
}

/// The cells of each row of a table's lines, as written between the bars.
fn cells(md: &str) -> Vec<Vec<String>> {
    md.lines()
        .filter(|l| l.contains('|'))
        .map(|l| {
            let l = l.trim_start_matches(['>', ' ']);
            let l = l.strip_prefix('|').unwrap_or(l);
            let l = l.strip_suffix('|').unwrap_or(l);
            let mut out = vec![String::new()];
            let mut escaped = false;
            for c in l.chars() {
                match c {
                    '|' if !escaped => out.push(String::new()),
                    c => out.last_mut().unwrap().push(c),
                }
                escaped = c == '\\' && !escaped;
            }
            out
        })
        .collect()
}

/// A table of odd cells around a first column of plain words, which the edit goes into.
fn any_table() -> impl Strategy<Value = (String, usize, usize)> {
    let cell = (0..ODD.len(), 0..3usize, 0..3usize);
    (1..4usize, 1..4usize, any::<bool>(), any::<bool>()).prop_flat_map(
        move |(rows, cols, bars, quoted)| {
            let cell = cell.clone();
            (
                prop::collection::vec(cell, rows * cols),
                0..rows,
                Just((rows, cols, bars, quoted)),
            )
                .prop_map(|(picked, at, (rows, cols, bars, quoted))| {
                    let quote = if quoted { "> " } else { "" };
                    let line = |name: String, r: usize| {
                        let mut l = name;
                        for &(k, lead, trail) in &picked[r * cols..(r + 1) * cols] {
                            l.push('|');
                            l.push_str(&" ".repeat(lead));
                            l.push_str(ODD[k]);
                            l.push_str(&" ".repeat(trail));
                        }
                        // (an empty last cell needs the closing bar to be one)
                        let last = ODD[picked[(r + 1) * cols - 1].0].is_empty();
                        match bars {
                            true => format!("{quote}| {l} |\n"),
                            false if last => format!("{quote}{l}|\n"),
                            false => format!("{quote}{l}\n"),
                        }
                    };
                    let mut body = line("h".into(), 0);
                    let rule = "|---".repeat(cols);
                    body.push_str(&match bars {
                        true => format!("{quote}|---{rule}|\n"),
                        false => format!("{quote}---{rule}\n"),
                    });
                    for r in 0..rows {
                        body.push_str(&line(format!("row{r}"), r));
                    }
                    (body, at + 1, cols)
                })
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn an_edit_in_one_cell_changes_no_other((body, row, cols) in any_table()) {
        let mut note = Open::new(&body);
        prop_assert_eq!(&note.saved(), &body, "opened and saved");
        note.type_in(row, 0, " more");
        let out = note.saved();
        let (mut was, now) = (cells(&body), cells(&out));
        prop_assert_eq!(now.len(), was.len(), "{}\n{}", body, out);
        // (the rule row is between the header and the rows)
        let line = row + 1;
        let edited = was[line][0].trim().to_string();
        was[line][0] = was[line][0].replace(&edited, &format!("{edited} more"));
        for (a, b) in was.iter().zip(&now).filter(|(a, _)| a.len() == cols + 1) {
            prop_assert_eq!(&a[..], &b[..], "{}\n{}", body, out);
        }
    }
}
