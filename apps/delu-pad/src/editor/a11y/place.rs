//! Which block the cursor is in, as a screen reader is told it: its kind is said when the cursor
//! comes into a block of another kind, and when the block it is in turns into something else.
//! What a block is called is decided here, for its node in the note's tree and for the cursor.
//!
//! The words go out through one invisible status line, a polite live region as a toast is. No
//! key, click or command announces anything: the line compares where the cursor is in this frame
//! with where it was last told to be.

use super::super::core::{self, Pos, TITLE};
use super::super::file::{format_size, local_path};
use super::super::link::link_at;
use super::super::render::raw_note;
use super::super::view::Editor;
use super::{Run, cell_words, column_header, counted};
use crate::model::*;
use crate::settings::{display_title, tr};
use gpui::accesskit::Role;
use gpui::*;

pub(super) fn heading_called(level: u8, folded: bool) -> String {
    format!("heading level {level}{}", fold_word(folded))
}

pub(super) fn toggle_called(folded: bool) -> &'static str {
    if folded {
        "toggle, folded"
    } else {
        "toggle, open"
    }
}

/// What a fold adds to the way a block is called.
pub(super) fn fold_word(folded: bool) -> &'static str {
    if folded { ", folded" } else { "" }
}

pub(super) fn code_called(lang: &str, folded: bool) -> String {
    let lang = if lang.is_empty() { "plain text" } else { lang };
    format!("code, {lang}{}", fold_word(folded))
}

/// A bulleted or numbered item's own word: "bullet", or "item" and its marker.
pub(super) fn item_word(number: Option<u32>, depth: usize) -> String {
    match number {
        Some(number) => {
            let marker = core::ordered_marker(number, depth);
            format!("item {}", marker.trim_end_matches('.'))
        }
        None => "bullet".to_owned(),
    }
}

/// A bulleted or numbered item with its place among its kind: "bullet, 1 of 5, level 2".
pub(super) fn item_called(
    word: &str,
    place: usize,
    size: usize,
    depth: usize,
    folded: bool,
) -> String {
    let mut called = format!("{word}, {} of {size}", place + 1);
    if depth > 0 {
        called.push_str(&format!(", level {}", depth + 1));
    }
    called.push_str(fold_word(folded));
    called
}

pub(super) fn picture_name(caption: Option<&str>) -> &str {
    caption
        .filter(|c| !c.is_empty())
        .unwrap_or("no description")
}

pub(super) fn table_size(table: &Table) -> String {
    let columns = table.rows.first().map_or(0, Vec::len);
    format!(
        "{}, {}",
        counted(table.rows.len(), "row"),
        counted(columns, "column")
    )
}

pub(super) fn countdown_called(countdown: &Countdown) -> String {
    let left = countdown.remaining(crate::time::now_ms());
    let parts = [left / 86_400, left / 3600 % 24, left / 60 % 60, left % 60];
    let shown: Vec<String> = parts
        .iter()
        .zip(super::super::countdown::units())
        .map(|(n, unit)| format!("{n:02} {unit}"))
        .collect();
    format!("countdown, {}", shown.join(" "))
}

/// What a file's card shows: its name and size, or that it is gone. A picture or a player on the
/// card says the name alone (`previewed`).
pub(super) fn file_name(file: &FileBlock, editor: &Editor, previewed: bool) -> String {
    let size = local_path(&editor.library(), file).and_then(|p| editor.file.size(&p));
    match size {
        _ if previewed => file.name.clone(),
        Some(size) => format!("{}, {}", file.name, format_size(size)),
        None => format!("{}, {}", file.name, tr("文件不存在", "File not found")),
    }
}

/// A box a block stands in that a reader is told of coming into, and out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Quote,
    Callout,
    /// A toggle callout, or a paragraph with others under it.
    Toggle {
        folded: bool,
    },
    Table,
    Code,
}

impl Shell {
    fn name(self) -> &'static str {
        match self {
            Shell::Quote => "quote",
            Shell::Callout => "callout",
            Shell::Toggle { .. } => "toggle",
            Shell::Table => "table",
            Shell::Code => "code",
        }
    }
}

/// The list mark of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Bullet,
    Number(u32),
    Check { done: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    Title,
    Text,
    Heading {
        level: u8,
        folded: bool,
    },
    Item {
        /// The first item of the list it stands in, the items indented under others included.
        list: BlockId,
        mark: Mark,
        place: usize,
        size: usize,
        depth: usize,
        folded: bool,
    },
    Toggle {
        folded: bool,
    },
    /// Never folded here: the app opens a folded code block the cursor goes into, and moves the
    /// cursor out of one that is folded.
    Code {
        lang: String,
    },
    /// A picture, a divider, a card and the like, called what their node is called.
    Named(String),
}

/// Where in a table the cursor is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cell {
    table: BlockId,
    size: String,
    row: usize,
    column: usize,
    /// The words over the column, for a cell below the header rows.
    header: Option<String>,
    empty: bool,
}

/// Where the cursor is, as far as a screen reader is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    block: BlockId,
    /// The boxes the block stands in, outermost first.
    within: Vec<(BlockId, Shell)>,
    what: What,
    cell: Option<Cell>,
    /// Where the link the caret is in starts.
    link: Option<usize>,
}

impl Place {
    fn new(block: BlockId, what: What) -> Self {
        Self {
            block,
            within: vec![],
            what,
            cell: None,
            link: None,
        }
    }

    /// The boxes the cursor is inside: those around the block, and the block itself when it is one.
    fn inside(&self) -> impl Iterator<Item = (BlockId, Shell)> + '_ {
        let own = match self.what {
            What::Toggle { folded } => Some((self.block, Shell::Toggle { folded })),
            What::Code { .. } => Some((self.block, Shell::Code)),
            _ => None,
        };
        self.within.iter().copied().chain(own)
    }

    fn is_inside(&self, id: BlockId) -> bool {
        self.inside().any(|(inside, _)| inside == id)
    }
}

/// A block on the way from the note's top level to the cursor's, among its siblings.
struct Step<'a> {
    list: &'a [Block],
    index: usize,
    /// The row and column of the table cell the next step is in.
    cell: Option<(usize, usize)>,
}

/// Fills `path` with the steps down to `id`; false when it is not under `list`.
fn path_to<'a>(list: &'a [Block], id: BlockId, path: &mut Vec<Step<'a>>) -> bool {
    for (index, b) in list.iter().enumerate() {
        path.push(Step {
            list,
            index,
            cell: None,
        });
        if b.id == id || path_to(&b.children, id, path) {
            return true;
        }
        if let BlockKind::Table(table) = &b.kind {
            for (row, cells) in table.rows.iter().enumerate() {
                for (column, cell) in cells.iter().enumerate() {
                    if let Some(step) = path.last_mut() {
                        step.cell = Some((row, column));
                    }
                    if path_to(&cell.blocks, id, path) {
                        return true;
                    }
                }
            }
        }
        path.pop();
    }
    false
}

/// The list item at `index` among its siblings, as the walk of the tree counts it.
fn run_at(list: &[Block], index: usize) -> Run {
    let mut run = Run::default();
    for i in 0..=index {
        run.step(list, i);
    }
    run
}

/// Where the link at `offset` starts: a run of linked words, or a link to a note standing there.
fn link_start(words: &RichText, offset: usize) -> Option<usize> {
    if let Some((link, _)) = link_at(words, offset) {
        return Some(link.start);
    }
    words.spans().into_iter().find_map(|(range, marks)| {
        let note = matches!(marks.inline.as_ref()?.kind, InlineKind::DocLink(_));
        (note && range.contains(&offset)).then_some(offset)
    })
}

/// Where the caret is and what block it is in, or `None` when the note has no such block.
fn place_of(editor: &Editor, at: Pos) -> Option<Place> {
    let id = at.block;
    if id == TITLE {
        return Some(Place::new(TITLE, What::Title));
    }
    let mut path = Vec::new();
    if !path_to(&editor.core.doc.blocks, id, &mut path) {
        return None;
    }
    let (last, above) = path.split_last()?;
    let mut within = Vec::new();
    let mut cell = None;
    let (mut depth, mut fixed) = (0, false);
    // The outermost list the block is an item of, through items of its own kind.
    let mut list: Option<(std::mem::Discriminant<BlockKind>, BlockId)> = None;
    for step in above {
        let b = &step.list[step.index];
        match &b.kind {
            BlockKind::Quote => within.push((b.id, Shell::Quote)),
            BlockKind::Callout { .. } => {
                let shell = if b.is_toggle() {
                    Shell::Toggle {
                        folded: b.is_folded(),
                    }
                } else {
                    Shell::Callout
                };
                within.push((b.id, shell));
                fixed = true;
            }
            BlockKind::Table(table) => {
                within.push((b.id, Shell::Table));
                fixed = true;
                let (row, column) = step.cell?;
                let words = cell_words(table.rows.get(row)?.get(column)?);
                cell = Some(Cell {
                    table: b.id,
                    size: table_size(table),
                    row,
                    column,
                    header: (row >= table.header_rows)
                        .then(|| column_header(table, column))
                        .flatten(),
                    empty: words.is_empty(),
                });
            }
            BlockKind::Grid | BlockKind::Column { .. } => {}
            BlockKind::Text if !fixed && b.kind.nests() => {
                within.push((b.id, Shell::Toggle { folded: b.folded }));
            }
            _ => {}
        }
        if b.kind.is_list() {
            let kind = std::mem::discriminant(&b.kind);
            if list.is_none_or(|(of, _)| of != kind) {
                let start = run_at(step.list, step.index).start;
                list = Some((kind, step.list[start].id));
            }
        } else {
            list = None;
        }
        let container = matches!(
            b.kind,
            BlockKind::Quote
                | BlockKind::Callout { .. }
                | BlockKind::Table(_)
                | BlockKind::Grid
                | BlockKind::Column { .. }
        );
        depth = if container { 0 } else { depth + 1 };
    }

    let b = &last.list[last.index];
    let folded = b.folded && b.kind.nests();
    let what = match &b.kind {
        BlockKind::Text if !fixed && !b.children.is_empty() => What::Toggle { folded },
        BlockKind::Text => What::Text,
        BlockKind::Heading { level, .. } => What::Heading {
            level: *level,
            folded,
        },
        BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
            let run = run_at(last.list, last.index);
            let kind = std::mem::discriminant(&b.kind);
            let first = match list {
                Some((of, first)) if of == kind => first,
                _ => last.list[run.start].id,
            };
            let mark = match b.kind {
                BlockKind::Ordered { .. } => Mark::Number(run.number),
                BlockKind::Todo { done } => Mark::Check { done },
                _ => Mark::Bullet,
            };
            What::Item {
                list: first,
                mark,
                place: last.index - run.start,
                size: run.end - run.start,
                depth,
                folded,
            }
        }
        BlockKind::Code { lang, .. } => What::Code { lang: lang.clone() },
        BlockKind::Image { caption, .. } => {
            What::Named(format!("picture, {}", picture_name(caption.as_deref())))
        }
        BlockKind::Divider => What::Named("divider".to_owned()),
        BlockKind::SubPageList => What::Named(format!(
            "{}, page list",
            display_title(&editor.core.doc.title.text)
        )),
        BlockKind::Countdown(countdown) => What::Named(countdown_called(countdown)),
        BlockKind::File(file) => What::Named(format!("{}, file", file_name(file, editor, false))),
        BlockKind::Clash(clash) if clash.is_property() => return None,
        BlockKind::Clash(clash) => What::Named(super::clash_called(clash)),
        BlockKind::Raw { tag, .. } => What::Named(raw_note(tag)),
        BlockKind::Quote
        | BlockKind::Callout { .. }
        | BlockKind::Table(_)
        | BlockKind::Grid
        | BlockKind::Column { .. } => return None,
    };
    Some(Place {
        block: id,
        within,
        what,
        cell,
        link: link_start(&b.text, at.offset),
    })
}

fn checked(done: bool) -> &'static str {
    if done { "checked" } else { "unchecked" }
}

fn opened(folded: bool) -> &'static str {
    if folded { "folded" } else { "open" }
}

/// What is said of a block the cursor comes into, after `before`.
fn on_entering(before: &What, what: &What) -> Option<String> {
    let said = match what {
        What::Title => "title".to_owned(),
        What::Text => return None,
        What::Heading { level, folded } => heading_called(*level, *folded),
        What::Toggle { folded } => toggle_called(*folded).to_owned(),
        What::Code { lang } => code_called(lang, false),
        What::Named(name) => name.clone(),
        What::Item {
            list,
            mark,
            place,
            size,
            depth,
            folded,
        } => {
            // The next item of the same list says only what is its own.
            let from = match before {
                What::Item {
                    list: of,
                    depth: from,
                    ..
                } if of == list => Some(*from),
                _ => None,
            };
            let number = match mark {
                Mark::Number(number) => Some(*number),
                _ => None,
            };
            match (mark, from) {
                (Mark::Check { done }, Some(_)) => {
                    format!("{}{}", checked(*done), fold_word(*folded))
                }
                (Mark::Check { done }, None) => {
                    format!("checkbox, {}{}", checked(*done), fold_word(*folded))
                }
                (_, Some(from)) => {
                    let mut said = item_word(number, *depth);
                    if from != *depth {
                        said.push_str(&format!(", level {}", depth + 1));
                    }
                    said.push_str(fold_word(*folded));
                    said
                }
                (_, None) => {
                    item_called(&item_word(number, *depth), *place, *size, *depth, *folded)
                }
            }
        }
    };
    Some(said)
}

/// What is said of the block under the cursor when it turns from `before` into `what`.
fn on_change(before: &What, what: &What) -> Vec<String> {
    let mut said = Vec::new();
    match (before, what) {
        (
            What::Item {
                mark: was,
                depth: from,
                folded: shut,
                ..
            },
            What::Item {
                mark,
                depth,
                folded,
                ..
            },
        ) if std::mem::discriminant(was) == std::mem::discriminant(mark) => {
            match (was, mark) {
                (Mark::Check { done: was }, Mark::Check { done }) if was != done => {
                    said.push(checked(*done).to_owned());
                }
                (Mark::Number(was), Mark::Number(number)) if was != number => {
                    said.push(item_word(Some(*number), *depth));
                }
                _ => {}
            }
            if from != depth && !matches!(mark, Mark::Check { .. }) {
                said.push(format!("level {}", depth + 1));
            }
            if shut != folded {
                said.push(opened(*folded).to_owned());
            }
        }
        (
            What::Heading {
                level: was,
                folded: shut,
            },
            What::Heading { level, folded },
        ) => {
            if was != level {
                said.push(heading_called(*level, false));
            }
            if shut != folded {
                said.push(opened(*folded).to_owned());
            }
        }
        (What::Toggle { folded: shut }, What::Toggle { folded }) if shut != folded => {
            said.push(opened(*folded).to_owned());
        }
        (What::Code { lang: was }, What::Code { lang }) if was != lang => {
            said.push(code_called(lang, false));
        }
        // A caption being written and a countdown running change no kind. An item that reaches
        // here has another mark than it had: it did change.
        _ if std::mem::discriminant(before) == std::mem::discriminant(what)
            && !matches!(what, What::Item { .. }) => {}
        (_, What::Text) => said.push("text".to_owned()),
        (_, What::Item { mark, depth, .. }) => said.push(match mark {
            Mark::Bullet => item_word(None, *depth),
            Mark::Number(number) => item_word(Some(*number), *depth),
            Mark::Check { done } => format!("checkbox, {}", checked(*done)),
        }),
        _ => said.extend(on_entering(before, what)),
    }
    said
}

/// What is said of a table cell the cursor comes to from `before`.
fn on_cell(before: Option<&Cell>, cell: &Cell, said: &mut Vec<String>) {
    let before = before.filter(|b| b.table == cell.table);
    if before.is_none() {
        said.push(format!("table, {}", cell.size));
    }
    let column = before.is_none_or(|b| b.column != cell.column);
    let row = before.is_none_or(|b| b.row != cell.row);
    if column {
        match &cell.header {
            Some(header) => said.push(header.clone()),
            None if before.is_some() => said.push(format!("column {}", cell.column + 1)),
            None => {}
        }
    }
    if row {
        said.push(format!("row {}", cell.row + 1));
    }
    if (row || column) && cell.empty {
        said.push("empty".to_owned());
    }
}

/// What to say on the way from `before` to `now`, if anything.
fn words_between(before: &Place, now: &Place) -> Option<String> {
    let mut said = Vec::new();
    // Tables and code say their own words below.
    for (id, shell) in &now.within {
        if !before.is_inside(*id) {
            match shell {
                Shell::Quote | Shell::Callout => said.push(shell.name().to_owned()),
                Shell::Toggle { folded } => said.push(toggle_called(*folded).to_owned()),
                Shell::Table | Shell::Code => {}
            }
        }
    }
    let mut left = before.inside().filter(|(id, _)| !now.is_inside(*id));
    if before.block == now.block {
        // A toggle callout folded or opened with the cursor on its first line.
        for (id, shell) in &now.within {
            if let Shell::Toggle { folded } = shell
                && before
                    .within
                    .contains(&(*id, Shell::Toggle { folded: !folded }))
            {
                said.push(opened(*folded).to_owned());
            }
        }
        said.extend(on_change(&before.what, &now.what));
        // Taken out of a quote or a callout: it is text again.
        if said.is_empty() && now.what == What::Text && left.next().is_some() {
            said.push("text".to_owned());
        }
        // Only on the way into it from the words around: a line move says the block's kind.
        if now.link.is_some() && now.link != before.link {
            said.push("link".to_owned());
        }
    } else {
        if let Some(cell) = &now.cell {
            on_cell(before.cell.as_ref(), cell, &mut said);
        }
        said.extend(on_entering(&before.what, &now.what));
        // Silence would leave it unsaid whether this paragraph is still inside.
        if said.is_empty()
            && now.what == What::Text
            && let Some((_, shell)) = left.next()
        {
            said.push(format!("out of {}", shell.name()));
        }
    }
    (!said.is_empty()).then(|| said.join(", "))
}

/// What a screen reader was last told of where the cursor is.
#[derive(Default)]
pub(in crate::editor) struct ToldPlace {
    at: Option<Place>,
    /// The words of the status line, and which of its two ids they are under: a line whose
    /// words do not change is not read again, so each message is a node of its own.
    line: Option<(SharedString, bool)>,
    flip: bool,
}

impl ToldPlace {
    /// The note lost the keys: the line goes, or it would be read again when they come back.
    pub(in crate::editor) fn hush(&mut self) {
        self.line = None;
    }
}

impl Editor {
    /// Whether anything was worked out for a screen reader's status line.
    #[cfg(test)]
    pub(crate) fn looked_for_a_reader(&self) -> bool {
        self.told_place.at.is_some()
    }

    /// Notes where the cursor is, for a screen reader, and gives the status line to draw. Only
    /// called while one is connected. Nothing is said while anything is selected or while the
    /// note does not have the keys, and coming back to the same block says nothing.
    pub(in crate::editor) fn place_line(
        &mut self,
        window: &Window,
    ) -> Option<impl IntoElement + use<>> {
        let core = &self.core;
        if self.focus.is_focused(window)
            && core.sel.anchor == core.sel.head
            && core.block_sel.is_none()
            && let Some(now) = place_of(self, core.sel.head)
        {
            let words = self
                .told_place
                .at
                .as_ref()
                .and_then(|before| words_between(before, &now));
            let told = &mut self.told_place;
            told.at = Some(now);
            if let Some(words) = words {
                told.flip = !told.flip;
                told.line = Some((words.into(), told.flip));
            }
        }
        let (words, flip) = self.told_place.line.clone()?;
        Some(
            div()
                .id(("place-line", usize::from(flip)))
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.))
                .role(Role::Status)
                .aria_label(words)
                .aria_live(gpui::Live::Polite),
        )
    }
}
