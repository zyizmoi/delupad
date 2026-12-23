//! The open note as a screen reader gets it: the title and every block as a node with its role
//! and words, in reading order.
//!
//! One element, [`NoteTree`], builds the nodes from the document itself, so a block reads the
//! same whether or not the page has drawn it. It is only part of a frame while a screen reader is
//! connected, and it keeps nothing between frames.
//!
//! Places are in the note's own coordinates, down from its top, under one node that carries the
//! scroll offset: what the page drew is where it drew it, and the rest is at its row's estimated
//! place until a reader asks for it to be scrolled into view.

use super::core::{self, Pos, TITLE};
use super::link::link_at;
use super::render::{
    Item, block_at_path, clash_token, folded_away, raw_note, shown_children, shown_in_callout,
};
use super::view::{Editor, EditorEvent};
use crate::delu_reader::marks::Mark;
use crate::model::*;
use crate::settings::{display_title, tr};
use gpui::accesskit::{Action, Affine, Node, NodeId, Rect, Role, Toggled, Vec2};
use gpui::*;
use rustc_hash::FxHashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;

#[cfg(test)]
thread_local! {
    /// Trees built on this thread, for the test that none is while no screen reader is connected.
    pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a screen reader's press on a node does: what a finger or the pointer does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    /// Puts the caret at the start of the block.
    Caret(BlockId),
    Tick(BlockId),
    Fold(BlockId),
    /// Folds or opens a toggle callout.
    Toggle(BlockId),
    /// A click on a file's card.
    File(BlockId),
    /// A click on a picture.
    Picture(BlockId),
    /// Follows the link that stands here.
    Link(Pos),
    /// A click on the object that stands here: a page link, a file, a button, a date.
    Inline(Pos),
    /// The card's own button that opens or plays its file.
    Open(BlockId),
    /// Plays or pauses a sound.
    Play(BlockId),
    Mute,
    /// Opens the page listed at this place.
    Page(usize),
    /// A click on the block's mark at this place among its marks: its card opens.
    Mark(BlockId, usize),
    /// Scrolls the block into view, the caret left where it is.
    Show(BlockId),
}

/// Which of a block's nodes this is: what keeps their ids apart.
#[derive(Clone, Copy, Debug, Hash)]
enum Part {
    Main,
    /// A caption.
    Extra,
    /// The node that carries the scroll offset.
    Scroll,
    Link(usize),
    Inline(usize),
    Row(usize),
    Cell(usize, usize),
    Button(usize),
    Page(usize),
    Mark(usize),
}

/// Where a node stands in its block, for a finger that explores the screen.
#[derive(Clone, Debug)]
enum Spot {
    /// All of it.
    Block,
    /// Where these words are drawn.
    Words(Range<usize>),
    /// The left or the right end of a card, where its buttons are.
    Left,
    Right,
    /// One of a page list's rows, under its heading.
    Line(usize, usize),
}

/// One node and the nodes under it.
pub(super) struct Spoken {
    id: NodeId,
    block: BlockId,
    spot: Spot,
    node: Node,
    press: Vec<(Action, Press)>,
    children: Vec<Spoken>,
}

fn node_id(block: BlockId, part: Part) -> NodeId {
    let mut hasher = std::hash::DefaultHasher::default();
    ("note-tree", block.0, part).hash(&mut hasher);
    NodeId(hasher.finish())
}

impl Spoken {
    fn new(block: BlockId, part: Part, node: Node) -> Self {
        Self {
            id: node_id(block, part),
            block,
            spot: Spot::Block,
            node,
            press: vec![],
            children: vec![],
        }
    }

    fn at(mut self, spot: Spot) -> Self {
        self.spot = spot;
        self
    }

    fn on(mut self, action: Action, press: Press) -> Self {
        self.node.add_action(action);
        self.press.push((action, press));
        self
    }
}

fn labelled(role: Role, label: impl Into<String>) -> Node {
    let mut node = Node::new(role);
    node.set_label(label.into());
    node
}

/// Words on their own: a screen reader takes a label node's name from its value.
fn words_node(words: impl Into<String>) -> Node {
    let mut node = Node::new(Role::Label);
    node.set_value(words.into());
    node
}

/// The words of `text` as they show on the page: what stands for an inline object is read in its
/// place, a formula as it was typed.
fn words(text: &RichText) -> String {
    words_in(text, 0..text.text.len())
}

fn words_in(text: &RichText, within: Range<usize>) -> String {
    let whole = &text.text[within.clone()];
    if !whole.contains('\u{fffc}') {
        return whole.to_owned();
    }
    let mut out = String::with_capacity(whole.len());
    for (range, marks) in text.spans() {
        let (start, end) = (range.start.max(within.start), range.end.min(within.end));
        if start >= end {
            continue;
        }
        let part = &text.text[start..end];
        let Some(inline) = marks.inline.as_ref() else {
            out.push_str(&part.replace('\u{fffc}', ""));
            continue;
        };
        let shown = match &inline.kind {
            InlineKind::Equation(source) => format!("formula {source}"),
            InlineKind::File(file) => file.name.clone(),
            InlineKind::Button(button) => button.text.clone(),
            InlineKind::Reminder(reminder) => reminder.label(" "),
            InlineKind::DocLink(link) => link.title.clone(),
            InlineKind::Footnote(_) | InlineKind::Other { .. } => String::new(),
        };
        for _ in part.chars() {
            out.push_str(&shown);
        }
    }
    out
}

/// A block's place among the list items of its kind that stand together.
#[derive(Clone, Copy, Default)]
struct Run {
    end: usize,
    start: usize,
    /// The number of the last numbered item passed.
    number: u32,
}

/// Where the walk stands.
#[derive(Clone, Copy)]
struct At<'a> {
    /// Blocks this one is indented under, in the same container.
    depth: usize,
    /// In a table or a callout, where nothing folds.
    fixed: bool,
    orders: &'a rustc_hash::FxHashMap<BlockId, String>,
    /// For what a card shows that the block does not hold.
    editor: &'a Editor,
}

/// What can be pressed inside a block's words, in the order it stands: links, and the objects a
/// click opens.
fn pressable_words(b: &Block, out: &mut Vec<Spoken>) {
    let mut linked = 0;
    for (range, marks) in b.text.spans() {
        let Some(inline) = marks.inline.as_ref() else {
            if marks.link.is_some()
                && range.start >= linked
                && let Some((link, _)) = link_at(&b.text, range.start)
            {
                linked = link.end;
                let node = labelled(Role::Link, words_in(&b.text, link.clone()));
                out.push(
                    Spoken::new(b.id, Part::Link(link.start), node)
                        .on(Action::Click, Press::Link(Pos::new(b.id, link.start)))
                        .at(Spot::Words(link)),
                );
            }
            continue;
        };
        for (offset, object) in b.text.text[range.clone()].char_indices() {
            let at = range.start + offset;
            let (role, name, called) = match &inline.kind {
                InlineKind::DocLink(link) => (Role::Link, link.title.clone(), None),
                InlineKind::Footnote(id) => (Role::Link, format!("footnote {id}"), None),
                InlineKind::File(file) => (Role::Link, file.name.clone(), Some("file")),
                InlineKind::Button(button) => (Role::Button, button.text.clone(), None),
                InlineKind::Reminder(reminder) => {
                    (Role::Button, reminder.label(" "), Some("date reminder"))
                }
                InlineKind::Equation(_) | InlineKind::Other { .. } => continue,
            };
            let mut node = labelled(role, name);
            if let Some(called) = called {
                node.set_role_description(called);
            }
            out.push(
                Spoken::new(b.id, Part::Inline(at), node)
                    .on(Action::Click, Press::Inline(Pos::new(b.id, at)))
                    .at(Spot::Words(at..at + object.len_utf8())),
            );
        }
    }
}

/// A block's marks in the order their words stand.
fn marks_of(editor: &Editor, block: BlockId) -> Vec<Mark> {
    let mut marks = editor.margin.marks(block.0);
    marks.sort_by_key(|mark| mark.range.start);
    marks
}

/// The reader's underlines and the writer's highlights and comments on a block's words, a
/// button each after the block: "Fallacy, appeal to motive: the quoted words".
fn mark_buttons(block: BlockId, text: &RichText, editor: &Editor, out: &mut Vec<Spoken>) {
    for (at, mark) in marks_of(editor, block).into_iter().enumerate() {
        // As painted: a mark whose words have changed is not drawn.
        if text.text.get(mark.range.clone()) != Some(mark.quote.as_str()) {
            continue;
        }
        let quote = words_in(text, mark.range.clone());
        let Some(told) = editor.margin.told.get(&mark.ann) else {
            continue;
        };
        let node = labelled(Role::Button, format!("{told}: {quote}"));
        out.push(
            Spoken::new(block, Part::Mark(at), node)
                .on(Action::Click, Press::Mark(block, at))
                .at(Spot::Words(mark.range)),
        );
    }
}

/// The words a table cell holds, its blocks run together.
fn cell_words(cell: &TableCell) -> String {
    let words: Vec<String> = cell
        .blocks
        .iter()
        .map(|b| words(&b.text))
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

/// The words over column `column`: those of the lowest header cell that stands over it.
fn column_header(table: &Table, column: usize) -> Option<String> {
    let mut headers = table.rows.iter().take(table.header_rows).rev();
    headers
        .find_map(|row| {
            row.iter()
                .enumerate()
                .take(column + 1)
                .find(|(at, cell)| !cell.is_covered() && at + cell.colspan as usize > column)
        })
        .map(|(_, cell)| cell_words(cell))
        .filter(|words| !words.is_empty())
}

/// A cell, called by its column and, when it holds lines of words and no more, by those too:
/// "Price: 12".
fn cell_node(
    table: &Table,
    id: BlockId,
    (row, column): (usize, usize),
    cell: &TableCell,
    inside: At<'_>,
) -> Spoken {
    // Placed by its first block, so that it is that block a reader has scrolled into view.
    let first = cell.blocks.first().map_or(id, |b| b.id);
    let header = (row >= table.header_rows)
        .then(|| column_header(table, column))
        .flatten();
    let plain = cell
        .blocks
        .iter()
        .all(|b| matches!(b.kind, BlockKind::Text) && b.children.is_empty());
    let name = if plain {
        let words = cell_words(cell);
        let words = if words.is_empty() {
            "empty".to_owned()
        } else {
            words
        };
        match header {
            Some(header) => format!("{header}: {words}"),
            None => words,
        }
    } else {
        header.unwrap_or_else(|| "cell".to_owned())
    };
    let mut spoken = Spoken::new(first, Part::Cell(row, column), labelled(Role::Cell, name));
    if plain {
        spoken = spoken.on(Action::Click, Press::Caret(first));
        for b in &cell.blocks {
            pressable_words(b, &mut spoken.children);
            mark_buttons(b.id, &b.text, inside.editor, &mut spoken.children);
        }
    } else {
        walk(&cell.blocks, inside, &mut spoken.children);
    }
    spoken
}

/// "1 row", "3 rows".
fn counted(n: usize, what: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {what}{s}")
}

/// A file's card: called by what it shows, with the buttons drawn on it under it.
fn file_card(id: BlockId, file: &FileBlock, editor: &Editor) -> Spoken {
    let path = super::file::local_path(file);
    let size = path.as_ref().and_then(|p| editor.file.size(p));
    let preview = (file.view == FileView::Preview && size.is_some())
        .then(|| super::file::preview_of(&file.name))
        .flatten()
        .zip(path.as_deref());
    let kind = super::file::kind_of(&file.name);
    let name = match (&preview, size) {
        (Some(_), _) => file.name.clone(),
        (None, Some(size)) => format!("{}, {}", file.name, super::file::format_size(size)),
        (None, None) => format!("{}, {}", file.name, tr("文件不存在", "File not found")),
    };
    let mut node = labelled(Role::Button, name);
    node.set_role_description("file");
    let mut card = Spoken::new(id, Part::Main, node).on(Action::Click, Press::File(id));
    let mut button = |at: usize, name: &str, press: Press, spot: Spot| {
        let node = labelled(Role::Button, name);
        card.children.push(
            Spoken::new(id, Part::Button(at), node)
                .on(Action::Click, press)
                .at(spot),
        );
    };
    match preview {
        Some((super::file::Kind::Audio, path)) => {
            let playing = editor.file.playing(path);
            let play = if playing {
                tr("暂停", "Pause")
            } else {
                tr("播放", "Play")
            };
            button(0, play, Press::Play(id), Spot::Left);
            let mute = if editor.file.muted {
                tr("取消静音", "Unmute")
            } else {
                tr("静音", "Mute")
            };
            button(1, mute, Press::Mute, Spot::Right);
        }
        Some((super::file::Kind::Video, _)) if super::file::opens_outside() => {
            button(0, tr("播放", "Play"), Press::Open(id), Spot::Block);
        }
        None if super::file::opens_outside() => {
            let av = matches!(kind, super::file::Kind::Video | super::file::Kind::Audio);
            let name = if av {
                tr("播放", "Play")
            } else {
                tr("预览", "Preview")
            };
            button(0, name, Press::Open(id), Spot::Right);
        }
        _ => {}
    }
    card
}

/// The list of the pages beside this one: its heading, and a link a page.
fn page_list(id: BlockId, editor: &Editor) -> Spoken {
    let mut node = labelled(Role::Group, display_title(&editor.core.doc.title.text));
    node.set_role_description("page list");
    let mut list = Spoken::new(id, Part::Main, node);
    let pages = &editor.sub_pages;
    if pages.is_empty() {
        let none = tr("此文件夹中没有其他文档", "No other notes in this folder");
        list.children
            .push(Spoken::new(id, Part::Extra, words_node(none)));
    }
    for (at, page) in pages.iter().enumerate() {
        let node = labelled(Role::Link, display_title(&page.title));
        list.children.push(
            Spoken::new(id, Part::Page(at), node)
                .on(Action::Click, Press::Page(at))
                .at(Spot::Line(at, pages.len())),
        );
    }
    list
}

fn walk(list: &[Block], at: At<'_>, out: &mut Vec<Spoken>) {
    let mut hide_below = None;
    let mut run = Run::default();
    for (i, b) in list.iter().enumerate() {
        if folded_away(&mut hide_below, b) {
            continue;
        }
        if b.kind.is_list() {
            let kind = std::mem::discriminant(&b.kind);
            if i >= run.end {
                run.start = i;
                run.end = i + list[i..]
                    .iter()
                    .take_while(|s| std::mem::discriminant(&s.kind) == kind)
                    .count();
                run.number = 0;
            }
            if let BlockKind::Ordered { seq } = b.kind {
                run.number = seq.unwrap_or(run.number.saturating_add(1));
            }
        }
        block(b, run, i, at, out);
    }
}

fn block(b: &Block, run: Run, index: usize, at: At<'_>, out: &mut Vec<Spoken>) {
    let id = b.id;
    let text = words(&b.text);
    let has_children = !b.children.is_empty() && b.kind.nests();
    let folds = !at.fixed
        && (matches!(b.kind, BlockKind::Heading { .. })
            || has_children
            || (b.folded && b.kind.is_list()));
    let folded = b.folded && b.kind.nests();
    let caret = if folded {
        Press::Fold(id)
    } else {
        Press::Caret(id)
    };
    // What a fold adds to the way a block is called, and to what can be asked of it.
    let fold_word = if folded { ", folded" } else { "" };
    let foldable = |spoken: Spoken| {
        if !folds {
            return spoken;
        }
        let mut spoken = spoken.on(
            if folded {
                Action::Expand
            } else {
                Action::Collapse
            },
            Press::Fold(id),
        );
        spoken.node.set_expanded(!folded);
        spoken
    };
    match &b.kind {
        // A plain paragraph with others indented under it is a toggle.
        BlockKind::Text if has_children && folds => {
            let mut node = words_node(text);
            node.set_role_description(if folded {
                "toggle, folded"
            } else {
                "toggle, open"
            });
            let mut spoken = Spoken::new(id, Part::Main, node).on(Action::Click, Press::Fold(id));
            pressable_words(b, &mut spoken.children);
            out.push(foldable(spoken));
        }
        BlockKind::Text => {
            let empty = text.is_empty();
            let mut spoken = Spoken::new(id, Part::Main, words_node(text)).on(Action::Click, caret);
            pressable_words(b, &mut spoken.children);
            // An empty line has nothing to say.
            if !empty || !spoken.children.is_empty() {
                out.push(spoken);
            }
        }
        BlockKind::Heading { level, .. } => {
            let text = match at.orders.get(&id) {
                Some(order) => format!("{order} {text}"),
                None => text,
            };
            let mut node = labelled(Role::Heading, text);
            node.set_level(usize::from((*level).max(1) - 1));
            node.set_role_description(format!("heading level {level}{fold_word}"));
            let mut spoken = Spoken::new(id, Part::Main, node).on(Action::Click, caret);
            pressable_words(b, &mut spoken.children);
            out.push(foldable(spoken));
        }
        BlockKind::Bullet | BlockKind::Ordered { .. } => {
            let (place, size) = (index - run.start, run.end - run.start);
            let marker = match b.kind {
                BlockKind::Ordered { .. } => {
                    let marker = core::ordered_marker(run.number, at.depth);
                    format!("item {}", marker.trim_end_matches('.'))
                }
                _ => "bullet".to_owned(),
            };
            let mut called = format!("{marker}, {} of {size}", place + 1);
            if at.depth > 0 {
                called.push_str(&format!(", level {}", at.depth + 1));
            }
            called.push_str(fold_word);
            let mut node = labelled(Role::ListItem, text);
            node.set_level(at.depth);
            node.set_position_in_set(place);
            node.set_role_description(called);
            let mut spoken = Spoken::new(id, Part::Main, node).on(Action::Click, caret);
            pressable_words(b, &mut spoken.children);
            out.push(foldable(spoken));
        }
        BlockKind::Todo { done } => {
            let mut node = labelled(Role::CheckBox, text);
            node.set_toggled(if *done { Toggled::True } else { Toggled::False });
            if folded {
                node.set_role_description("checkbox, folded");
            }
            // The press ticks, as the box does; a folded one is opened by asking to expand it.
            let mut spoken = Spoken::new(id, Part::Main, node).on(Action::Click, Press::Tick(id));
            pressable_words(b, &mut spoken.children);
            out.push(foldable(spoken));
        }
        BlockKind::Code { lang, caption, .. } => {
            let lang = if lang.is_empty() { "plain text" } else { lang };
            let value = if b.folded {
                "folded code".to_owned()
            } else {
                text
            };
            let mut node = words_node(value);
            let folded = if b.folded { ", folded" } else { "" };
            node.set_role_description(format!("code, {lang}{folded}"));
            out.push(Spoken::new(id, Part::Main, node).on(Action::Click, Press::Caret(id)));
            if let Some(caption) = caption.as_ref().filter(|c| !c.is_empty()) {
                out.push(Spoken::new(id, Part::Extra, words_node(caption.clone())));
            }
        }
        BlockKind::Quote => {
            let mut spoken = Spoken::new(id, Part::Main, labelled(Role::Blockquote, "quote"));
            walk(&b.children, At { depth: 0, ..at }, &mut spoken.children);
            out.push(spoken);
        }
        BlockKind::Callout { .. } => {
            let name = match (b.is_toggle(), b.is_folded()) {
                (false, _) => "callout",
                (true, false) => "toggle, open",
                (true, true) => "toggle, folded",
            };
            let mut spoken = Spoken::new(id, Part::Main, labelled(Role::Group, name));
            if b.is_toggle() {
                let turn = if b.is_folded() {
                    Action::Expand
                } else {
                    Action::Collapse
                };
                spoken = spoken
                    .on(Action::Click, Press::Toggle(id))
                    .on(turn, Press::Toggle(id));
                spoken.node.set_expanded(!b.is_folded());
            }
            let inside = At {
                depth: 0,
                fixed: true,
                ..at
            };
            // A folded toggle shows its first line alone, and reads the same.
            walk(&shown_in_callout(b), inside, &mut spoken.children);
            out.push(spoken);
        }
        BlockKind::Image { caption, .. } => {
            let name = match caption.as_deref().filter(|c| !c.is_empty()) {
                Some(caption) => format!("picture, {caption}"),
                None => "picture, no description".to_owned(),
            };
            let node = labelled(Role::Image, name);
            out.push(Spoken::new(id, Part::Main, node).on(Action::Click, Press::Picture(id)));
        }
        BlockKind::Table(table) => {
            let inside = At {
                depth: 0,
                fixed: true,
                ..at
            };
            // The caption stands above the table.
            if let Some(caption) = table.caption.as_ref().filter(|c| !c.is_empty()) {
                out.push(Spoken::new(id, Part::Extra, words_node(caption.clone())));
            }
            let columns = table.rows.first().map_or(0, Vec::len);
            let name = format!(
                "table, {}, {}",
                counted(table.rows.len(), "row"),
                counted(columns, "column")
            );
            let mut spoken = Spoken::new(id, Part::Main, labelled(Role::Table, name));
            for (row, cells) in table.rows.iter().enumerate() {
                let mut line = Spoken::new(id, Part::Row(row), Node::new(Role::Row));
                for (column, cell) in cells.iter().enumerate() {
                    // A slot under a merged cell has nothing of its own.
                    if !cell.is_covered() {
                        line.children
                            .push(cell_node(table, id, (row, column), cell, inside));
                    }
                }
                spoken.children.push(line);
            }
            out.push(spoken);
        }
        BlockKind::Grid | BlockKind::Column { .. } => {
            walk(&b.children, At { depth: 0, ..at }, out);
        }
        BlockKind::Divider => {
            let node = words_node("divider");
            out.push(Spoken::new(id, Part::Main, node).on(Action::Click, Press::Caret(id)));
        }
        BlockKind::SubPageList => out.push(page_list(id, at.editor)),
        BlockKind::Countdown(countdown) => {
            let left = countdown.remaining(crate::time::now_ms());
            let parts = [left / 86_400, left / 3600 % 24, left / 60 % 60, left % 60];
            let shown: Vec<String> = parts
                .iter()
                .zip(super::countdown::units())
                .map(|(n, unit)| format!("{n:02} {unit}"))
                .collect();
            let node = words_node(format!("countdown, {}", shown.join(" ")));
            out.push(Spoken::new(id, Part::Main, node).on(Action::Click, Press::Caret(id)));
        }
        BlockKind::File(file) => out.push(file_card(id, file, at.editor)),
        // A sync clash's markers are never shown.
        BlockKind::Raw { xml, .. } if clash_token(xml).is_some() => {}
        BlockKind::Raw { tag, .. } => {
            let node = words_node(raw_note(tag));
            out.push(Spoken::new(id, Part::Main, node).on(Action::Click, Press::Caret(id)));
        }
    }
    mark_buttons(id, &b.text, at.editor, out);
    if has_children {
        let inside = At {
            depth: at.depth + 1,
            ..at
        };
        walk(shown_children(b), inside, out);
    }
}

/// Where the blocks are, to place their nodes by.
struct Places {
    /// The window y of the note's top: above the window once it has scrolled.
    top: Pixels,
    rows: Vec<(Pixels, Pixels)>,
    /// The page's row each block of its own row is in.
    row_of: FxHashMap<BlockId, usize>,
    /// The text column, for a block the page has not drawn.
    left: Pixels,
    width: Pixels,
    scale: f32,
}

impl Places {
    fn rect(&self, left: Pixels, top: Pixels, width: Pixels, height: Pixels) -> Rect {
        let scaled = |v: Pixels| f64::from(f32::from(v) * self.scale);
        Rect {
            x0: scaled(left),
            y0: scaled(top),
            x1: scaled(left + width),
            y1: scaled(top + height),
        }
    }
}

impl Editor {
    fn places(&self, scale: f32) -> Places {
        let view = self.page.viewport_bounds();
        let rows = self.page.row_spans();
        let drawn = self.page.drawn_top();
        let end = rows.last().map_or(px(0.), |&(top, height)| top + height);
        let above = rows.get(drawn.item_ix).map_or(end, |row| row.0) + drawn.offset_in_item;
        let mut row_of = FxHashMap::default();
        row_of.insert(TITLE, 0);
        for (ix, item) in self.items.iter().enumerate() {
            if let Item::Block { path, .. } = item
                && let Some(id) = block_at_path(&self.core.doc, path)
            {
                row_of.insert(id, ix);
            }
        }
        Places {
            top: view.top() - above,
            rows,
            row_of,
            left: view.left() + px(self.layout.ml),
            width: px(self.layout.content),
            scale,
        }
    }

    /// Where the page drew `block`, in the window.
    fn drawn_bounds(&self, block: BlockId) -> Option<Bounds<Pixels>> {
        let drawn = self.block_bounds.borrow().get(&block).copied();
        drawn.or_else(|| self.cache.borrow().get(&block).map(|layout| layout.bounds))
    }

    /// Where in the window a node stands, given where its block was drawn.
    fn spot_bounds(&self, block: BlockId, spot: &Spot, all: Bounds<Pixels>) -> Bounds<Pixels> {
        /// A card's button, and a page list's heading.
        const BUTTON: Pixels = px(56.);
        const HEADING: Pixels = px(36.);
        match spot {
            Spot::Block => all,
            Spot::Words(range) => self
                .cache
                .borrow()
                .get(&block)
                .and_then(|layout| layout.rects_for(range.clone()).first().copied())
                .unwrap_or(all),
            Spot::Left => Bounds::new(
                all.origin,
                size(BUTTON.min(all.size.width), all.size.height),
            ),
            Spot::Right => {
                let width = BUTTON.min(all.size.width);
                Bounds::new(
                    point(all.right() - width, all.top()),
                    size(width, all.size.height),
                )
            }
            Spot::Line(at, of) => {
                let height = (all.size.height - HEADING).max(px(0.)) / *of as f32;
                Bounds::new(
                    point(all.left(), all.top() + HEADING + height * *at as f32),
                    size(all.size.width, height),
                )
            }
        }
    }

    /// Gives every node its place, and lets a reader ask for it to be scrolled into view.
    /// `around` is the row of the block the nodes stand in.
    fn place(&self, spoken: &mut [Spoken], places: &Places, around: usize) {
        for s in spoken {
            let row = places.row_of.get(&s.block).copied().unwrap_or(around);
            let drawn = self.drawn_bounds(s.block);
            let rect = match drawn.map(|b| self.spot_bounds(s.block, &s.spot, b)) {
                Some(b) => places.rect(b.left(), b.top() - places.top, b.size.width, b.size.height),
                None => {
                    let (top, height) = places.rows.get(row).copied().unwrap_or_default();
                    places.rect(places.left, top, places.width, height)
                }
            };
            s.node.set_bounds(rect);
            s.node.add_action(Action::ScrollIntoView);
            s.press.push((Action::ScrollIntoView, Press::Show(s.block)));
            self.place(&mut s.children, places, row);
        }
    }

    /// The title and the blocks as a screen reader reads them, placed, under the node that
    /// carries the scroll offset.
    fn spoken(&self, scale: f32) -> Spoken {
        #[cfg(test)]
        BUILT.set(BUILT.get() + 1);
        let title = words(&self.core.doc.title);
        // An empty title says what it shows.
        let title = if title.is_empty() {
            crate::settings::text("请输入标题").to_string()
        } else {
            title
        };
        let mut node = labelled(Role::Heading, title);
        node.set_level(0);
        node.set_role_description("title");
        let title = Spoken::new(TITLE, Part::Main, node).on(Action::Click, Press::Caret(TITLE));
        let mut out = vec![title];
        mark_buttons(TITLE, &self.core.doc.title, self, &mut out);
        let orders = core::heading_orders(&self.core.doc.blocks);
        let at = At {
            depth: 0,
            fixed: false,
            orders: &orders,
            editor: self,
        };
        walk(&self.core.doc.blocks, at, &mut out);
        let places = self.places(scale);
        self.place(&mut out, &places, 0);
        let mut scrolled = Node::new(Role::GenericContainer);
        let down = f64::from(f32::from(places.top) * scale);
        scrolled.set_transform(Affine::translate(Vec2::new(0., down)));
        let mut scrolled = Spoken::new(TITLE, Part::Scroll, scrolled);
        scrolled.children = out;
        scrolled
    }

    fn spoken_press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        match press {
            Press::Caret(id) => self.spoken_caret(id, window, cx),
            Press::Tick(id) => self.press_todo(id, window, cx),
            Press::Fold(id) => self.press_fold(id, window, cx),
            Press::Toggle(id) => self.press_toggle(id, window, cx),
            // As a click: the first one selects a card, the next opens what it holds.
            Press::File(id) => {
                let active = self.active_file(self.focus.is_focused(window)) == Some(id);
                if self.read_only || active {
                    self.spoken_open(id, cx);
                } else {
                    self.spoken_caret(id, window, cx);
                }
            }
            Press::Picture(id) => {
                if self.image_active(id, self.focus.is_focused(window)) {
                    self.open_lightbox(id, window, cx);
                } else {
                    self.spoken_caret(id, window, cx);
                }
            }
            Press::Link(at) => {
                let link = self
                    .core
                    .text_of(at.block)
                    .and_then(|t| link_at(t, at.offset));
                if let Some((_, url)) = link {
                    self.follow_link(url, cx);
                }
            }
            Press::Inline(at) => self.press_inline(at, cx),
            Press::Open(id) => {
                if let Some(BlockKind::File(file)) = self.core.kind_of(id) {
                    let path = super::file::local_path(file);
                    self.preview_file(path.as_deref(), cx);
                }
            }
            Press::Play(id) => self.toggle_audio(id, cx),
            Press::Mute => self.toggle_mute(cx),
            Press::Page(at) => {
                if let Some(page) = self.sub_pages.get(at) {
                    cx.emit(EditorEvent::OpenDoc(page.id.clone()));
                }
            }
            Press::Mark(block, at) => {
                if let Some(mark) = marks_of(self, block).into_iter().nth(at) {
                    cx.emit(EditorEvent::MarginSelect(Some(mark.ann)));
                }
            }
            Press::Show(id) => {
                let view = self.page.viewport_bounds();
                // All of it on screen, or so tall that it fills the screen.
                let shown = self.drawn_bounds(id).is_some_and(|b| {
                    (b.top() >= view.top() && b.bottom() <= view.bottom())
                        || (b.top() <= view.top() && b.bottom() >= view.bottom())
                });
                if !shown {
                    self.reveal_block(id, cx);
                }
            }
        }
    }

    fn spoken_caret(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.set_caret(Pos::new(id, 0), false);
        self.changed(window, cx);
    }

    fn spoken_open(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if let Some(BlockKind::File(file)) = self.core.kind_of(id) {
            let path = super::file::local_path(file);
            self.open_file(path.as_deref(), cx);
        }
    }
}

/// The element the note's nodes hang from. It draws nothing, takes no press, and stands after
/// the page so that the rows are laid out by the time it is.
pub(super) struct NoteTree {
    editor: Entity<Editor>,
}

impl NoteTree {
    pub(super) fn new(editor: Entity<Editor>) -> Self {
        Self { editor }
    }
}

impl Element for NoteTree {
    type RequestLayoutState = ();
    type PrepaintState = [Spoken; 1];

    fn id(&self) -> Option<ElementId> {
        Some("note-tree".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Document)
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> [Spoken; 1] {
        [self.editor.read(cx).spoken(window.scale_factor())]
    }

    fn a11y_synthetic_children(
        &mut self,
        spoken: &mut [Spoken; 1],
        builder: &mut A11ySubtreeBuilder,
    ) {
        fn push(spoken: &mut [Spoken], builder: &mut A11ySubtreeBuilder) {
            for s in spoken {
                let node = std::mem::replace(&mut s.node, Node::new(Role::Unknown));
                if builder.push_node(s.id, node) {
                    push(&mut s.children, builder);
                    builder.pop_node();
                }
            }
        }
        push(spoken, builder);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        spoken: &mut [Spoken; 1],
        window: &mut Window,
        _cx: &mut App,
    ) {
        fn listen(spoken: &[Spoken], editor: &Entity<Editor>, window: &mut Window) {
            for s in spoken {
                for &(action, press) in &s.press {
                    let editor = editor.clone();
                    window.on_a11y_action(s.id, action, move |_, window, cx| {
                        editor.update(cx, |e, cx| e.spoken_press(press, window, cx));
                    });
                }
                listen(&s.children, editor, window);
            }
        }
        listen(spoken, &self.editor, window);
    }
}
