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
use super::render::{Item, block_at_path, folded_away, shown_children, shown_in_callout};
use super::view::Editor;
use crate::model::*;
use gpui::accesskit::{Action, Affine, Node, NodeId, Rect, Role, Toggled, Vec2};
use gpui::*;
use rustc_hash::FxHashMap;
use std::hash::{Hash, Hasher};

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
    /// Scrolls the block into view, the caret left where it is.
    Show(BlockId),
}

/// One node and the nodes under it.
pub(super) struct Spoken {
    id: NodeId,
    block: BlockId,
    node: Node,
    press: Vec<(Action, Press)>,
    children: Vec<Spoken>,
}

fn node_id(block: BlockId, part: u8) -> NodeId {
    let mut hasher = std::hash::DefaultHasher::default();
    ("note-tree", block.0, part).hash(&mut hasher);
    NodeId(hasher.finish())
}

impl Spoken {
    fn new(block: BlockId, part: u8, node: Node) -> Self {
        Self {
            id: node_id(block, part),
            block,
            node,
            press: vec![],
            children: vec![],
        }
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
/// place, an equation as its LaTeX.
fn words(text: &RichText) -> String {
    if !text.text.contains('\u{fffc}') {
        return text.text.clone();
    }
    let mut out = String::with_capacity(text.text.len());
    for (range, marks) in text.spans() {
        let part = &text.text[range];
        let Some(inline) = marks.inline.as_ref() else {
            out.push_str(&part.replace('\u{fffc}', ""));
            continue;
        };
        let shown = match &inline.kind {
            InlineKind::Equation(source) => source.clone(),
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
            out.push(foldable(
                Spoken::new(id, 0, node).on(Action::Click, Press::Fold(id)),
            ));
        }
        BlockKind::Text => {
            // An empty line has nothing to say.
            if !text.is_empty() {
                out.push(Spoken::new(id, 0, words_node(text)).on(Action::Click, caret));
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
            out.push(foldable(Spoken::new(id, 0, node).on(Action::Click, caret)));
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
            out.push(foldable(Spoken::new(id, 0, node).on(Action::Click, caret)));
        }
        BlockKind::Todo { done } => {
            let mut node = labelled(Role::CheckBox, text);
            node.set_toggled(if *done { Toggled::True } else { Toggled::False });
            if folded {
                node.set_role_description("checkbox, folded");
            }
            // The press ticks, as the box does; a folded one is opened by asking to expand it.
            out.push(foldable(
                Spoken::new(id, 0, node).on(Action::Click, Press::Tick(id)),
            ));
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
            out.push(Spoken::new(id, 0, node).on(Action::Click, Press::Caret(id)));
            if let Some(caption) = caption.as_ref().filter(|c| !c.is_empty()) {
                out.push(Spoken::new(id, 1, words_node(caption.clone())));
            }
        }
        BlockKind::Quote => {
            let mut spoken = Spoken::new(id, 0, labelled(Role::Blockquote, "quote"));
            walk(&b.children, At { depth: 0, ..at }, &mut spoken.children);
            out.push(spoken);
        }
        BlockKind::Callout { .. } => {
            let name = match (b.is_toggle(), b.is_folded()) {
                (false, _) => "callout",
                (true, false) => "toggle, open",
                (true, true) => "toggle, folded",
            };
            let mut spoken = Spoken::new(id, 0, labelled(Role::Group, name));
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
            out.push(Spoken::new(id, 0, labelled(Role::Image, name)));
        }
        BlockKind::Table(table) => {
            let inside = At {
                depth: 0,
                fixed: true,
                ..at
            };
            for cell in table.rows.iter().flatten() {
                walk(&cell.blocks, inside, out);
            }
            if let Some(caption) = table.caption.as_ref().filter(|c| !c.is_empty()) {
                out.push(Spoken::new(id, 1, words_node(caption.clone())));
            }
        }
        BlockKind::Grid | BlockKind::Column { .. } => {
            walk(&b.children, At { depth: 0, ..at }, out);
        }
        // Cards and dividers have no node yet: their rows keep the controls drawn in them.
        BlockKind::Divider
        | BlockKind::SubPageList
        | BlockKind::Countdown(_)
        | BlockKind::File(_)
        | BlockKind::Raw { .. } => {}
    }
    if has_children {
        let inside = At {
            depth: at.depth + 1,
            ..at
        };
        walk(shown_children(b), inside, out);
    }
}

/// Whether what `b`'s row draws is all that stands for some of its controls: a card the tree has
/// no node for.
pub(super) fn keeps_controls(b: &Block) -> bool {
    match &b.kind {
        BlockKind::SubPageList | BlockKind::Countdown(_) | BlockKind::File(_) => true,
        BlockKind::Table(table) => table
            .rows
            .iter()
            .flatten()
            .any(|cell| cell.blocks.iter().any(keeps_controls)),
        kind => kind.is_container() && b.children.iter().any(keeps_controls),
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

    /// Gives every node its place, and lets a reader ask for it to be scrolled into view.
    /// `around` is the row of the block the nodes stand in.
    fn place(&self, spoken: &mut [Spoken], places: &Places, around: usize) {
        for s in spoken {
            let row = places.row_of.get(&s.block).copied().unwrap_or(around);
            let rect = match self.drawn_bounds(s.block) {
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
        let mut out = vec![Spoken::new(TITLE, 0, node).on(Action::Click, Press::Caret(TITLE))];
        let orders = core::heading_orders(&self.core.doc.blocks);
        let at = At {
            depth: 0,
            fixed: false,
            orders: &orders,
        };
        walk(&self.core.doc.blocks, at, &mut out);
        let places = self.places(scale);
        self.place(&mut out, &places, 0);
        let mut scrolled = Node::new(Role::GenericContainer);
        let down = f64::from(f32::from(places.top) * scale);
        scrolled.set_transform(Affine::translate(Vec2::new(0., down)));
        let mut scrolled = Spoken::new(TITLE, 2, scrolled);
        scrolled.children = out;
        scrolled
    }

    fn spoken_press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        match press {
            Press::Caret(id) => {
                window.focus(&self.focus, cx);
                self.set_caret(Pos::new(id, 0), false);
                self.changed(window, cx);
            }
            Press::Tick(id) => self.press_todo(id, window, cx),
            Press::Fold(id) => self.press_fold(id, window, cx),
            Press::Toggle(id) => self.press_toggle(id, window, cx),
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
