//! Rendering of the document page: title, meta row and every block kind
//! (design-spec §2–§3). Floating panels are in `overlays.rs`.

use super::core::{self, Pos, TITLE, Unit};
use super::drag::{Flow, Shift};
use super::text::{RichTextElement, SharedLayoutCache, TextSpec};
use super::text_drag::HeldInk;
use super::view::ClashGroup;
use super::view::{BoundsMap, Editor, LabelWhich, Menu};
use crate::design::motion;
use crate::editor_theme::{self as theme, Theme, craft};
use crate::editor_ui::{TipExt, icon};
use crate::model::*;
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::{FxHashSet, FxHasher};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

/// Per-frame render context shared by all blocks.
pub(super) struct R<'a> {
    pub ed: &'a Editor,
    pub units: Rc<Vec<Unit>>,
    /// Equation numbers before each block that has equations.
    pub eqnos: Rc<HashMap<BlockId, u32>>,
    pub focused: bool,
    pub selected: Rc<HashSet<BlockId>>,
    pub targets: RefCell<Vec<BlockId>>,
    /// A block whose children are list rows of their own (not drawn inside it).
    pub flat: Option<BlockId>,
    pub cache: SharedLayoutCache,
    pub bounds: BoundsMap,
    /// Drawing the drag ghost: a static copy (no handle, selection or caret)
    /// laid out apart from the page.
    pub ghost: bool,
}

/// State computed once per frame and shared by every list item.
#[derive(Default)]
pub(super) struct Frame {
    /// `core.generation` that `units` / `eqnos` were computed at.
    generation: Option<u64>,
    /// `Editor::struct_gen` that `units` was computed at.
    struct_gen: Option<u64>,
    units: Rc<Vec<Unit>>,
    pub eqnos: Rc<HashMap<BlockId, u32>>,
    selected: Rc<HashSet<BlockId>>,
    /// The block selection `selected` was computed for.
    sel: Option<core::BlockSel>,
    focused: bool,
}

/// The item range whose distinct glyphs have been prepared in the window's atlas.
/// Event-driven: a scroll moves the range, nothing runs when the page is still.
#[derive(Default)]
pub(super) struct GlyphWarm {
    from: usize,
    to: usize,
    last: Option<web_time::Instant>,
}

/// One row of the virtualized page.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    /// Title and meta row.
    Header,
    /// A block (child indices from the top level) and the collapsed margin
    /// above it. The children of text, heading and list blocks get rows of
    /// their own, so a long nested list doesn't make one huge row.
    Block { path: Vec<usize>, gap: f32 },
    /// The click area below the last block.
    Below,
}

/// The block id at an `Item::Block` path (child indices from the top level).
pub(super) fn block_at_path(doc: &crate::model::Document, path: &[usize]) -> Option<BlockId> {
    let mut level = &doc.blocks;
    let mut id = None;
    for ix in path {
        let b = level.get(*ix)?;
        id = Some(b.id);
        level = &b.children;
    }
    id
}

/// How strong a paragraph stays that 专注模式 is not on (design: .4).
const FOCUS_INK: f32 = 0.4;

/// The page's paper over a row, at `alpha`. `clear` leaves those bytes of a block bare,
/// line by line where this frame laid them out.
fn veil(alpha: f32, clear: Option<(BlockId, Range<usize>)>, cache: SharedLayoutCache) -> Div {
    let paper = Theme::bg_body().opacity(alpha);
    let over = div()
        .absolute()
        .inset_0()
        .debug_selector(|| "paragraph-fog".into());
    let Some((id, words)) = clear else {
        return over.bg(paper);
    };
    let paint = move |row: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let lines = cache
            .borrow()
            .get(&id)
            .map(|l| l.rects_for(words.clone()))
            .unwrap_or_default();
        let mut cover = |left: Pixels, top: Pixels, right: Pixels, bottom: Pixels| {
            if right > left && bottom > top {
                let area = Bounds::from_corners(point(left, top), point(right, bottom));
                window.paint_quad(fill(area, paper));
            }
        };
        let mut y = row.top();
        for line in lines {
            let (top, bottom) = (line.top().max(y), line.bottom().min(row.bottom()));
            cover(row.left(), y, row.right(), top);
            cover(row.left(), top, line.left(), bottom);
            cover(line.right(), top, row.right(), bottom);
            y = bottom.max(y);
        }
        cover(row.left(), y, row.right(), row.bottom());
    };
    over.child(canvas(|_, _, _| (), paint).size_full())
}

/// What to bring into view once the frame is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reveal {
    /// The caret (or the block-selection head), kept 40px from the edges.
    Caret,
    /// A find hit, centred when it isn't comfortably visible.
    Find(Pos),
    /// A block, put 24px below the top.
    Block(BlockId),
    /// The caret's line back at this many px below the page's top (a zoom
    /// keeps the line being read where it was).
    At(f32),
}

/// `box-shadow: 0 0 0 1px` around a radius-8 bordered box. (A GPUI shadow
/// fills its whole rect, which shows through a box without a fill.)
fn outer_ring(color: Hsla) -> Div {
    div()
        .absolute()
        .top(px(-2.))
        .left(px(-2.))
        .right(px(-2.))
        .bottom(px(-2.))
        .rounded(px(9.))
        .border_1()
        .border_color(color)
}

#[cfg(test)]
thread_local! {
    /// The row shift each block was painted with this frame, keyed by block: a nested block
    /// (a table cell, a quote's, a list item's or a callout's text) must read its page row's
    /// shift, never a lookup of its own.
    static SPEC_SHIFTS: RefCell<HashMap<BlockId, f32>> = RefCell::new(HashMap::new());
}

#[cfg(test)]
thread_local! {
    /// Every row built since the last take: its block, how much of its ink is taken (0 is
    /// full) and whether some held words are left clear of that.
    static ROW_INK: RefCell<Vec<(BlockId, f32, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Tests: the rows built since the last call, in the order they were built.
#[cfg(test)]
pub(crate) fn take_row_ink() -> Vec<(BlockId, f32, bool)> {
    ROW_INK.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

/// Tests: the row shifts the last paint gave each block.
#[cfg(test)]
#[allow(dead_code, reason = "retained for the drag test helpers")]
pub(crate) fn take_spec_shifts() -> HashMap<BlockId, f32> {
    SPEC_SHIFTS.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

impl Editor {
    /// A press on a to-do's box.
    pub(super) fn press_todo(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.core.toggle_todo(id);
        self.changed_preserving_viewport(window, cx);
    }

    /// A press on a block's fold button.
    pub(super) fn press_fold(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.fold_anim = Some((id, crate::clock::now()));
        self.press_any_fold(window, cx, |core| core.toggle_fold(id));
    }

    /// A press on a toggle's chevron.
    pub(super) fn press_toggle(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.press_any_fold(window, cx, |core| {
            core.toggle_callout(id);
        });
    }

    /// Every fold arrow: a word still being composed is committed where it was typed, then the
    /// fold, which takes a caret it would hide to its title line (`Core::leave_folds`).
    fn press_any_fold(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        fold: impl FnOnce(&mut core::Core),
    ) {
        self.unmark_text(window, cx);
        let selection = (self.core.sel, self.core.block_sel);
        fold(&mut self.core);
        self.keep_read_only_fold();
        if selection == (self.core.sel, self.core.block_sel) {
            self.changed_preserving_viewport(window, cx);
        } else {
            // The line the caret went to comes into view.
            self.changed(window, cx);
        }
    }

    /// A list item's mark (bullet dot, ordered number, task box). A page-root row reserves the
    /// mark column with a plain spacer and the page element paints this mark at the row's
    /// origin (phase 4).
    pub(super) fn list_marker(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        let id = b.id;
        let spec = self.spec_for_block(b, env);
        let rtl = b.align == crate::model::Align::Left
            && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or(""));
        let marker: AnyElement = match b.kind {
            // Drawn rather than typeset so the dot size (5.5) and its centring
            // on the line don't depend on how the font's bullet glyph renders.
            // Bullets: text-coloured dots (hollow on the second level).
            BlockKind::Bullet => {
                let c = theme::style()
                    .color("bullet.color")
                    .unwrap_or_else(Theme::text);
                let dot = div().size(px(5.)).flex_none();
                let dot = match env.depth % 3 {
                    0 => dot.rounded_full().bg(c),
                    1 => dot.rounded_full().border_1().border_color(c),
                    _ => dot.size(px(4.5)).rounded(px(1.)).bg(c),
                };
                div()
                    .w(px(18.))
                    .when(!rtl, |d| d.pl(px(5.)).mr(px(6.)))
                    .when(rtl, |d| d.pr(px(5.)).ml(px(6.)).justify_end())
                    .flex()
                    .child(dot)
                    .into_any_element()
            }
            BlockKind::Ordered { .. } => div()
                .id(("ordered-number", id.0))
                .a11y_bare()
                .rounded(px(3.))
                .cursor_default()
                .hover(|s| s.bg(Theme::fill_hover()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if !e.read_only {
                            e.open_ordered_number(id, env.depth, ev.position, window, cx);
                        }
                    }),
                )
                .min_w(px(18.))
                .px(px(1.))
                .when(!rtl, |d| d.mr(px(6.)))
                .when(rtl, |d| d.ml(px(6.)))
                .whitespace_nowrap()
                .font_family(theme::DOC_UI_FONT)
                .text_size(px(spec.size))
                .text_color(
                    theme::style()
                        .color("number.color")
                        .unwrap_or_else(Theme::text),
                )
                .child(core::ordered_marker(
                    core::ordered_number(siblings, idx),
                    env.depth,
                ))
                .into_any_element(),
            _ => {
                // The task box: a rounded square, hairline grey open,
                // accent-filled with a white check when done.
                let done = matches!(b.kind, BlockKind::Todo { done: true });
                let st = theme::style();
                let (box_size, fill) = (
                    st.num("task.size"),
                    st.color("task.checked").unwrap_or_else(Theme::primary),
                );
                let check = st.color("task.check").unwrap_or_else(gpui::white);
                div()
                    .id(("todo", id.0))
                    .a11y_bare()
                    .size(px(box_size))
                    .when(!rtl, |d| d.mr(px(8.)))
                    .when(rtl, |d| d.ml(px(8.)))
                    .rounded(px(st.num("task.radius")))
                    .border_1()
                    .when(!done, |d| {
                        d.border_color(crate::theme::lift(Theme::todo_box(), 3.))
                            .bg(crate::theme::raised(Theme::bg_body()))
                            .hover(|s| s.border_color(Theme::primary()))
                    })
                    .when(done, |d| d.border_color(fill).bg(fill))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_default()
                    .when(done, |d| {
                        d.child(icon("todo-check", (box_size * 13. / 17.).round(), check))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.press_todo(id, window, cx);
                        }),
                    )
                    .into_any_element()
            }
        };
        marker
    }

    /// Phase 4: the decorations the page element hosts itself, at a page row's origin.
    /// Returns `(offset from the row's top-left, size, element)`: a page-root block's fold
    /// button today; the row builder leaves it out for `env.root`.
    pub(crate) fn page_decorations(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<super::page::Decoration> {
        let focused = self.has_keys(window, cx);
        self.with_held(|e| e.row_decorations(ix, focused, cx))
    }

    fn row_decorations(
        &mut self,
        ix: usize,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Vec<super::page::Decoration> {
        use super::page::Decoration;
        let Some(Item::Block { path, gap }) = self.items.get(ix) else {
            return vec![];
        };
        let gap = px(*gap);
        let [bi] = path.as_slice() else {
            return vec![];
        };
        let Some(b) = self.core.doc.blocks.get(*bi) else {
            return vec![];
        };
        let row_shift = {
            let rows = self.paint_gap_rows.borrow();
            self.text_reflow_shift_at(ix, &rows)
        }
        .map_or(px(0.), |((_, dy), _)| px(dy));
        let env = Env {
            depth: 0,
            width: self.layout.content,
            row_shift: f32::from(row_shift),
            ..TOP
        };
        let mut out = vec![];
        // A page-root list item's mark: the row keeps an invisible copy for the layout, the
        // page paints the visible one at the row's origin, centred on the first line.
        if matches!(
            b.kind,
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }
        ) && !crate::settings::feishu()
        {
            let marker = self.list_marker(b, &self.core.doc.blocks, *bi, env, cx);
            let rtl = b.align == crate::model::Align::Left
                && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or(""));
            let trailing = match b.kind {
                BlockKind::Todo { .. } => px(8.),
                _ => px(6.),
            };
            out.push(Decoration::LineMark {
                left: px(self.layout.ml),
                right: px(self.layout.mr),
                gap,
                rtl,
                line_height: px(self.spec_for_block(b, env).line_height),
                trailing,
                shift: row_shift,
                el: marker,
            });
        }
        // The block menu's plus and grip: hover-only, centred on the block's first line.
        // The page hosts it at the row origin (the pane's left edge, above the block's
        // collapsed margin `gap`); the row pads left by `layout.ml` and down by `gap`, so
        // the offset shifts by both: the handle's own gutter offset (`handle_dx`) and
        // first-line centring then land it in the gutter, inside the pane, level with
        // the text — never over the sidebar, never floating in the margin above.
        if self.handle_block() == Some(b.id) {
            let first_line = match &b.kind {
                BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. } => self.spec_for_block(b, env).line_height,
                // Level with the toolbar row at the block top.
                BlockKind::Code { .. } => 32.,
                _ => 26.,
            };
            if let Some(el) = self.handle(b.id, first_line, cx) {
                out.push(Decoration::At {
                    offset: point(px(self.layout.ml), gap),
                    size: Size::default(),
                    shift: row_shift,
                    el,
                });
            }
        }
        // Last, so it lies over the handle where a narrow gutter holds both: a tap on the arrow
        // never opens the block menu.
        if let Some((left, top, w, h, el)) = self.fold_button_body(b, env, false, focused, cx) {
            out.push(Decoration::At {
                offset: point(px(self.layout.ml) + left, gap + top),
                size: size(w, h),
                shift: row_shift,
                el,
            });
        }
        out
    }

    /// `.fold-handler`: the element without placement, for the page element to host at a
    /// block's row (phase 4). Returns (left, top, width, height, element). Under a finger no
    /// pointer brings it, so the line that holds the caret has it, and its target is the gutter's
    /// width, up to 44, by 44.
    pub(super) fn fold_button_body(
        &self,
        b: &Block,
        env: Env,
        ghost: bool,
        focused: bool,
        cx: &mut Context<Editor>,
    ) -> Option<(Pixels, Pixels, Pixels, Pixels, AnyElement)> {
        if env.cell || env.in_callout || ghost || !self.core.can_fold(b.id) {
            return None;
        }
        let touch = crate::delu_mobile::touch_density();
        let under_caret = || {
            touch
                && focused
                && !self.read_only
                && !self.core.in_block_mode()
                && self.core.sel.head.block == b.id
                && self.core.hides_lines(b.id)
        };
        if !b.folded && self.handle_block() != Some(b.id) && !under_caret() {
            return None;
        }
        let line = self.spec_for_block(b, env).line_height;
        // Grid columns drop the padding; a quote's own children sit left of its bar.
        let (left, pad) = match self.core.parent_of(b.id).map(|p| &p.kind) {
            Some(BlockKind::Column { .. }) => (-20., 0.),
            Some(BlockKind::Quote) => (-34., 2.),
            _ => (-20., 2.),
        };
        let k = match self.fold_anim {
            Some((id, t0)) if id == b.id => (crate::clock::since(t0).as_secs_f32() / 0.2).min(1.),
            _ => 1.,
        };
        let eased = 1. - (1. - k).powi(3);
        let turn = if b.folded { eased } else { 1. - eased };
        let id = b.id;
        // The arrow is drawn where a pointer has it; under a finger only the box around it grows,
        // towards the pane's edge and never over the text.
        let (x, y, w, h) = if touch {
            let x = f32::min(left, -self.layout.ml.min(44.));
            (x, (line - 44.) / 2., -x, 44.)
        } else {
            (left, (line - 16.) / 2., 16. + pad, 16.)
        };
        let el = div()
            // A new id per state, so the open tooltip restarts with the new label.
            .id((if b.folded { "unfold" } else { "fold" }, id.0))
            .debug_selector(|| "fold-arrow".into())
            .a11y_bare()
            .group("fold-handler")
            .w(px(w))
            .h(px(h))
            .pl(px(left - x + pad))
            .flex()
            .items_center()
            .cursor_default()
            .child(
                icon("triangle-down", 16., Theme::icon())
                    .group_hover("fold-handler", |s| s.text_color(Theme::text()))
                    .with_transformation(Transformation::rotate(radians(
                        -std::f32::consts::FRAC_PI_2 * turn,
                    ))),
            )
            .tip_above(
                if b.folded {
                    crate::settings::text("展开")
                } else {
                    crate::settings::text("收起")
                },
                None,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.press_fold(id, window, cx);
                }),
            )
            .into_any_element();
        Some((px(x), px(y), px(w), px(h), el))
    }

    /// A toggle's chevron, where a callout's glyph sits: a button that says whether the toggle
    /// is open. It changes the view only; the file keeps the toggle's own sign.
    fn toggle_chevron(&self, b: &Block, top: Pixels, cx: &mut Context<Editor>) -> AnyElement {
        let folded = b.is_folded();
        let id = b.id;
        let turn = if folded {
            0.
        } else {
            std::f32::consts::FRAC_PI_2
        };
        div()
            .id(("toggle", id.0))
            .debug_selector(|| "toggle-chevron".into())
            // The toggle's node in the note tree says whether it is open, and flips it (a11y.rs).
            .a11y_bare()
            .flex_none()
            .size(px(24.))
            .mt(top)
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_default()
            .hover(|s| s.bg(Theme::fill_hover()))
            .when(crate::delu_mobile::touch_targets(), |d| {
                d.min_hit_area(size(px(44.), px(44.)))
            })
            .child(
                crate::design::icon("delu-tri", 16., Theme::icon())
                    .with_transformation(Transformation::rotate(radians(turn))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.press_toggle(id, window, cx);
                }),
            )
            .into_any_element()
    }

    /// The parent's `Shift` element moves a block by the live spring value,
    /// not its settled target. Unbend exactly that value in the layout cache.
    pub(super) fn spec_for_block(&self, b: &Block, env: Env) -> TextSpec {
        if crate::settings::feishu() {
            let mut spec = self.spec_for_feishu(b, env);
            spec.drag_shift = px(env.row_shift);
            #[cfg(test)]
            SPEC_SHIFTS.with(|m| m.borrow_mut().insert(b.id, f32::from(spec.drag_shift)));
            return spec;
        }

        let st = theme::style();
        let mut spec = TextSpec::body();
        if env.cell {
            spec.size = theme::doc_len(st.num("table.size"));
            spec.line_height = theme::doc_len(st.num("table.line-height"));
        }
        if let BlockKind::Heading { level, .. } = b.kind {
            let m = theme::heading_metrics(level);
            spec.size = m.size;
            spec.line_height = m.line_height;
            spec.weight = theme::heading_weight(level);
            if let Some(c) = theme::heading_color(level) {
                spec.color = c;
            }
            let f = theme::heading_font(level);
            if f != theme::body_font() {
                spec.font = Some(f);
            }
        }
        spec.dim_marks = env.quote;
        if env.quote {
            if let Some(c) = st.color("quote.color") {
                spec.color = c;
            }
            spec.italic = st.flag("quote.italic");
        }
        if let Some(c) = env.color {
            spec.color = c;
        }
        // design/mockup.html `.todo .prose`: 19 px on 1.55; done ones in ink-3, struck through
        if let BlockKind::Todo { done } = b.kind {
            spec.size = theme::doc_len(19.);
            spec.line_height = theme::doc_len(29.45);
            if done {
                spec.color = crate::delu_theme::color(crate::delu_theme::Token::Ink3);
                spec.strike_all = true;
            }
        }
        footnote_def_style(b, &mut spec, Theme::text_caption());
        spec.drag_shift = px(env.row_shift);
        #[cfg(test)]
        SPEC_SHIFTS.with(|m| m.borrow_mut().insert(b.id, f32::from(spec.drag_shift)));
        spec
    }
    pub(super) fn spec_for_feishu(&self, b: &Block, env: Env) -> TextSpec {
        // The feishu base only supplies defaults: whatever the theme sets wins, as on craft.
        let st = theme::style();
        let mut spec = TextSpec::body();
        if env.cell {
            spec.size = theme::doc_len(st.num("table.size"));
            spec.line_height = theme::doc_len(st.num("table.line-height"));
        }
        if let BlockKind::Heading { level, .. } = b.kind {
            let m = theme::heading_metrics(level);
            spec.size = m.size;
            spec.line_height = m.line_height;
            spec.weight = theme::heading_weight(level);
            spec.letter_spacing = spec.size * -0.02;
            if let Some(c) = theme::heading_color(level) {
                spec.color = c;
            }
            let f = theme::heading_font(level);
            if f != theme::body_font() {
                spec.font = Some(f);
            }
        }
        // design/mockup.html `.callout .prose`: 18.5 px on 27.75
        if env.in_callout && matches!(b.kind, BlockKind::Text) {
            spec.size = theme::doc_len(18.5);
            spec.line_height = theme::doc_len(27.75);
        }
        spec.dim_marks = env.quote;
        if env.quote {
            spec.italic = st.flag("quote.italic");
        }
        if let Some(c) = env.color {
            spec.color = c;
        }
        // design/mockup.html `.todo .prose`: 19 px on 1.55; done ones in ink-3, struck through
        if let BlockKind::Todo { done } = b.kind {
            spec.size = theme::doc_len(19.);
            spec.line_height = theme::doc_len(29.45);
            if done {
                spec.color = crate::delu_theme::color(crate::delu_theme::Token::Ink3);
                spec.strike_all = true;
            }
        }
        footnote_def_style(b, &mut spec, Theme::text_caption());
        spec
    }
    /// Fill and radius of selected blocks: `.block.hovered` while the handle
    /// menu is open, else `.selected-mask`.
    pub(super) fn block_tint(&self) -> (Hsla, f32) {
        if matches!(self.menu, Some(Menu::Block { .. } | Menu::Add { .. })) {
            (Theme::block_hover(), 8.)
        } else {
            (Theme::block_selected(), 6.)
        }
    }
}

/// What a callout shows inside: all of it, or for a folded toggle its first line alone.
pub(super) fn shown_in_callout(b: &Block) -> std::borrow::Cow<'_, [Block]> {
    use std::borrow::Cow;
    let Some(first) = b
        .children
        .first()
        .filter(|_| b.is_toggle() && b.is_folded())
    else {
        return Cow::Borrowed(&b.children);
    };
    if first.children.is_empty() {
        return Cow::Borrowed(&b.children[..1]);
    }
    let mut line = first.clone();
    if line.kind.has_text() {
        line.children.clear();
    }
    Cow::Owned(vec![line])
}

/// Text, heading and list blocks whose children are drawn as separate rows.
pub(super) fn flattens(b: &Block) -> bool {
    !b.children.is_empty() && !b.folded && b.kind.nests()
}

/// Changes whenever a block's subtree may lay out differently (its own row
/// only when its children are rows of their own).
///
/// Text is keyed by length only: the list re-measures every visible row each
/// frame anyway, so a same-length edit (⌘B on a whole paragraph) can at worst
/// leave an off-screen row's cached height stale until it scrolls into view.
/// Hashing the text itself costs ~3ms per keystroke on a 1M-character page
/// (73k blocks), measured with harness/perf/b1m.txt.
fn hash_block(b: &Block, orders: &rustc_hash::FxHashMap<BlockId, String>, h: &mut FxHasher) {
    b.id.hash(h);
    std::mem::discriminant(&b.kind).hash(h);
    b.text.text.len().hash(h);
    b.text.runs.len().hash(h);
    b.folded.hash(h);
    match &b.kind {
        BlockKind::Heading { level, .. } => (level, orders.get(&b.id)).hash(h),
        BlockKind::Code {
            wrap, show_code, ..
        } => (wrap, show_code).hash(h),
        BlockKind::Image {
            src,
            width,
            height,
            caption,
            crop,
            ..
        } => (
            src,
            width.map(f32::to_bits),
            height.map(f32::to_bits),
            caption.as_ref().map(String::len),
            crop.map(|c| c.map(f32::to_bits)),
        )
            .hash(h),
        BlockKind::Column { ratio } => ratio.to_bits().hash(h),
        BlockKind::File(f) => (&f.src, &f.name, f.view).hash(h),
        BlockKind::Table(t) => {
            t.col_widths.iter().for_each(|w| w.to_bits().hash(h));
            (
                t.header_rows,
                t.header_col,
                t.caption.as_ref().map(String::len),
            )
                .hash(h);
            for row in &t.rows {
                for cell in row {
                    (cell.colspan, cell.rowspan, &cell.bg, &cell.valign).hash(h);
                    cell.blocks.iter().for_each(|b| hash_block(b, orders, h));
                }
            }
        }
        _ => {}
    }
    b.children.len().hash(h);
    if !flattens(b) {
        b.children.iter().for_each(|c| hash_block(c, orders, h));
    }
}

/// Inherited per-subtree settings.
#[derive(Clone, Copy)]
pub(super) struct Env {
    /// List nesting depth (marker style cycles with it).
    pub depth: usize,
    /// Inside a table cell (14/22 text, no handles).
    pub cell: bool,
    /// Text color override from a quote or callout.
    pub color: Option<Hsla>,
    /// Inside a callout: its children show no handle of their own; hovering
    /// them targets the callout.
    pub in_callout: bool,
    /// A block of the page itself (not nested in another block).
    pub root: bool,
    /// Inside a grid column (no bottom margins).
    pub column: bool,
    /// Inside a quote (marks dimmed, see `TextSpec::dim_marks`).
    pub quote: bool,
    /// Width of the text column this subtree lays out in (0 in table cells).
    pub width: f32,
    /// The page row's paint shift while a text drag holds a gap (see `TextSpec::drag_shift`).
    /// Resolved once per page row and handed down: a table cell or a nested paragraph reads the
    /// row's own shift, never a lookup of its own, which answers "below the gap" for every block
    /// that is not a page row itself.
    pub row_shift: f32,
}

fn text_placeholder() -> &'static str {
    crate::settings::tr("输入“/”快速插入内容", "Type / to insert content")
}
/// 打字机模式 holds the caret's line this far down the page (0.5: the middle).
pub(super) const TYPEWRITER_LINE: f32 = 0.5;

pub(super) fn margins(b: &Block, env: Env) -> (f32, f32) {
    if env.cell {
        return (0., 0.);
    }
    let (mt, mb) = match &b.kind {
        BlockKind::Heading { level, .. } => {
            let m = theme::heading_metrics(*level);
            (m.mt, m.mb)
        }
        // Decorated blocks and code keep a little more air than text.
        BlockKind::Code { .. } => (16., 16.),
        // design/mockup.html `.row--box`: 20 above
        BlockKind::Callout { .. } => (17., 16.),
        // `.todo`: 6 between the items (the first one's 20 above is set in `visible_with_gaps`)
        BlockKind::Todo { .. } => (6., 6.),
        // `.table`: 12 above and below.
        BlockKind::Table(_) => {
            if crate::settings::feishu() {
                (29.5, 22.)
            } else {
                (16., 16.)
            }
        }
        // `.paragraph` padding: one block every 35pt.
        _ => (theme::block_gap(), theme::block_gap()),
    };
    // Grid columns: no bottom margins inside a column.
    (mt, if env.column { 0. } else { mb })
}

/// Whether a folded heading above `b` hides it: a folded heading hides what follows it up to the
/// next heading of the same or a higher level. `hide_below` is carried along one list.
pub(super) fn folded_away(hide_below: &mut Option<u8>, b: &Block) -> bool {
    if let Some(level) = *hide_below {
        match b.kind {
            BlockKind::Heading { level: l, .. } if l <= level => *hide_below = None,
            _ => return true,
        }
    }
    if let BlockKind::Heading { level, .. } = b.kind
        && b.folded
    {
        *hide_below = Some(level);
    }
    false
}

/// The children of `b` that are on the page: none under a fold.
pub(super) fn shown_children(b: &Block) -> &[Block] {
    if b.folded && b.kind.nests() {
        &[]
    } else {
        &b.children
    }
}

/// Indices of the blocks shown in `list`, each with the collapsed margin above it.
pub(super) fn visible_with_gaps(list: &[Block], env: Env) -> Vec<(usize, f32)> {
    let mut out = vec![];
    let mut prev_mb: Option<f32> = None;
    let mut prev_todo = false;
    let mut hide_below: Option<u8> = None;
    let mut prev_id: Option<u64> = None;
    for (i, b) in list.iter().enumerate() {
        if folded_away(&mut hide_below, b) {
            continue;
        }
        let (mt, mb) = margins(b, env);
        let gap = prev_mb.map(|p| p.max(mt)).unwrap_or(0.);
        // a to-do list: 20 above the first item, 6 between the items
        let gap = match (&b.kind, prev_todo, env.cell) {
            (BlockKind::Todo { .. }, true, false) => 6.,
            (BlockKind::Todo { .. }, false, false) if prev_mb.is_some() => gap.max(20.),
            _ => gap,
        };
        // a note open in the flow (phones and tablets) takes its room under the block it is about
        let gap = gap + prev_id.map_or(0., crate::delu_mobile::metrics::inflow_after);
        prev_id = Some(b.id.0);
        out.push((i, gap));
        prev_mb = Some(mb);
        prev_todo = matches!(b.kind, BlockKind::Todo { .. });
    }
    out
}

pub(super) fn record_bounds(id: BlockId, map: BoundsMap) -> impl IntoElement {
    canvas(
        move |b, _, _| {
            map.borrow_mut().insert(id, super::drag::undrawn(b));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The document-wide `katexEqnNo` counter at each block with equations.
pub(crate) fn equation_numbers(doc: &crate::model::Document) -> HashMap<BlockId, u32> {
    let mut out = HashMap::new();
    let mut n = 0;
    doc.for_each_block(|b| {
        if !b.text.text.contains('\u{fffc}') {
            return;
        }
        let mut here = 0;
        for (r, m) in b.text.spans() {
            if let Some(src) = m.inline.as_ref().and_then(crate::model::Inline::equation) {
                here += crate::editor::math::numbers_in(src) * (r.len() / 3) as u32;
            }
        }
        if here > 0 || n > 0 {
            out.insert(b.id, n);
        }
        n += here;
    });
    out
}

/// What stands for an element this version does not read, on the page and to a screen reader.
pub(super) fn raw_note(tag: &str) -> String {
    crate::localized_format!(
        "<{tag}> 本地版暂不支持编辑，已原样保留",
        "<{tag}> Editing is not supported; original content is preserved"
    )
    .to_string()
}

/// The debug name of a clash token line's raw XML, or `None` for other raw blocks.
pub(crate) fn clash_token(xml: &str) -> Option<&'static str> {
    match xml.trim() {
        delu_sync::CLASH_OPEN => Some("clash-token-open"),
        delu_sync::CLASH_ALSO => Some("clash-token-also"),
        delu_sync::CLASH_CLOSE => Some("clash-token-close"),
        _ => None,
    }
}

/// A malformed clash token drawn as plain mono text (its pair registered
/// nothing): visible so the breakage can be repaired by hand, with the
/// mono ligatures off so the characters stay literal.
fn clash_token_plain_div(xml: &str) -> AnyElement {
    div()
        .font_family(theme::MONO_FONT)
        .font_features(FontFeatures(std::sync::Arc::new(vec![
            ("calt".into(), 0),
            ("liga".into(), 0),
        ])))
        .text_size(px(11.))
        .line_height(px(20.))
        .text_color(Theme::text_caption())
        .child(xml.trim().to_string())
        .into_any_element()
}

/// The byte-range slice of a rich text, runs re-based (adjacent equal marks
/// merged). Ranges are token/sentence boundaries, always on char edges.
fn slice_rich(text: &RichText, range: std::ops::Range<usize>) -> RichText {
    let start = range.start.min(text.text.len());
    let end = range.end.min(text.text.len()).max(start);
    let mut runs: Vec<Run> = Vec::new();
    let mut pos = 0usize;
    for run in &text.runs {
        let run_end = pos + run.len;
        let lo = pos.max(start);
        let hi = run_end.min(end);
        if lo < hi {
            let len = hi - lo;
            match runs.last_mut() {
                Some(last) if last.marks == run.marks => last.len += len,
                _ => runs.push(Run {
                    len,
                    marks: run.marks.clone(),
                }),
            }
        }
        pos = run_end;
    }
    RichText {
        text: text.text.get(start..end).unwrap_or_default().to_string(),
        runs,
    }
}

/// `a` followed by `b` as one rich text (seam runs merged).
fn concat_rich(a: RichText, b: RichText) -> RichText {
    let mut text = a.text;
    text.push_str(&b.text);
    let mut runs = a.runs;
    for run in b.runs {
        match runs.last_mut() {
            Some(last) if last.marks == run.marks => last.len += run.len,
            _ => runs.push(run),
        }
    }
    RichText { text, runs }
}

impl R<'_> {
    /// A sentence-level clash inside one paragraph (mockup-sync-clash
    /// frame 3): this device's sentence stays in flow, the other sentence
    /// steps out under its label behind the margin line, then the paragraph
    /// carries on. While the caret is in the paragraph it renders whole
    /// (tokens and all) so editing keeps the editor's single-layout hit
    /// testing; the stepped-out segments paint under synthetic cache ids
    /// and never join hit testing.
    fn clash_sentence_el(
        &self,
        b: &Block,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> Option<AnyElement> {
        let segs = self.ed.clash_sentence.get(&b.id)?;
        if segs.is_empty() {
            return None;
        }
        let sel = self.ed.core.sel;
        if sel.head.block == b.id || sel.anchor.block == b.id {
            return None;
        }
        let text = &b.text;
        let spec = self.spec_for(b, env);
        let ink2 = crate::delu_theme::color(crate::delu_theme::Token::Ink2);
        let rule2 = crate::delu_theme::color(crate::delu_theme::Token::Rule2);
        let mut col = div().flex().flex_col().w_full();
        let mut cursor = 0usize;
        let mut seg_no = 0u64;
        let sanitize = |el: &mut RichTextElement, seg: u64| {
            let seg_id = BlockId(b.id.0 | (1u64 << 63) | seg);
            el.id = seg_id;
            el.cache_id = Some(seg_id);
            el.caret = None;
            el.selection = None;
            el.extra_selections.clear();
            el.extra_carets.clear();
            el.show_caret = false;
            el.found.clear();
            el.marks.clear();
            el.hidden = None;
            el.marked = None;
        };
        for seg in segs {
            let mine_first = self.ed.clash_info.mine_first_at(seg.ordinal);
            let (mine_r, other_r) = if mine_first {
                (seg.first_range.clone(), seg.second_range.clone())
            } else {
                (seg.second_range.clone(), seg.first_range.clone())
            };
            let proven = self.ed.clash_info.is_proven(seg.ordinal);
            if !proven {
                col = col.child(self.ed.clash_label_el(
                    seg.ordinal,
                    &[b.id],
                    LabelWhich::VersionA,
                    cx,
                ));
            }
            let lead = concat_rich(
                slice_rich(text, cursor..seg.pair_range.start),
                slice_rich(text, mine_r),
            );
            if !lead.text.is_empty() {
                if cursor == 0 {
                    col = col.child(self.text_el(b.id, &lead, spec.clone(), b.align, None, |_| {}));
                } else {
                    seg_no += 1;
                    let mut el = self.text_el_inner(b.id, &lead, spec.clone(), b.align, None);
                    sanitize(&mut el, seg_no);
                    col = col.child(el);
                }
            }
            let mut also = div()
                .mt(px(8.))
                .mb(px(8.))
                .ml(px(18.))
                .pl(px(14.))
                .border_l_2()
                .border_color(rule2)
                .flex()
                .flex_col()
                .w_full()
                .hover(|s| s.bg(Theme::fill_hover()))
                .child(self.ed.clash_label_el(
                    seg.ordinal,
                    &[b.id],
                    if proven {
                        LabelWhich::Other
                    } else {
                        LabelWhich::VersionB
                    },
                    cx,
                ));
            let other_seg = slice_rich(text, other_r);
            if !other_seg.text.is_empty() {
                let mut dim = spec.clone();
                dim.color = ink2;
                seg_no += 1;
                let mut el_b = self.text_el_inner(b.id, &other_seg, dim, b.align, None);
                sanitize(&mut el_b, seg_no);
                also = also.child(el_b);
            }
            col = col.child(also);
            cursor = seg.pair_range.end;
        }
        if cursor < text.text.len() {
            let tail = slice_rich(text, cursor..text.text.len());
            if !tail.text.is_empty() {
                seg_no += 1;
                let mut el_c = self.text_el_inner(b.id, &tail, spec, b.align, None);
                sanitize(&mut el_c, seg_no);
                col = col.child(el_c);
            }
        }
        Some(col.into_any_element())
    }

    /// Delegates to [`Editor::spec_for_block`]: the page's decoration layer needs the same
    /// look without an `R`.
    fn spec_for(&self, b: &Block, env: Env) -> TextSpec {
        self.ed.spec_for_block(b, env)
    }
    fn text_el_inner(
        &self,
        id: BlockId,
        text: &RichText,
        mut spec: TextSpec,
        align: Align,
        placeholder: Option<SharedString>,
    ) -> RichTextElement {
        let core = &self.ed.core;
        let bm = core.in_block_mode() || self.ghost;
        let sel = core.sel;
        // The same-block held frame: this element paints the drop's own text
        // under a synthetic cache key, while its stable companion keeps the
        // block's key for the slot hit test.
        let preview = if self.ghost {
            None
        } else {
            self.ed.text_drag_preview(id)
        };
        let doc_text = text.text.as_str();
        let text = preview.map_or(text, |p| &p.text);
        // The same-block preview is painted beside its stable layout, under a key
        // of its own; a held picture's rows are laid out under their blocks' keys.
        let same_block = self.ed.text_drag_same_block(id);
        spec.link_underline = !bm && self.focused && sel.head.block == id;
        // Vim's Visual covers the character under the caret, and the caret stays shown in it.
        let visual = !bm && self.ed.vim_in_visual();
        let covered = self.ed.text_drag_covers(id) || preview.is_some();
        let selection = if bm || covered {
            None
        } else if visual {
            self.ed.vim_visual_range_in(id, &self.units)
        } else if sel.is_collapsed() {
            None
        } else {
            core.range_in(id, &self.units)
        };
        let caret_here = !bm
            && !covered
            && core.cell_sel.is_none()
            && sel.head.block == id
            && (sel.is_collapsed() || visual);
        let extra_selections: Vec<Range<usize>> = if bm || covered {
            vec![]
        } else {
            core.extras()
                .iter()
                .filter_map(|s| core.range_in_selection(*s, id, &self.units))
                .filter(|r| !r.is_empty())
                .collect()
        };
        let extra_carets: Vec<usize> = if bm || covered {
            vec![]
        } else {
            core.extras()
                .iter()
                .filter(|s| s.head.block == id)
                .map(|s| s.head.offset)
                .collect()
        };
        let has_extra_carets = !extra_carets.is_empty();
        RichTextElement {
            id,
            text: text.clone(),
            spec,
            align,
            placeholder,
            placeholder_color: None,
            placeholder_dx: 0.,
            selection,
            extra_selections,
            caret: caret_here.then_some(sel.head.offset),
            extra_carets,
            caret_row_end: caret_here && self.ed.caret_row_end == Some((id, sel.head.offset)),
            marked: self
                .ed
                .marked
                .as_ref()
                .filter(|(b, _)| *b == id && !self.ghost)
                .map(|(_, r)| r.clone()),
            cache: self.cache.clone(),
            reflow: if self.ghost || preview.is_some() {
                None
            } else {
                self.ed.text_reflow_paint(id)
            },
            reflow_anim: if self.ghost || preview.is_some() {
                None
            } else {
                Some(self.ed.reflow.clone())
            },
            hidden: if self.ghost || preview.is_some() {
                None
            } else {
                self.ed.text_reflow_hidden(id)
            },
            travel: if id == TITLE && !self.ghost && preview.is_none() {
                self.ed.title_travel.clone()
            } else {
                None
            },
            cache_id: preview
                .filter(|_| same_block)
                .map(|_| super::text_drag::preview_cache_id(id)),
            paint_glyphs: true,
            place_equations: true,
            tint: preview.map_or(Vec::new(), |p| p.tints.clone()),
            preview_glide: if preview.is_some() {
                self.ed.text_drag_preview_glide(id)
            } else {
                None
            },
            landing_glide: self.ed.text_landing_glide(id),
            // W2: the gliding caret (the overlay) is the only one drawn while it travels.
            // The blink's on/off is the overlay's (the sink), not this element's: recording
            // here is blink-independent, visibility is decided where the rects paint.
            show_caret: (caret_here || has_extra_carets)
                && self.focused
                && !self.ed.read_only
                && !self.ed.fx.hides_caret(),
            caret_sink: (!self.ghost && preview.is_none()).then(|| self.ed.caret_sink.clone()),
            block_caret: !self.ghost && self.ed.vim_block_caret(),
            line_select: visual && self.ed.vim.is_visual_line(),
            highlight: None,
            found: if self.ghost {
                vec![]
            } else if let Some(p) = preview {
                let map = |block, range| {
                    if let Some(plan) = p.plan.as_ref() {
                        plan.map
                            .mark_range(block, range)
                            .and_then(|(dest, range)| (dest == id).then_some(range))
                    } else {
                        p.map_range(range, doc_text, &p.text.text)
                    }
                };
                let own = [id];
                let from: &[BlockId] = if p.mark_sources.is_empty() {
                    &own
                } else {
                    &p.mark_sources
                };
                from.iter()
                    .flat_map(|&block| {
                        let hits = self.ed.find_hits(block).into_iter();
                        hits.filter_map(move |(range, current)| {
                            map(block, range).map(|r| (r, current))
                        })
                    })
                    .collect()
            } else {
                self.ed.find_hits(id)
            },
            marks: if self.ghost {
                vec![]
            } else if let Some(p) = preview {
                let map = |block, range| {
                    if let Some(plan) = p.plan.as_ref() {
                        plan.map
                            .mark_range(block, range)
                            .and_then(|(dest, range)| (dest == id).then_some(range))
                    } else {
                        p.map_range(range, doc_text, &p.text.text)
                    }
                };
                let quote = |m: crate::delu_reader::marks::Mark, range: Range<usize>| {
                    p.text
                        .text
                        .get(range.clone())
                        .map(|text| crate::delu_reader::marks::Mark {
                            range,
                            quote: text.to_owned(),
                            ..m
                        })
                };
                let own = [id];
                let from: &[BlockId] = if p.mark_sources.is_empty() {
                    &own
                } else {
                    &p.mark_sources
                };
                from.iter()
                    .flat_map(|&block| {
                        let marks = self.ed.margin.marks(block.0).into_iter();
                        marks.filter_map(move |m| {
                            let range = map(block, m.range.clone())?;
                            quote(m, range)
                        })
                    })
                    .collect()
            } else {
                self.ed.margin.marks(id.0)
            },
            mark_active: self.ed.margin.active.clone(),
            mark_sink: Some(self.ed.margin.painted.clone()),
            first_line_sink: Some(self.ed.margin.first_lines.clone()),
            card_block_top: self.ed.block_bounds.borrow().get(&id).map(|b| b.top()),
            eq_counter: self.eqnos.get(&id).copied().unwrap_or(0),
            button_edit: if self.ghost {
                None
            } else {
                self.ed.button_preview(id)
            },
            scroll: None,
            fit_content: false,
            // The note page paints under its viewport mask; a block taller than the page
            // walks only the rows that mask shows, and builds the page's overdraw too so a
            // hit test or drag target just off the viewport stays exact.
            window_rows: true,
            overdraw: self.ed.page.overdraw(),
            morph: if self.ghost || preview.is_some() {
                None
            } else {
                self.ed.scrub_morph.as_ref().and_then(|sm| {
                    sm.entries.get(&id).map(|(side, words)| {
                        std::rc::Rc::new(super::text::MorphPaint {
                            side: side.clone(),
                            words: *words,
                            t: sm.t,
                        })
                    })
                })
            },
        }
    }

    /// The code column. Unwrapped code scrolls sideways in it, with the wide
    /// table's thin scrollbar in the padding `below` the last line (#161).
    fn code_column(&self, id: BlockId, wrap: bool, el: AnyElement, below: f32) -> AnyElement {
        if wrap {
            return div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(el)
                .into_any_element();
        }
        let (scroll, bar) = self
            .ed
            .code_hscroll
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| (ScrollHandle::new(), Default::default()))
            .clone();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(("code-scroll", id.0))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .child(el),
            )
            .child(
                super::scrollbar::table_scrollbar(scroll, bar)
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(-below))
                    .h(px(12.)),
            )
            .into_any_element()
    }

    fn caret_in_empty(&self, b: &Block) -> bool {
        let s = self.ed.core.sel;
        self.focused
            && !self.ed.core.in_block_mode()
            && s.is_collapsed()
            && s.head.block == b.id
            && b.text.is_empty()
    }

    /// An empty body (a single empty paragraph) keeps its hint even while the caret is in the title.
    fn only_empty_block(&self, b: &Block) -> bool {
        matches!(self.ed.core.doc.blocks.as_slice(), [only] if only.id == b.id && b.text.is_empty() && b.children.is_empty())
    }

    /// One block-level clash pair as the editor shows it (mockup-sync-clash
    /// frame 1): this device's blocks as ordinary prose, the other version
    /// below behind a 2px margin line in dimmer ink under its label. The
    /// canonical first/second segments swap when this device sorts second
    /// (round-1 review B1). A property pair draws nothing here: its other
    /// value shows in the header properties area (M4). `open_ix`/`group`
    /// index into `list`.
    fn clash_group_el(
        &self,
        list: &[Block],
        open_ix: usize,
        group: &ClashGroup,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        let Some(also_ix) = group.also_ix else {
            return div().into_any_element();
        };
        let sub = &list[open_ix..=group.close_ix];
        let local_gaps: std::collections::HashMap<usize, f32> =
            visible_with_gaps(sub, env).into_iter().collect();
        let close_local = group.close_ix - open_ix;
        let also_local = also_ix - open_ix;
        let mine_first = self.ed.clash_info.mine_first_at(group.ordinal);
        let (mine_range, other_range) = if mine_first {
            (1..also_local, (also_local + 1)..close_local)
        } else {
            ((also_local + 1)..close_local, 1..also_local)
        };
        let ink2 = crate::delu_theme::color(crate::delu_theme::Token::Ink2);
        let rule2 = crate::delu_theme::color(crate::delu_theme::Token::Rule2);
        let pair_ids: Vec<BlockId> = sub.iter().map(|b| b.id).collect();
        let proven = self.ed.clash_info.is_proven(group.ordinal);
        let mut col = div().flex().flex_col().w_full();
        if !proven {
            col = col.child(self.ed.clash_label_el(
                group.ordinal,
                &pair_ids,
                LabelWhich::VersionA,
                cx,
            ));
        }
        for (n, local) in mine_range.enumerate() {
            let Some(gap) = local_gaps.get(&local).copied() else {
                continue;
            };
            // The wrapper/row already carries the pair's own gap; the first
            // mine block adds none (round-1 review M1: no extra space above).
            col = col.child(
                div()
                    .mt(px(if n == 0 { 0. } else { gap }))
                    .child(self.block(
                        &sub[local],
                        list,
                        open_ix + local,
                        Env { root: false, ..env },
                        cx,
                    )),
            );
        }
        let mut also = div()
            .mt(px(12.))
            .pl(px(16.))
            .border_l_2()
            .border_color(rule2)
            .flex()
            .flex_col()
            .w_full()
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(self.ed.clash_label_el(
                group.ordinal,
                &pair_ids,
                if proven {
                    LabelWhich::Other
                } else {
                    LabelWhich::VersionB
                },
                cx,
            ));
        for (n, local) in other_range.enumerate() {
            let Some(gap) = local_gaps.get(&local).copied() else {
                continue;
            };
            let j = open_ix + local;
            let dim = Env {
                color: Some(ink2),
                root: false,
                ..env
            };
            // A lone list item shows as plain dimmed text (frame 7: aligned
            // with the words, no marker of its own).
            let rendered = match &sub[local].kind {
                BlockKind::Bullet | BlockKind::Todo { .. } | BlockKind::Ordered { .. }
                    if sub[local].children.is_empty() =>
                {
                    let mut plain = sub[local].clone();
                    plain.kind = BlockKind::Text;
                    self.block(&plain, list, j, dim, cx)
                }
                _ => self.block(&sub[local], list, j, dim, cx),
            };
            also = also.child(div().mt(px(if n == 0 { 0. } else { gap })).child(rendered));
        }
        col.child(also).into_any_element()
    }

    /// A column of sibling blocks with collapsed margins and heading folding.
    pub fn blocks(&self, list: &[Block], env: Env, cx: &mut Context<Editor>) -> Div {
        let mut col = div().flex().flex_col().w_full();
        // While blocks move: the container these are in, to make room in.
        let flow = list
            .first()
            .filter(|_| !self.ghost && self.ed.drag_fx_live())
            .and_then(|b| self.ed.core.parent_of(b.id))
            .map(|p| Flow::In(p.id));
        let mut slot = flow.and_then(|f| self.ed.drag_slot_at(f));
        let visible = visible_with_gaps(list, env);
        let vi_of: std::collections::HashMap<usize, usize> = visible
            .iter()
            .enumerate()
            .map(|(vi, (j, _))| (*j, vi))
            .collect();
        let mut vi = 0;
        while vi < visible.len() {
            let (i, gap) = visible[vi];
            if slot.is_some_and(|at| at <= i) {
                slot = None;
                col = col.child(self.ed.slot_el());
            }
            // A clash pair draws as one composite (mockup-sync-clash frame 1):
            // mine as prose, the other under its label; tokens hidden.
            if let Some(group) = self.ed.clash_open.get(&list[i].id).copied()
                && let Some(close_vi) = vi_of.get(&group.close_ix).copied()
            {
                let el = div()
                    .mt(px(gap))
                    .when_some(self.ed.mark_fill(list[i].id), |d, fill| {
                        d.rounded(px(3.)).bg(fill)
                    })
                    .child(self.clash_group_el(list, i, &group, env, cx));
                col = col.child(Shift::wrap(
                    el,
                    flow.and_then(|f| self.ed.drawn_shift(f, i, list[i].id)),
                ));
                vi = close_vi + 1;
                continue;
            }
            // Nested rows are drawn here rather than by `render_item`, so the
            // 版本历史 tint has to be applied on this wrapper.
            let el = div()
                .mt(px(gap))
                .when_some(self.ed.mark_fill(list[i].id), |d, fill| {
                    d.rounded(px(3.)).bg(fill)
                })
                .child(self.block(&list[i], list, i, Env { root: false, ..env }, cx));
            col = col.child(Shift::wrap(
                el,
                flow.and_then(|f| self.ed.drawn_shift(f, i, list[i].id)),
            ));
            vi += 1;
        }
        if slot.is_some() {
            col = col.child(self.ed.slot_el());
        }
        col
    }

    /// History scrub whole-block crossfade (spec section 1.2): a block that
    /// does not blend through the text element (table, image, math, a text
    /// block with an inline object) paints its older self over the new at
    /// complementary alpha, both built by the normal dispatch above — no
    /// second shaping path, nothing reshaped per frame. One-sided blocks
    /// fade in or out. The layout height stays the new block's.
    fn whole_scrub_wrap(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        content: AnyElement,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        if self.ghost {
            return content;
        }
        let Some(sm) = self.ed.scrub_morph.as_ref() else {
            return content;
        };
        let Some(whole) = sm.whole.get(&b.id) else {
            return content;
        };
        let t = sm.t.clamp(0., 1.);
        match whole {
            super::view::WholeScrub::Crossfade(old) => {
                let old_el = self.block(old, siblings, idx, env, cx);
                div()
                    .id(("scrub-whole", b.id.0))
                    .debug_selector(|| "scrub-whole".to_owned())
                    .relative()
                    .child(content)
                    .child(div().absolute().inset_0().opacity(1. - t).child(old_el))
                    .into_any_element()
            }
            super::view::WholeScrub::FadeIn => div().opacity(t).child(content).into_any_element(),
            super::view::WholeScrub::FadeOut => {
                div().opacity(1. - t).child(content).into_any_element()
            }
        }
    }

    pub(super) fn block(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        if crate::settings::feishu() {
            return self.block_feishu(b, siblings, idx, env, cx);
        }

        if !env.cell
            && !env.in_callout
            && !matches!(b.kind, BlockKind::Column { .. })
            && !self.ghost
        {
            self.targets.borrow_mut().push(b.id);
        }
        let content: AnyElement = match &b.kind {
            BlockKind::Text | BlockKind::Heading { .. } => self.text_block(b, env, cx),
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                self.list_item(b, siblings, idx, env, cx)
            }
            BlockKind::Code { lang, wrap, .. } => self.code_block(b, lang, *wrap, env.width, cx),
            // The focus decoration: a 4pt bar at the column edge, the text
            // 12pt after it and unchanged.
            BlockKind::Quote => {
                let (indent, bar) = (
                    theme::style().num("quote.indent"),
                    theme::style().num("quote.bar"),
                );
                div()
                    .relative()
                    .pl(px(indent))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(bar))
                            .rounded(px((bar / 4.).min(1.)))
                            .bg(Theme::quote_bar()),
                    )
                    .child(self.blocks(
                        &b.children,
                        Env {
                            quote: true,
                            width: env.width - indent,
                            ..env
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            BlockKind::Callout {
                emoji,
                bg,
                border,
                text_color,
                ..
            } => {
                let bgc = bg
                    .as_ref()
                    .and_then(|c| theme::callout_bg(&c.0))
                    .unwrap_or(theme::c(craft::O50));
                let bc = border
                    .as_ref()
                    .and_then(|c| theme::callout_border(&c.0))
                    .unwrap_or(theme::c(craft::O200));
                let tc = text_color
                    .as_ref()
                    .and_then(|c| theme::text_color(&c.0))
                    .or(env.color);
                let id = b.id;
                // `.docx-callout-block.hovered` (handle menu open): `--B200` ring;
                // `.selected`: `--text-link-hover` border. Both drop the fill
                // so the block tint shows.
                let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
                let selected = !menu_on && self.selected.contains(&id);
                // Block decoration: a tinted field, radius 3; the rim
                // is the chosen border colour, faint.
                let st = theme::style();
                div()
                    .relative()
                    .flex()
                    .px(px(st.num("callout.pad-x")))
                    .py(px(st.num("callout.pad-y")))
                    .rounded(px(st.num("callout.radius")))
                    .map(|d| match st.num("callout.border").round() as i32 {
                        ..=0 => d,
                        1 => d.border_1(),
                        _ => d.border_2(),
                    })
                    .border_color(if menu_on {
                        Theme::code_hover_ring()
                    } else if selected {
                        Theme::primary_500()
                    } else {
                        bc.opacity(0.45)
                    })
                    .when(!menu_on && !selected, |d| d.bg(bgc))
                    .when(menu_on, |d| d.child(outer_ring(Theme::code_hover_ring())))
                    .when(b.is_toggle(), |d| {
                        let first = b.children.first().map(|c| &c.kind);
                        let top = (super::emoji_picker::callout_emoji_height(first) - 24.) / 2.;
                        d.child(self.ed.toggle_chevron(b, px(top), cx))
                    })
                    .when(!b.is_toggle(), |d| {
                        d.child(
                            div()
                                .id(("callout-emoji", id.0))
                                .flex_none()
                                .size(px(24.))
                                .mt(px((super::emoji_picker::callout_emoji_height(
                                    b.children.first().map(|c| &c.kind),
                                ) - 24.)
                                    / 2.))
                                .rounded(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(20.))
                                .line_height(px(24.))
                                .cursor_default()
                                .hover(|s| s.bg(Theme::fill_hover()))
                                .tip_above(crate::settings::text("点击更换图标"), None)
                                .child(emoji.clone())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |e, _, _, cx| {
                                        cx.stop_propagation();
                                        e.toggle_emoji_picker(
                                            super::emoji_picker::EmojiTarget::Callout(id),
                                            cx,
                                        );
                                    }),
                                ),
                        )
                    })
                    .child(div().flex_1().min_w_0().ml(px(10.)).child(self.blocks(
                        &shown_in_callout(b),
                        Env {
                            color: tc,
                            in_callout: true,
                            width: env.width - 64.,
                            ..env
                        },
                        cx,
                    )))
                    .into_any_element()
            }
            // The default separator ('light'): a dotted rule, 1.5pt dots
            // every 5pt at half the text colour.
            BlockKind::Divider => divider(20., Theme::separator_dots()),
            BlockKind::Image { .. } => self.image(b, env, cx),
            BlockKind::SubPageList => self.sub_page_list(b, cx),
            BlockKind::Countdown(c) => self.countdown(b, c, cx),
            BlockKind::File(f) => self.file(b, f, env, cx),
            BlockKind::Table(t) if self.ghost => self.ghost_table(b, t, env.width, cx),
            BlockKind::Table(t) => self.table(b, t, env.root, env.width, env.row_shift, cx),
            BlockKind::Grid => self.grid(b, env, cx),
            BlockKind::Column { .. } => self.blocks(&b.children, env, cx).into_any_element(),
            // Clash tokens of a registered pair are hidden (composites in
            // `blocks`/the row renderer draw them); a token reaching here is
            // malformed — show it as plain text so the breakage is visible
            // and repairable (round-1 review H1).
            BlockKind::Raw { xml, .. } if clash_token(xml).is_some() => clash_token_plain_div(xml),
            BlockKind::Raw { tag, .. } => div()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(5.))
                .bg(Theme::bg_overlay())
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(Theme::text_caption())
                .child(raw_note(tag))
                .into_any_element(),
        };
        let content = self.whole_scrub_wrap(b, siblings, idx, env, content, cx);
        let atomic_sel = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !self.ed.core.in_block_mode()
            && !self.ed.core.sel.is_collapsed()
            && self.ed.core.atomic_selected(b.id, &self.units);
        let atomic_caret = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !matches!(
                b.kind,
                BlockKind::Table(_) | BlockKind::Image { .. } | BlockKind::File(_)
            )
            && self.ed.core.sel.is_collapsed()
            && self.ed.core.sel.head.block == b.id
            && !self.ed.core.in_block_mode();
        let selected = self.selected.contains(&b.id) || atomic_sel;
        let handle = (!env.root
            && !env.cell
            && !env.in_callout
            && !self.ghost
            && self.ed.handle_block() == Some(b.id))
        .then(|| {
            let first_line = match &b.kind {
                BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. } => self.spec_for(b, env).line_height,
                // Level with the toolbar row at the block top.
                BlockKind::Code { .. } => 32.,
                _ => 26.,
            };
            self.ed.handle(b.id, first_line, cx)
        })
        .flatten();
        // `.background-mask`: behind the block, inset like the selection
        // mask; a flattened subtree's rows continue it below.
        let bg =
            b.bg.as_ref()
                .filter(|_| b.kind.takes_bg())
                .and_then(|c| theme::block_bg(&c.0))
                .map(|fill| {
                    // Block decoration: 7pt past the column, 9pt above and
                    // below (so neighbours with the same decoration merge), radius 3.
                    let m = div()
                        .absolute()
                        .top(px(-9.))
                        .left(px(-7.))
                        .right(px(-7.))
                        .bottom(px(-9.))
                        .bg(fill);
                    if self.flat == Some(b.id) {
                        m.rounded_t(px(3.))
                    } else {
                        m.rounded(px(3.))
                    }
                });
        div()
            .relative()
            .w_full()
            .children(bg)
            // A table draws its own selection (tinted bars and cells). The mask sits behind the
            // text, so the fill never hides a letter (QA 49 B2).
            .when(
                selected && !matches!(b.kind, BlockKind::Table(_) | BlockKind::File(_)),
                |d| {
                    // Rows of a flattened subtree continue the highlight below.
                    let (tint, r) = self.ed.block_tint();
                    let hl = div()
                        .absolute()
                        .top_0()
                        .left(px(-2.))
                        .right(px(-2.))
                        .bottom_0()
                        .bg(tint);
                    d.child(if self.flat == Some(b.id) {
                        hl.rounded_t(px(r))
                    } else {
                        hl.rounded(px(r))
                    })
                },
            )
            .child(content)
            .child(record_bounds(b.id, self.bounds.clone()))
            .children(handle)
            // A page-root block's fold button is hosted by the page element (phase 4).
            .children((!env.root).then(|| self.fold_button(b, env, cx)).flatten())
            .when(!self.ghost && self.ed.is_dragged(b.id), |d| d.opacity(0.32))
            .children(self.ed.drop_flash_el(b.id).filter(|_| !self.ghost))
            .when(atomic_caret && self.focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(4.))
                        .border_2()
                        .border_color(Theme::primary_500()),
                )
            })
            .into_any_element()
    }

    /// `.fold-handler`: an 18×16 box (2px left padding) 20px left of the
    /// block, shown while the block is hovered and always once folded. The
    /// triangle turns −90° over .2s ease-out.
    /// The row places the fold button absolutely; the page element hosts it instead (phase 4).
    fn fold_button(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> Option<AnyElement> {
        let (left, top, _w, _h, body) =
            self.ed
                .fold_button_body(b, env, self.ghost, self.focused, cx)?;
        Some(
            div()
                .absolute()
                .left(left)
                .top(top)
                .child(body)
                .into_any_element(),
        )
    }

    /// The block's text element, finished with the held preview's stable
    /// companion when this block is the drag source. Every text path goes
    /// through here so a caller cannot paint a preview without its stable
    /// layout (the list rows used to: their slots read the pre-lift text).
    fn text_el(
        &self,
        id: BlockId,
        text: &RichText,
        spec: TextSpec,
        align: Align,
        placeholder: Option<SharedString>,
        finish: impl FnOnce(&mut RichTextElement),
    ) -> AnyElement {
        let mut el = self.text_el_inner(id, text, spec.clone(), align, placeholder);
        finish(&mut el);
        self.preview_wrap(id, spec, align, el)
    }

    /// The normal text element plus (while a same-block drag is held) its
    /// stable companion: the paragraph without the run, measured for the slot
    /// hit test and painted nowhere. Both use the normal text path and cache.
    fn preview_wrap(
        &self,
        id: BlockId,
        spec: TextSpec,
        align: Align,
        el: RichTextElement,
    ) -> AnyElement {
        if self.ghost {
            return el.into_any_element();
        }
        let same_block = self.ed.text_drag_same_block(id);
        let Some(p) = self.ed.text_drag_preview(id).filter(|_| same_block) else {
            return el.into_any_element();
        };
        let mut stable = self.text_el_inner(id, &p.stable, spec, align, None);
        stable.text = p.stable.clone();
        stable.cache_id = Some(id);
        stable.paint_glyphs = false;
        stable.place_equations = false;
        stable.tint.clear();
        stable.selection = None;
        stable.extra_selections.clear();
        stable.caret = None;
        stable.extra_carets.clear();
        stable.show_caret = false;
        stable.reflow = None;
        stable.reflow_anim = None;
        stable.preview_glide = None;
        stable.landing_glide = None;
        stable.hidden = None;
        stable.marked = None;
        stable.found.clear();
        stable.marks.clear();
        stable.placeholder = None;
        stable.fit_content = el.fit_content;
        stable.scroll = el.scroll.clone();
        div()
            .relative()
            .child(el)
            .child(div().absolute().top_0().left_0().w_full().child(stable))
            .into_any_element()
    }

    fn text_block(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        if crate::settings::feishu() {
            return self.text_block_feishu(b, env, cx);
        }

        let spec = self.spec_for(b, env);
        if let Some(el) = self.clash_sentence_el(b, env, cx) {
            return div()
                .child(el)
                .child(self.children_of(b, env, cx))
                .into_any_element();
        }
        let placeholder = match b.kind {
            // Table cells never show the hint (only the caret does).
            BlockKind::Text
                if !env.cell
                    && (self.caret_in_empty(b) || self.only_empty_block(b))
                    && self.ed.slash.is_none() =>
            {
                Some(text_placeholder().into())
            }
            // Empty headings always show "H1"…"H9", focused or not.
            BlockKind::Heading { level, .. } if b.text.is_empty() => {
                Some(format!("H{level}").into())
            }
            _ => None,
        };
        let (lh, size, weight) = (spec.line_height, spec.size, spec.weight);
        // A doc whose only block is empty shows the "first-line placeholder"
        // instead: #8f959e (measured) and 2px in from the content edge.
        let only_empty = matches!(b.kind, BlockKind::Text) && self.only_empty_block(b);
        let el = self.text_el(b.id, &b.text, spec, b.align, placeholder, |el| {
            if only_empty {
                el.placeholder_color = Some(Theme::text_placeholder());
                el.placeholder_dx = 2.;
            }
        });
        let BlockKind::Heading { .. } = b.kind else {
            return div()
                .child(el)
                .child(self.children_of(b, env, cx))
                .into_any_element();
        };
        // `.heading-order`: a flex row of number + text, on one baseline.
        let line = match self.ed.heading_orders.get(&b.id) {
            Some(order) => div()
                .flex()
                .child(
                    div()
                        .flex_none()
                        .h(px(lh))
                        .px(px(2.))
                        .mr(px(6.))
                        .rounded(px(2.))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .font_family(theme::DOC_UI_FONT)
                        .font_weight(weight)
                        .text_size(px(size))
                        .text_color(Theme::text_caption())
                        .child(order.clone()),
                )
                .child(div().flex_1().min_w_0().child(el))
                .into_any_element(),
            None => el,
        };
        div()
            .child(line)
            .child(self.children_of(b, env, cx))
            .into_any_element()
    }

    fn children_of(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> Div {
        if crate::settings::feishu() {
            return self.children_of_feishu(b, env, cx);
        }

        if b.children.is_empty() || b.folded || self.flat == Some(b.id) {
            // The first child about to be dropped in.
            if b.children.is_empty()
                && !self.ghost
                && self.ed.drag_slot_at(Flow::In(b.id)) == Some(0)
            {
                return div()
                    .pl(px(theme::style().num("list.indent")))
                    .child(self.ed.slot_el());
            }
            return div();
        }
        let indent = theme::style().num("list.indent");
        div()
            .pl(px(indent))
            .mt(px(theme::block_gap()))
            .child(self.blocks(
                &b.children,
                Env {
                    depth: env.depth + 1,
                    width: env.width - indent,
                    ..env
                },
                cx,
            ))
    }

    fn list_item(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        if crate::settings::feishu() {
            return self.list_item_feishu(b, siblings, idx, env, cx);
        }

        let spec = self.spec_for(b, env);
        let lh = spec.line_height;
        let id = b.id;
        // An item that reads right to left (see `text::row_starts`) keeps its
        // marker on the right, beside the text.
        let rtl = b.align == crate::model::Align::Left
            && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or(""));
        // A page-root list item reserves the mark column with a plain spacer of the width the
        // page's decoration pass measured (no second mark, no number shaping in the row). With
        // no measurement (a row built outside the page's prepaint) the mark stays in the row.
        let marker = match self
            .ed
            .page
            .mark_width()
            .filter(|_| env.root && !crate::settings::feishu())
        {
            Some(w) => div().w(w).into_any_element(),
            None => self.ed.list_marker(b, siblings, idx, env, cx),
        };
        let el = self.text_el(b.id, &b.text, spec, b.align, None, |_| {});
        // To-do rows get a faint 4px-rounded fill while hovered or holding the caret.
        let todo = matches!(b.kind, BlockKind::Todo { .. });
        let core = &self.ed.core;
        let caret_here = self.focused
            && core.sel.is_collapsed()
            && core.sel.head.block == id
            && !core.in_block_mode();
        div()
            .child(
                div()
                    .id(("row", id.0))
                    .flex()
                    .when(rtl, |d| d.flex_row_reverse())
                    .when(todo, |d| {
                        d.mx(px(-3.))
                            .px(px(3.))
                            .rounded(px(6.))
                            .when(caret_here, |d| d.bg(Theme::block_bg_area()))
                            .hover(|s| s.bg(Theme::block_bg_area()))
                    })
                    .child(
                        div()
                            .flex_none()
                            .h(px(lh))
                            .flex()
                            .items_center()
                            .child(marker),
                    )
                    .child(div().flex_1().min_w_0().child(el)),
            )
            .child(self.children_of(b, env, cx))
            .into_any_element()
    }

    fn code_block(
        &self,
        b: &Block,
        lang: &str,
        wrap: bool,
        width: f32,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        if crate::settings::feishu() {
            return self.code_block_feishu(b, lang, wrap, width, cx);
        }

        let id = b.id;
        let g = SharedString::from(format!("code-{}", id.0));
        let narrow = width > 0. && width < CODE_TOOLBAR_WORDS;
        let st = theme::style();
        let (code_size, code_line, radius) = (
            theme::doc_len(st.num("pre.size")),
            theme::doc_len(st.num("pre.line")),
            st.num("pre.radius"),
        );
        let gutter_w = if st.flag("pre.numbers") { GUTTER_W } else { 0. };
        // SF Mono 13 on a 20pt line.
        let spec = TextSpec {
            size: code_size,
            line_height: code_line,
            weight: FontWeight::NORMAL,
            color: Theme::code_text(),
            mono: true,
            strike_all: false,
            wrap,
            letter_spacing: 0.,
            dim_marks: false,
            link_underline: false,
            doc_font: true,
            font: None,
            italic: false,
            font_runs: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            drag_shift: px(0.),
            caption_math: false,
        };
        // Line numbers follow the wrapped rows of the last layout.
        let rows_per_line: Vec<usize> = {
            let hard = b.text.text.split('\n').count();
            let mut v = vec![1; hard];
            if wrap && let Some(rows) = self.ed.code_rows.get(&id) {
                for (n, r) in v.iter_mut().zip(rows) {
                    *n = (*r).max(1);
                }
            }
            v
        };
        let text = b.text.text.clone();
        let highlight_lang = (lang != "Plain Text").then(|| lang.to_string());
        let el = self.text_el(id, &b.text, spec, Align::Left, None, |el| {
            if let Some(lang) = highlight_lang {
                el.highlight = Some(Box::new(move |t| crate::highlight::spans(&lang, t)));
            }
            el.fit_content = !wrap;
        });
        // Header: fold triangle, caption at x 29, then the toolbar (22 tall,
        // right-aligned), revealed on hover / while editing.
        let editing = self.focused && self.ed.core.sel.head.block == id;
        let folded = b.folded;
        let show_code = matches!(
            b.kind,
            BlockKind::Code {
                show_code: true,
                ..
            }
        );
        let mermaid = !folded && lang == crate::mermaid::LANG;
        // A Mermaid block shows its diagram, under the code while the caret is in it.
        let reveal = editing && !self.ed.read_only;
        let diagram = if mermaid && !show_code {
            self.diagram(b, reveal, 36., 16., cx)
        } else {
            None
        };
        let (diagram, code_too) = diagram.map_or((None, false), |(d, c)| (Some(d), c));
        // Handle hovered / its menu open (`.hovered`): light blue ring
        // over a clear body so the block tint shows; block-selected: blue
        // border on the gray body.
        let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
        let selected = !menu_on && self.selected.contains(&id);
        // Toolbar items sit in a floating white pill (top right).
        let header_btn = |id_s: &'static str| {
            div()
                .id((id_s, id.0))
                .debug_selector(move || id_s.into())
                .relative()
                .h(px(22.))
                .pl(px(2.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(4.))
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(Theme::text_caption())
                .cursor_default()
                .hover(|s| s.bg(Theme::fill_hover_strong()))
                .active(|s| s.bg(crate::theme::adapt(rgba(0x1f232933).into())))
        };
        // 1px divider in the gap after a toolbar item, never past the gap's middle.
        let gap = toolbar_gap(narrow);
        let sep = |right: f32| {
            div()
                .absolute()
                .top(px(3.))
                .right(px(right.max(-(gap + 1.) / 2.)))
                .w(px(1.))
                .h(px(16.))
                .bg(Theme::line_divider())
        };
        let lang_btn = if folded {
            // Folded: the language is a plain label.
            div()
                .relative()
                .h(px(22.))
                .px(px(4.))
                .flex()
                .items_center()
                .text_size(px(14.))
                .text_color(Theme::text_caption())
                .child(SharedString::from(lang.to_string()))
                .child(sep(-8.))
                .into_any_element()
        } else {
            header_btn("code-lang")
                .px(px(0.))
                .gap(px(0.))
                .text_color(Theme::text())
                .child(div().px(px(4.)).child(SharedString::from(lang.to_string())))
                .child(icon("caret-down", 14., Theme::icon()))
                .child(sep(-8.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, _, cx| {
                        cx.stop_propagation();
                        e.open_lang_menu(id, cx);
                    }),
                )
                .into_any_element()
        };
        let caption = self.ed.caption_field(id).map(|f| {
            div()
                .id(("code-caption", id.0))
                .debug_selector(|| "code-caption".into())
                .flex_1()
                .min_w(px(50.))
                .ml(px(if gutter_w > 0. { gutter_w + 10. } else { 16. }))
                .mr(px(if narrow { 0. } else { 16. }))
                .h(px(28.))
                .flex()
                .child(f)
                // The field takes the click; keep the page from moving the caret.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.core.clear_block_sel();
                        e.menu = None;
                        cx.notify();
                    }),
                )
        });
        let fold_btn = div()
            .id(("code-fold", id.0))
            .absolute()
            .left(px(6.))
            .top(px(7.))
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_default()
            .when(!folded, |d| {
                d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.))
            })
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon(
                        if folded {
                            "code-fold-right"
                        } else {
                            "code-fold-down"
                        },
                        12.,
                        Theme::icon(),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    // Saved with the document.
                    e.press_any_fold(window, cx, |core| {
                        core.set_code_folded(id, !folded);
                    });
                }),
            );
        let border = if menu_on {
            Theme::code_hover_ring()
        } else if selected {
            Theme::primary_500()
        } else {
            Theme::code_border()
        };
        // The code block: #FBFBFB in a 1pt rim, radius 6, a #F8F8F8 line-number
        // gutter split off by a hairline.
        div()
            .relative()
            .group(g.clone())
            .rounded(px(radius))
            .border_1()
            .border_color(border)
            .when(!menu_on, |d| d.bg(Theme::code_bg()))
            .when(menu_on, |d| d.child(outer_ring(Theme::code_hover_ring())))
            // With a diagram the gutter runs beside the code only (below).
            .when(
                !folded && !menu_on && gutter_w > 0. && diagram.is_none(),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(gutter_w))
                            .rounded_l(px(radius))
                            .bg(Theme::code_gutter())
                            .border_r_1()
                            .border_color(Theme::code_gutter_line()),
                    )
                },
            )
            // Pointer over the block: the rim darkens a step.
            .when(!folded && !menu_on && !selected, |d| {
                d.hover(|s| s.border_color(theme::c(craft::N400)))
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(32.))
                    .pt(px(6.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .font_family(theme::DOC_UI_FONT)
                    .children(caption)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(gap))
                            .when(!editing, |d| {
                                d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.))
                            })
                            .child(lang_btn)
                            .when(!folded, |d| {
                                d.child(
                                    toolbar_action(
                                        header_btn("code-wrap"),
                                        "wrap-text",
                                        14.,
                                        if wrap {
                                            crate::settings::text("取消换行")
                                        } else {
                                            crate::settings::text("自动换行")
                                        },
                                        narrow,
                                    )
                                    .child(sep(-3.))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |e, _, window, cx| {
                                            cx.stop_propagation();
                                            e.core.checkpoint(core::EditKind::Other);
                                            if let Some(b) = e.core.block_mut(id)
                                                && let BlockKind::Code { wrap, .. } = &mut b.kind
                                            {
                                                *wrap = !*wrap;
                                            }
                                            e.changed_preserving_viewport(window, cx);
                                        }),
                                    ),
                                )
                            })
                            .when(mermaid, |d| {
                                d.child(
                                    toolbar_action(
                                        header_btn("code-view"),
                                        if show_code { "view-preview" } else { "code" },
                                        14.,
                                        if show_code {
                                            crate::settings::tr("显示图表", "Show diagram")
                                        } else {
                                            crate::settings::tr("隐藏图表", "Hide diagram")
                                        },
                                        narrow,
                                    )
                                    .child(sep(-3.))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |e, _, window, cx| {
                                            cx.stop_propagation();
                                            e.toggle_diagram(id, window, cx);
                                        }),
                                    ),
                                )
                            })
                            .child(
                                toolbar_action(
                                    header_btn("code-copy"),
                                    "copy",
                                    14.,
                                    crate::settings::tr("复制", "Copy"),
                                    narrow,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                    }),
                                ),
                            ),
                    ),
            )
            .child(fold_btn)
            .when(folded, |d| d.child(div().h(px(36.))))
            .when(!folded && (diagram.is_none() || reveal || code_too), |d| {
                d.child(
                    div()
                        .relative()
                        .pt(px(36.))
                        .pb(px(12.))
                        .pr(px(16.))
                        .flex()
                        .when(!menu_on && gutter_w > 0. && diagram.is_some(), |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(px(gutter_w))
                                    .rounded_tl(px(radius))
                                    .bg(Theme::code_gutter())
                                    .border_r_1()
                                    .border_color(Theme::code_gutter_line()),
                            )
                        })
                        .when(gutter_w == 0., |d| d.pl(px(16.)))
                        .when(gutter_w > 0., |d| {
                            d.child(
                                // Numbers right-aligned in the gutter, code 10pt past its hairline.
                                div()
                                    .flex_none()
                                    .w(px(gutter_w))
                                    .pr(px(9.))
                                    .mr(px(10.))
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .font_family(theme::MONO_FONT)
                                    .text_size(px(12.))
                                    .line_height(px(code_line))
                                    .text_color(Theme::code_line_number())
                                    .children(rows_per_line.iter().enumerate().map(|(i, n)| {
                                        div()
                                            .h(px(code_line * *n as f32))
                                            .child(format!("{}", i + 1))
                                    })),
                            )
                        })
                        .child(self.code_column(id, wrap, el, 12.)),
                )
            })
            .children(diagram)
            .into_any_element()
    }
}

/// Code blocks: SF Mono 13 / 20, a 36pt line-number gutter.
const GUTTER_W: f32 = 36.;

/// The narrowest code block whose toolbar shows every word beside the block's name. Under it (a
/// phone, a grid column) the wrap and diagram buttons are their icons alone.
const CODE_TOOLBAR_WORDS: f32 = 540.;

/// The space between a code block's toolbar items. A narrow block closes it up so the block's
/// name keeps room.
fn toolbar_gap(narrow: bool) -> f32 {
    if narrow { 7. } else { 17. }
}

/// A code block toolbar button: its icon and word, or on a narrow block the icon alone, which
/// then has the word as its tooltip and as its name for screen readers.
fn toolbar_action(
    button: Stateful<Div>,
    mark: &str,
    size: f32,
    word: &'static str,
    narrow: bool,
) -> Stateful<Div> {
    let button = button.child(icon(mark, size, Theme::icon()));
    if narrow {
        button.px(px(4.)).tip_above(word, None)
    } else {
        button.child(word)
    }
}

impl R<'_> {
    /// A Mermaid block's diagram (mermaid.rs) with its state: below the code
    /// (`below`) while the caret is in the block, else in its place (`top`
    /// clears the toolbar), where a click puts the caret in the code.
    /// The flag: the code shows too (an error with no earlier diagram to keep).
    fn diagram(
        &self,
        b: &Block,
        below: bool,
        top: f32,
        side: f32,
        cx: &mut Context<Editor>,
    ) -> Option<(AnyElement, bool)> {
        if b.text.text.trim().is_empty() {
            return None;
        }
        let id = b.id;
        // Shrunk to the text column (inside columns or cells it may still clip).
        let avail = (self.ed.content_width() - 2. * side - 2.).max(40.);
        let (shown, note, code_too) = match crate::mermaid::look(id.0, &b.text.text, avail, cx) {
            crate::mermaid::Look::Ready(d) => (Some(d), None, false),
            crate::mermaid::Look::Pending(d) => {
                let note = d.is_none().then(|| {
                    crate::settings::tr("正在绘制图表…", "Drawing the diagram…").to_string()
                });
                (d, note, false)
            }
            // With no earlier diagram to keep, the code shows above the error.
            crate::mermaid::Look::Failed(m, d) => {
                let m: Vec<&str> = m.lines().take(6).collect();
                let code_too = d.is_none();
                (
                    d,
                    Some(format!(
                        "{}{}",
                        crate::settings::tr("图表有误：", "Diagram error: "),
                        m.join("\n")
                    )),
                    code_too,
                )
            }
        };
        let below = below || code_too;
        let pic = shown.map(|d| {
            let k = (avail / d.size.0).min(1.);
            div()
                .w(px(d.size.0 * k))
                .h(px(d.size.1 * k))
                .max_w_full()
                .child(img(d.image).size_full().object_fit(ObjectFit::Contain))
        });
        Some((
            div()
                .id(("code-diagram", id.0))
                .debug_selector(|| "code-diagram".into())
                .when(below, |d| {
                    d.mt(px(-4.))
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(Theme::line_divider())
                })
                .when(!below, |d| d.pt(px(top)))
                .pb(px(12.))
                .px(px(side))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .children(pic)
                .children(note.map(|n| {
                    div()
                        .w_full()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(Theme::text_caption())
                        .child(n)
                }))
                .when(!below && !self.ed.read_only, |d| {
                    d.cursor_text().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.core.clear_block_sel();
                            e.menu = None;
                            e.core.caret_to_end_of(id);
                            window.focus(&e.focus, cx);
                            if e.takes_text() {
                                super::view::ask_for_keyboard(window);
                            }
                            cx.notify();
                        }),
                    )
                })
                .into_any_element(),
            code_too,
        ))
    }
}

impl Editor {
    /// 隐藏图表 / 显示图表 on a Mermaid block: a saved property, like 自动换行.
    fn toggle_diagram(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.core.checkpoint(core::EditKind::Other);
        if let Some(b) = self.core.block_mut(id)
            && let BlockKind::Code { show_code, .. } = &mut b.kind
        {
            *show_code = !*show_code;
        }
        self.changed_preserving_viewport(window, cx);
    }

    /// The row of a Mermaid block the caret is in shows its code too.
    fn diagram_nonce(&self, focused: bool) -> Option<(BlockId, u64)> {
        let id = self.core.sel.head.block;
        let on = focused
            && !self.read_only
            && matches!(self.core.kind_of(id), Some(BlockKind::Code { lang, show_code: false, .. }) if lang == crate::mermaid::LANG);
        on.then(|| (id, 0x6d65_726d_u64.wrapping_mul(id.0 | 1)))
    }
}

pub(super) const TOP: Env = Env {
    depth: 0,
    cell: false,
    color: None,
    in_callout: false,
    root: true,
    column: false,
    quote: false,
    width: 0.,
    row_shift: 0.,
};

impl Editor {
    /// The rows, lit words and cursor units of this paint, read from the note or
    /// from the held picture in its place. `swapped`: one has just replaced the other.
    fn sync_rows(&mut self, focused: bool, swapped: bool, window: &mut Window) {
        let _s = crate::devtools::span("editor: items");
        self.sync_items(focused, swapped);
        #[allow(
            dropping_copy_types,
            reason = "the span guard is a Copy unit without devtools; with it, drop ends the span"
        )]
        drop(_s);
        // The held gap's page rows, once for the whole paint: every row reads its shift from
        // here, so a table's cells cost nothing extra (`text_drag::gap_rows`).
        *self.paint_gap_rows.borrow_mut() = self.gap_rows();

        // Fill the atlas for glyphs the next screens will need. Zed's prewarm_fonts does this
        // for system font caches; atlas tiles belong to this window, so the editor chooses the
        // glyphs from the items just ahead of the scroll. One bounded pass per moved range, on
        // the frame after the scroll: nothing is scheduled while the page is still.
        let top = self.page.logical_scroll_top().item_ix;
        let now = crate::clock::now();
        let due = (top.saturating_add(6) >= self.warm.to || top < self.warm.from.saturating_add(6))
            && self
                .warm
                .last
                .is_none_or(|t| now.duration_since(t) >= web_time::Duration::from_millis(180));
        if due && !self.items.is_empty() {
            let (from, to) = if top >= self.warm.to {
                (top.saturating_sub(4), (top + 40).min(self.items.len()))
            } else {
                (top.saturating_sub(24), (top + 8).min(self.items.len()))
            };
            let chars = self.warm_chars(from..to);
            if !chars.is_empty() {
                self.warm = GlyphWarm {
                    from,
                    to,
                    last: Some(now),
                };
                let mut font = gpui::font(theme::body_font());
                font.weight = crate::theme::prose_weight();
                let size = px(theme::body_size());
                let color = Theme::text();
                window.on_next_frame(move |window, _| {
                    let runs = [TextRun {
                        len: chars.len(),
                        font,
                        color,
                        ..Default::default()
                    }];
                    if let Ok(lines) = window.text_system().shape_text(
                        SharedString::from(chars),
                        size,
                        &runs,
                        None,
                        None,
                    ) {
                        for line in lines {
                            let _ = window.warm_glyphs(&line.unwrapped_layout, color, 4);
                        }
                    }
                });
            }
        }
        // A row number means something in one picture only, so nothing fades from one to
        // another; while a run is held the ink goes by block ([`Self::held_ink`]).
        self.sync_lit(swapped || self.text_drag_is_moving(), window);
        let generation = self.core.generation;
        let _s = crate::devtools::span("editor: units");
        let (units, eqnos) = match self.frame.generation == Some(generation) {
            true => (self.frame.units.clone(), self.frame.eqnos.clone()),
            false => (
                // The cursor units follow the document's structure only (`structure_key`).
                match self.frame.struct_gen == Some(self.struct_gen) {
                    true => self.frame.units.clone(),
                    false => Rc::new(self.core.units()),
                },
                Rc::new(equation_numbers(&self.core.doc)),
            ),
        };
        // Walking a long document for the selected blocks costs ~10ms
        // (1M chars): only when the selection or the document changed.
        // While blocks are dragged none is drawn as selected: the source is dimmed instead.
        let dragging = self.block_drag.as_ref().is_some_and(|d| d.started);
        let (selected, frame_sel) = if dragging {
            (Rc::new(HashSet::new()), None)
        } else {
            let selected = match self.frame.generation == Some(generation)
                && self.frame.sel == self.core.block_sel
            {
                true => self.frame.selected.clone(),
                false => Rc::new(self.core.block_sel_ids().into_iter().collect()),
            };
            (selected, self.core.block_sel)
        };
        #[allow(
            dropping_copy_types,
            reason = "the span guard is a Copy unit without devtools; with it, drop ends the span"
        )]
        drop(_s);
        self.frame = Frame {
            generation: Some(generation),
            struct_gen: Some(self.struct_gen),
            units,
            eqnos,
            selected,
            sel: frame_sel,
            focused,
        };
    }

    /// Rebuilds the list items from the document and tells the list which of
    /// them changed (only those are re-measured; off-screen ones keep their
    /// heights).
    fn sync_items(&mut self, focused: bool, swapped: bool) {
        let mut items = vec![];
        let mut h = FxHasher::default();
        // Every row re-measures when the text column changes width.
        let seed = (
            self.layout.ml.to_bits(),
            self.layout.mr.to_bits(),
            self.column_max().map(f32::to_bits),
            self.img.generation,
            crate::themes::generation(),
            &self.sub_pages,
            self.links.generation,
            crate::mermaid::generation(),
        );
        seed.hash(&mut h);
        let seed = h.finish();
        self.core.doc.title.text.len().hash(&mut h);
        self.core.doc.icon.is_some().hash(&mut h);
        self.info.hidden.hash(&mut h);
        let mut keys = vec![h.finish()];
        // The space below the last block changes with 打字机模式 and the page's height.
        // a note open in the flow (phones, tablets) changes the room under its block
        let inflow = crate::delu_mobile::metrics::inflow()
            .map_or(0, |(b, h)| b.wrapping_mul(31) ^ u64::from(h.to_bits()));
        let below = (self.below_h.to_bits() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ inflow;
        // Rows whose look depends on editor state, not the document.
        let mut nonces = self.grid_overrides();
        nonces.extend(
            self.image_nonces(focused)
                .into_iter()
                .chain(self.button_nonce())
                .chain(self.diagram_nonce(focused)),
        );
        // Walking a long document costs ~1.5ms (1M chars): skip it when
        // nothing the rows depend on changed, as on every scrolling frame.
        let mut fh = FxHasher::default();
        (self.core.generation, seed, keys[0], below, &nonces).hash(&mut fh);
        let frame_key = fh.finish();
        if self.items_key == Some(frame_key) {
            return;
        }
        self.items_key = Some(frame_key);
        // Typing in a paragraph keeps the rows (paths and gaps) and the heading numbers: only the keys,
        // which carry each block's length, are made again. The rows are rebuilt when the structure moves.
        let shape = (self.struct_gen, seed, inflow);
        let fill = self.items_shape != Some(shape) || self.items.is_empty();
        if self.orders_gen != Some(self.struct_gen) {
            self.heading_orders = core::heading_orders(&self.core.doc.blocks);
            self.orders_gen = Some(self.struct_gen);
        }
        let orders = &self.heading_orders;
        #[allow(clippy::too_many_arguments)]
        fn rows(
            list: &[Block],
            orders: &rustc_hash::FxHashMap<BlockId, String>,
            path: &mut Vec<usize>,
            lead: f32,
            seed: u64,
            items: &mut Vec<Item>,
            keys: &mut Vec<u64>,
            fill: bool,
        ) {
            for (n, (ix, gap)) in visible_with_gaps(list, TOP).into_iter().enumerate() {
                // A nested column starts 8px below its parent (`children_of`).
                let gap = gap + if n == 0 { lead } else { 0. };
                path.push(ix);
                let mut h = FxHasher::default();
                seed.hash(&mut h);
                gap.to_bits().hash(&mut h);
                path.len().hash(&mut h);
                hash_block(&list[ix], orders, &mut h);
                if fill {
                    items.push(Item::Block {
                        path: path.clone(),
                        gap,
                    });
                }
                keys.push(h.finish());
                if flattens(&list[ix]) {
                    rows(
                        &list[ix].children,
                        orders,
                        path,
                        8.,
                        seed,
                        items,
                        keys,
                        fill,
                    );
                }
                path.pop();
            }
        }
        rows(
            &self.core.doc.blocks,
            orders,
            &mut vec![],
            0.,
            seed,
            &mut items,
            &mut keys,
            fill,
        );
        if fill {
            items.insert(0, Item::Header);
            items.push(Item::Below);
        } else {
            items = std::mem::take(&mut self.items);
        }
        self.items_shape = Some(shape);
        keys.push(below);
        for (id, nonce) in nonces {
            if let Some(ix) = super::grid::item_containing(&items, &self.core.doc.blocks, id) {
                keys[ix] ^= nonce;
            }
        }

        // The run's rows in the picture leaving the page, and in the one coming.
        let (old_run, run) = if swapped {
            let run = match self.held_shown {
                0 => 0..0,
                _ => self.rows_of(&items, &self.run_blocks(true)),
            };
            (std::mem::replace(&mut self.run_rows, run.clone()), run)
        } else {
            (0..0, 0..0)
        };
        let old = &self.item_keys;
        let pre = old.iter().zip(&keys).take_while(|(a, b)| a == b).count();
        if pre < old.len() || old.len() != keys.len() {
            let room = old.len().min(keys.len()) - pre;
            let suf = old
                .iter()
                .rev()
                .zip(keys.iter().rev())
                .take(room)
                .take_while(|(a, b)| a == b)
                .count();
            let range = pre..old.len() - suf;
            let count = keys.len() - suf - pre;
            // Keep the page still while the item under the top edge changes
            // (the list would otherwise snap to its first line).
            let top = self.page.logical_scroll_top();
            // A held run of whole paragraphs was placed by the note without it, so the
            // rows before the change stay where they are: the run takes the place of the
            // row it is put before and pushes that one down. Following the row at the top
            // would put the run above the page.
            let held_at = (top.item_ix >= pre
                && (!run.is_empty() || old_run.contains(&top.item_ix)))
            .then(|| {
                let mut y = self.page.scroll_top_px();
                let end = self.page.row_top(old_run.end);
                // The run leaves from above the page: what is read moves up by its height.
                if old_run.start >= pre && end <= y {
                    y -= end - self.page.row_top(old_run.start);
                }
                let from = pre.saturating_sub(1);
                (from, y - self.page.row_top(from))
            });
            self.page
                .splice_keyed(range.clone(), &old[range.clone()], &keys[pre..pre + count]);
            if let Some((from, down)) = held_at {
                // A held run never starts above the page.
                let keep = match items.get(run.start) {
                    Some(Item::Block { gap, .. }) if !run.is_empty() => Some((run.start, px(*gap))),
                    _ => None,
                };
                self.page.hold(from, down, keep);
            }
            // Otherwise the row at the top edge may only have moved: the page stays on it.
            // The nearest of rows that look alike.
            let moved_to = old
                .get(top.item_ix)
                .filter(|_| swapped && held_at.is_none())
                .and_then(|top_key| {
                    let at = keys.iter().enumerate().filter(|(_, key)| *key == top_key);
                    at.map(|(ix, _)| ix)
                        .min_by_key(|ix| ix.abs_diff(top.item_ix))
                });
            if let Some(item_ix) = moved_to.filter(|ix| *ix != top.item_ix) {
                self.page.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item: top.offset_in_item,
                });
            } else if held_at.is_none() && range.contains(&top.item_ix) {
                self.page.scroll_to(match count {
                    0 => ListOffset {
                        item_ix: pre,
                        offset_in_item: px(0.),
                    },
                    _ => ListOffset {
                        item_ix: top.item_ix.min(pre + count - 1),
                        offset_in_item: top.offset_in_item,
                    },
                });
            }
        }
        // 阅读位置: the document reopens where it was left, or at its top when all of it
        // fits. Applied here, after the rows are known, because the item count is what
        // `scroll_to` clamps against. A page rebuilt under the reader only keeps its place.
        let row = |(ix, y): (usize, f32)| {
            (ix < keys.len()).then(|| ListOffset {
                item_ix: ix,
                offset_in_item: px(y),
            })
        };
        if let Some(top) = self.restore_top.take().and_then(row) {
            self.page.reopen_at(top);
        }
        if let Some(top) = self.keep_top.take().and_then(row) {
            self.page.scroll_to(top);
        }
        self.items = items;
        self.item_keys = keys;
    }

    /// The rows of `items` that show one of `blocks`, which are next to each other.
    fn rows_of(&self, items: &[Item], blocks: &[BlockId]) -> std::ops::Range<usize> {
        let shows = |item: &Item| match item {
            Item::Block { path, .. } => {
                block_at_path(&self.core.doc, path).is_some_and(|id| blocks.contains(&id))
            }
            Item::Header | Item::Below => false,
        };
        if blocks.is_empty() {
            return 0..0;
        }
        match (items.iter().position(shows), items.iter().rposition(shows)) {
            (Some(first), Some(last)) => first..last + 1,
            _ => 0..0,
        }
    }

    /// The list item showing `id` (the deepest row on its path).
    pub(super) fn item_of(&self, id: BlockId) -> Option<usize> {
        if id == TITLE {
            return Some(0);
        }
        super::grid::item_containing(&self.items, &self.core.doc.blocks, id)
    }

    /// The text of one list item, for the glyph warm-up ahead of a scroll.
    fn item_text(&self, ix: usize) -> Option<&str> {
        let Item::Block { path, .. } = self.items.get(ix)? else {
            return None;
        };
        let mut list = self.core.doc.blocks.as_slice();
        let mut b = None;
        for &i in path {
            b = list.get(i);
            list = b.map_or(&[][..], |b| b.children.as_slice());
        }
        b.map(|b| b.text.text.as_ref())
    }

    /// Distinct characters of the next screens, capped so one warm-up is bounded.
    /// Zed's `prewarm_fonts` (vendor/gpui/crates/gpui/src/text_system.rs:362) prepares fonts
    /// off the hot path; here the atlas tiles are per window, so the editor picks the glyphs
    /// from the items ahead of the scroll and GPUI fills them (`warm_glyphs`, window.rs).
    fn warm_chars(&self, range: std::ops::Range<usize>) -> String {
        let mut seen = FxHashSet::default();
        let mut out = String::new();
        for ix in range {
            let Some(text) = self.item_text(ix) else {
                continue;
            };
            for c in text.chars() {
                if c.is_whitespace() || !seen.insert(c) {
                    continue;
                }
                if seen.len() > 512 {
                    return out;
                }
                let mut buf = [0; 4];
                out.push_str(c.encode_utf8(&mut buf));
            }
        }
        out
    }
    fn render_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.with_held(|e| e.render_row(ix, window, cx))
    }

    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(ix).cloned() else {
            return div().into_any_element();
        };
        if let Item::Block { path, .. } = &item {
            let mut list = self.core.doc.blocks.as_slice();
            let mut b = None;
            for &i in path {
                b = list.get(i);
                list = b.map_or(&[][..], |b| b.children.as_slice());
            }
            if let Some(&top) = path.first() {
                let r = self
                    .rendered_top
                    .get()
                    .map_or((top, top), |(a, z)| (a.min(top), z.max(top)));
                self.rendered_top.set(Some(r));
            }
            let found = b.map(super::caption::captions_in).unwrap_or_default();
            if !found.is_empty() {
                self.ensure_captions(found, window, cx);
            }
        }
        let mut r = R {
            ed: self,
            units: self.frame.units.clone(),
            eqnos: self.frame.eqnos.clone(),
            focused: self.frame.focused,
            selected: self.frame.selected.clone(),
            targets: RefCell::new(vec![]),
            flat: None,
            cache: self.cache.clone(),
            bounds: self.block_bounds.clone(),
            ghost: false,
        };
        let shown = match &item {
            Item::Block { path, .. } => block_at_path(&r.ed.core.doc, path),
            _ => None,
        };
        let held = shown.and_then(|id| Some((id, r.ed.held_ink(id)?)));
        // 专注模式 fades every paragraph but the caret's; while a run is held, every
        // paragraph the held ink leaves dim.
        let faded = r.ed.focus_mode
            && match &held {
                None => shown != Some(r.ed.core.sel.head.block),
                Some((_, ink)) => *ink == HeldInk::Dim,
            };
        let content = match item {
            Item::Header => {
                // The page title above the document body.
                let mut spec = TextSpec::body();
                spec.size = theme::title().size;
                spec.line_height = theme::title().line_height;
                spec.weight = FontWeight(theme::style().num("title.weight"));
                if let Some(c) = theme::style().color("title.color") {
                    spec.color = c;
                }
                // design/mockup.html `.title`: letter-spacing -0.03em (-0.0225em here, measured: it gives the same rendered width in the web build)
                spec.letter_spacing = spec.size * -0.0225;
                let tf = theme::title_font();
                if tf != theme::body_font() {
                    spec.font = Some(tf);
                }
                div()
                    .relative()
                    .when(self.focus_mode && self.core.sel.head.block != TITLE, |d| {
                        d.opacity(0.4)
                    })
                    .group("doc-header")
                    .pt(px(crate::delu_mobile::metrics::header_pad().map_or(
                        if crate::settings::feishu() { 32. } else { 52. },
                        |p| p.0,
                    )))
                    .pb(px(crate::delu_mobile::metrics::header_pad().map_or(
                        if crate::settings::feishu() { 26. } else { 24. },
                        |p| p.1,
                    )))
                    .children(self.header_entries(cx))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .children(self.doc_icon_el(cx))
                            .child(div().flex_1().min_w_0().child(r.text_el(
                                TITLE,
                                &self.core.doc.title,
                                spec,
                                Align::Left,
                                Some(crate::settings::text("请输入标题").into()),
                                |_| {},
                            ))),
                    )
                    // focus on a touch layout drops the chips row (design/mockup-mobile.html `.is-focus .row--props`)
                    .children(
                        if self.focus_mode && crate::delu_mobile::touch_selection() {
                            None
                        } else {
                            self.props_row(cx)
                        },
                    )
                    .into_any_element()
            }
            Item::Block { path, gap } => {
                let Some((&bi, outer)) = path.split_last() else {
                    return div().into_any_element();
                };
                let mut list = self.core.doc.blocks.as_slice();
                // Depth of the outermost selected ancestor, whose highlight
                // spans its children's rows too.
                let mut sel_depth = None;
                // Rows of a dragged block's subtree go with it.
                let mut dimmed = false;
                // A dropped block gliding in takes the rows under it along.
                let mut glide = None;
                // Ancestors whose background spans this row.
                let mut bgs = vec![];
                for (d, &i) in outer.iter().enumerate() {
                    let Some(b) = list.get(i) else {
                        return div().into_any_element();
                    };
                    if sel_depth.is_none() && r.selected.contains(&b.id) {
                        sel_depth = Some(d);
                    }
                    if let Some(fill) =
                        b.bg.as_ref()
                            .filter(|_| b.kind.takes_bg())
                            .and_then(|c| theme::block_bg(&c.0))
                    {
                        bgs.push((d, fill));
                    }
                    dimmed |= self.is_dragged(b.id);
                    if glide.is_none() && self.gliding(b.id) {
                        glide = Some(b.id);
                    }
                    list = &b.children;
                }
                let Some(b) = list.get(bi) else {
                    return div().into_any_element();
                };
                // Clash pair rows past the open token draw nothing: the open
                // row composites the whole pair (mockup-sync-clash frame 1).
                if self.clash_member.contains_key(&b.id) && !self.clash_open.contains_key(&b.id) {
                    return div().into_any_element();
                }
                let depth = outer.len();
                // The animated re-wrap: every visible row carries its height change, so the rows
                // after a paragraph that re-wrapped glide by it (reflow_anim).
                self.reflow.borrow_mut().ensure(b.id, ix);
                // 版本历史 显示改动: this block is new or was rewritten here.
                if let Some(fill) = self.mark_fill(b.id) {
                    bgs.push((depth, fill))
                }
                r.flat = flattens(b).then_some(b.id);
                let ends = |d: usize| !matches!(self.items.get(ix + 1), Some(Item::Block { path: next, .. }) if next.starts_with(&path[..=d]));
                let last = sel_depth.is_some_and(ends);
                // One row, one shift: a page row reads the held drag's gap once and hands the
                // same value to every block, table cell and background drawn inside it.
                let reflow_shift = {
                    let rows = self.paint_gap_rows.borrow();
                    self.text_reflow_shift_at(ix, &rows)
                };
                let row_shift = reflow_shift.map_or(0., |((_, dy), _)| dy);
                let shift = self
                    .drawn_shift(Flow::Rows, ix, glide.unwrap_or(b.id))
                    .or(reflow_shift);
                let env_row = Env {
                    depth,
                    root: depth == 0,
                    width: self.layout.content - 25. * depth as f32,
                    row_shift,
                    ..TOP
                };
                let inner = match self.clash_open.get(&b.id).copied() {
                    Some(group) => r.clash_group_el(list, bi, &group, env_row, cx),
                    None => r.block(b, list, bi, env_row, cx),
                };
                let row = div()
                    .relative()
                    // Its words and presses are the note tree's (a11y.rs).
                    .a11y_bare()
                    .pt(px(gap))
                    .pl(px(25. * depth as f32))
                    .when(dimmed, |d| d.opacity(0.))
                    // focus mode: the paragraph the caret is in stays at full strength (design: .4 for the rest)
                    .when(faded && !dimmed, |d| d.opacity(FOCUS_INK))
                    .children(bgs.into_iter().map(|(d, fill)| {
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(25. * d as f32 - 2.))
                            .right(px(-2.))
                            .when(ends(d), |e| e.rounded_b(px(3.)))
                            .bg(fill)
                    }))
                    // the selection mask behind the row, so the fill never hides a letter
                    .when_some(sel_depth, |d, sd| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(25. * sd as f32 - 2.))
                                .right(px(-2.))
                                .when(last, |d| d.rounded_b(px(self.block_tint().1)))
                                .bg(self.block_tint().0),
                        )
                    })
                    .child(inner);
                if self.drag_fx_moving() {
                    window.request_animation_frame();
                }
                match shift {
                    Some(shift) => Shift::wrap(row, Some(shift)),
                    None if self.reflow.borrow().active() => {
                        super::reflow_anim::BlockShift::wrap(row, self.reflow.clone(), b.id)
                    }
                    None => row.into_any_element(),
                }
            }
            Item::Below => div()
                .id("below")
                .w_full()
                .child(div().h(px(self.below_h)).w_full())
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_click_below))
                .into_any_element(),
        };
        let targets = r.targets.into_inner();
        self.handle_targets.extend(targets);
        // W3: the paper fog over the paragraphs the caret is not in. While a run is held the
        // ink goes by the held ink, and a paragraph the held words are in is veiled around them.
        let (veiled, clear) = match held {
            None => (self.item_fog(ix), None),
            Some((_, HeldInk::Full)) => (0., None),
            Some((id, ink)) => {
                let fog = self.lit.map_or(0., |_| motion::FOG_ALPHA);
                match ink {
                    HeldInk::Around(words) => {
                        let focus = if self.focus_mode { FOCUS_INK } else { 1. };
                        (1. - (1. - fog) * focus, Some((id, words)))
                    }
                    _ => (fog, None),
                }
            }
        };
        #[cfg(test)]
        if let Some(id) = shown {
            let fade = if faded { 1. - FOCUS_INK } else { 0. };
            let veil = 1. - (1. - veiled) * (1. - fade);
            ROW_INK.with(|m| m.borrow_mut().push((id, veil, clear.is_some())));
        }
        let padded = div()
            .relative()
            .w_full()
            .pl(px(self.layout.ml))
            .pr(px(self.layout.mr))
            .child(content)
            .when(veiled > 0., |d| {
                d.child(veil(veiled, clear, self.cache.clone()))
            });
        padded.into_any_element()
    }

    /// 打字机模式 applies: the caret is a caret in an editable page, not a
    /// selection, a word the input method is composing, or a mouse drag.
    pub(super) fn typewriter_on(&self) -> bool {
        crate::settings::typewriter()
            && !self.read_only
            && self.marked.is_none()
            && self.selecting.is_none()
            && self.core.block_sel.is_none()
            && self.core.sel.is_collapsed()
    }

    /// 放大 / 缩小 is about to change the text size: the line being read stays
    /// where it is. A caret on the page keeps its height (in 打字机模式 the
    /// middle); otherwise the row at the top keeps its share scrolled past.
    pub fn hold_position(&mut self, ratio: f32) {
        let view = self.page.viewport_bounds();
        let h = self.core.sel.head;
        let at = self
            .cache
            .borrow()
            .get(&h.block)
            .map(|l| l.position_for(h.offset).y);
        match at.filter(|y| *y >= view.top() && *y < view.bottom()) {
            Some(y) if self.core.block_sel.is_none() => {
                let tw = self.typewriter_on();
                self.reveal = Some((
                    if tw {
                        Reveal::Caret
                    } else {
                        Reveal::At(f32::from(y - view.top()))
                    },
                    0,
                ));
                // 打字机模式: back on the middle in one go, not a glide.
                self.tw_snap = tw;
            }
            _ => {
                let top = self.page.logical_scroll_top();
                self.page.scroll_to(ListOffset {
                    item_ix: top.item_ix,
                    offset_in_item: top.offset_in_item * ratio,
                });
            }
        }
    }

    pub fn show_zoom_badge(&mut self, pct: u32, cx: &mut Context<Self>) {
        self.zoom_badge = Some((pct, crate::clock::now()));
        cx.notify();
    }

    /// For scripts (`caret`): the caret line's middle and the page's height,
    /// both from the page's top, and the page's top in the window, as last drawn.
    #[cfg(feature = "devtools")]
    pub fn caret_probe(&self) -> Option<(f32, f32, f32)> {
        let h = self.core.sel.head;
        let view = self.page.viewport_bounds();
        let y = self
            .cache
            .borrow()
            .get(&h.block)
            .map(|l| l.position_for(h.offset).y + l.line_height / 2.)?;
        Some((
            f32::from(y - view.top()),
            f32::from(view.size.height),
            f32::from(view.top()),
        ))
    }

    /// devtools `sel`: the caret's unit (in document order), offset, x and y on the page, the
    /// text just after it, and the goal column `j`/`k` keep.
    #[cfg(feature = "devtools")]
    pub fn sel_probe(&self) -> String {
        let h = self.core.sel.head;
        let unit = self
            .core
            .units()
            .iter()
            .position(|u| u.id == h.block)
            .map_or(-1, |i| i as i64);
        let at = self
            .cache
            .borrow()
            .get(&h.block)
            .map(|l| l.position_for(h.offset))
            .map_or((-1., -1.), |p| (f32::from(p.x), f32::from(p.y)));
        let next: String = self
            .core
            .text_of(h.block)
            .map(|t| t.text[h.offset.min(t.len())..].chars().take(6).collect())
            .unwrap_or_default();
        format!(
            "unit {unit} off {} x {:.1} y {:.1} goal {:?} next {next:?}",
            h.offset,
            at.0,
            at.1,
            self.goal_x.map(f32::from)
        )
    }

    /// 段落聚焦 (W3, "Paragraph fog"): the rows that stay at full ink, first to
    /// last (the title is row 0): the caret's, or every one the selection spans.
    /// `None` fogs nothing. The motion level Off (the OS's reduced motion, or
    /// Settings) has no fog either: Off is the static state.
    fn lit_rows(&self) -> Option<(usize, usize)> {
        if !crate::settings::paragraph_focus()
            || self.read_only
            || !crate::design::motion::animating()
        {
            return None;
        }
        let (a, b) = match self.core.block_sel {
            Some(s) => (s.anchor, s.head),
            None => (self.core.sel.anchor.block, self.core.sel.head.block),
        };
        let (a, b) = (self.item_of(a)?, self.item_of(b)?);
        Some((a.min(b), a.max(b)))
    }

    /// The paper fog over row `ix` (W3): 0 for the caret's paragraph, up to
    /// [`motion::FOG_ALPHA`] for the rest, crossfading over
    /// [`motion::FOG_FADE`] from the rows lit before. Gentle switches at once.
    fn item_fog(&self, ix: usize) -> f32 {
        // W3's veil lies over the body's blocks outside the caret's paragraph
        // (design/motion.md, "W3 Paragraph fog"). The title and the rest of the
        // header are not blocks, so they stay at full ink wherever the caret is,
        // and never crossfade with it.
        if !matches!(self.items.get(ix), Some(Item::Block { .. })) {
            return 0.;
        }
        let Some(now) = self.lit else { return 0. };
        let lit = |r: (usize, usize)| (r.0..=r.1).contains(&ix);
        match self.lit_fade {
            // A fade only starts at the Full level (`sync_lit`), so elapsed is full.
            Some((before, t0)) => super::effects::fog_alpha(
                !lit(now),
                !lit(before),
                Some(crate::design::motion::since(t0)),
                true,
            ),
            None => super::effects::fog_alpha(!lit(now), false, None, false),
        }
    }

    /// Follows the selection to the rows 段落聚焦 keeps clear (before the list
    /// draws). Turning it on or off eases too: off is every row at full ink.
    fn sync_lit(&mut self, snap: bool, window: &mut Window) {
        const ALL: (usize, usize) = (0, usize::MAX);
        let (to, from) = (self.lit_rows().unwrap_or(ALL), self.lit.unwrap_or(ALL));
        if to != from || snap {
            self.lit_fade = (!snap && crate::design::motion::playful())
                .then(|| (from, crate::design::motion::now()));
            self.lit = Some(to);
        }
        if let Some((_, t0)) = self.lit_fade {
            if crate::design::motion::since(t0) < crate::design::motion::FOG_FADE {
                window.request_animation_frame();
                return;
            }
            self.lit_fade = None;
        }
        if self.lit == Some(ALL) {
            self.lit = None
        }
    }

    /// The space below the last block: 200px, or with 打字机模式 half the page,
    /// so the last line can come up to the middle too. Read before the page
    /// lays its rows out and kept in `below_h`.
    fn below_height(&self) -> f32 {
        let half = f32::from(self.page.viewport_bounds().size.height) * TYPEWRITER_LINE;
        let base = if crate::settings::typewriter() && !self.read_only {
            200f32.max((half / 8.).ceil() * 8.)
        } else {
            200.
        };
        base.max(crate::delu_mobile::metrics::tail_room())
    }

    /// Where the caret at `p` was painted: its line, or a picture's box.
    pub(super) fn caret_rect(&self, p: Pos) -> Option<Bounds<Pixels>> {
        let text = self.cache.borrow().get(&p.block).map(|l| {
            let at = if self.caret_row_end == Some((p.block, p.offset)) {
                l.position_at_row_end(p.offset)
            } else {
                l.position_for(p.offset)
            };
            Bounds::new(at, size(px(2.), l.line_height))
        });
        text.or_else(|| self.img.boxes.borrow().get(&p.block).copied())
    }

    /// Applies the pending scroll request against this frame's layout. A
    /// target outside the rendered items is first brought on screen by its
    /// item and refined on the next frame.
    fn apply_reveal(&mut self, window: &mut Window) {
        let Some((req, tries)) = self.reveal.take() else {
            return;
        };
        let view = self.page.viewport_bounds();
        let (block, target) = match req {
            Reveal::Caret | Reveal::At(_) => match self.core.block_sel {
                Some(b) => (b.head, self.block_bounds.borrow().get(&b.head).copied()),
                // A selected image has no text layout: keep its box in view.
                None => {
                    let h = self.core.sel.head;
                    (h.block, self.caret_rect(h))
                }
            },
            Reveal::Find(p) => (p.block, self.caret_rect(p)),
            Reveal::Block(id) => (id, self.block_bounds.borrow().get(&id).copied()),
        };
        let Some(t) = target else {
            if tries < 3
                && let Some(ix) = self.item_of(block)
            {
                self.page.scroll_to(ListOffset {
                    item_ix: ix,
                    offset_in_item: px(0.),
                });
                self.reveal = Some((req, tries + 1));
                // A caret off the page lands in the middle in one go, not a glide from the top.
                self.tw_snap = true;
                // `refresh` is a no-op while drawing.
                window.request_animation_frame();
            }
            return;
        };
        // The room kept beside the caret's line: less on a page too short to hold it either side,
        // which would push the line out of sight, and where neither half would hold another line
        // the line above gets it first (a phone on its side with the keyboard up).
        let spare = (view.size.height - t.size.height).max(px(0.));
        let margin = px(40.).min(spare / 2.);
        let line = px(crate::editor_theme::body_line() + crate::editor_theme::block_gap());
        let above = if spare < line * 2. {
            line.min(spare)
        } else {
            margin
        };
        let below = margin.min(spare - above);
        // phone: the slash menu is a list docked above the keyboard; the caret line stays above it
        let dock = px(self.phone_slash_dock());
        // 打字机模式: a caret (not a selection, nor a word being composed) keeps
        // its line in the middle; a line taller than the page reveals as usual.
        let tw = matches!(req, Reveal::Caret)
            && self.typewriter_on()
            && t.size.height <= view.size.height - margin * 2.;
        let d = match req {
            Reveal::Caret if tw => {
                let d = t.center().y - (view.top() + view.size.height * TYPEWRITER_LINE);
                if d.abs() < px(1.) { px(0.) } else { d }
            }
            Reveal::Caret if t.top() < view.top() + above => t.top() - (view.top() + above),
            Reveal::Caret if t.bottom() > view.bottom() - below - dock => {
                (t.bottom() - (view.bottom() - below - dock)).min(t.top() - view.top() - above)
            }
            Reveal::Caret => px(0.),
            Reveal::At(y) => t.top() - (view.top() + px(y)),
            // The find box covers the top right of the page.
            // 打字机模式 brings a find hit to the middle too, where the caret will write.
            Reveal::Find(_) if crate::settings::typewriter() && !self.read_only => {
                t.center().y - (view.top() + view.size.height * TYPEWRITER_LINE)
            }
            Reveal::Find(_)
                if t.top() >= view.top() + px(250.) && t.bottom() <= view.bottom() - margin =>
            {
                px(0.)
            }
            Reveal::Find(_) => t.top() - (view.top() + view.size.height / 2.),
            Reveal::Block(_) => t.top() - view.top() - px(24.),
        };
        // Paper mode's paged scrolling: a caret that leaves the page steps the view so its
        // line is the second line of the page (never a one-line creep, never the typewriter
        // centre); a find hit, an outline or link jump lands the same way. Motion is Off
        // under Paper mode, so the step below is instant and nothing re-aims it the way a
        // glide does: `paged_refine` re-aims the step for a few frames instead, because the
        // first step is taken from last frame's layout, whose rows above were unmeasured.
        let mut paged_refine = false;
        let d = if crate::design::paper::paged() {
            let line = match req {
                Reveal::Block(_) => px(crate::editor_theme::body_line()),
                _ => t.size.height,
            };
            let want = t.top() - (view.top() + line);
            let inside = matches!(req, Reveal::Caret)
                && t.top() >= view.top()
                && t.bottom() <= view.bottom() - dock;
            if inside && tries == 0 {
                // Typing within the page: the view stays where it is.
                px(0.)
            } else if want.abs() < px(2.) {
                px(0.)
            } else {
                paged_refine = true;
                want
            }
        } else {
            d
        };
        let at = self.page.scroll_px_offset_for_scrollbar().y;
        // The page's start or end held the last glide steps: the line goes no
        // further. (Some frames draw before a step lands: one still frame is no stop.)
        let still = self.glide.map_or(0, |(_, before, n)| {
            if (at - before).abs() < px(0.25) {
                n + 1
            } else {
                0
            }
        });
        let held = tw && still >= 3;
        // The caret's line is (or is on its way to) the middle: a resize keeps it there.
        if matches!(req, Reveal::Caret) {
            self.tw_centred = tw;
        }
        // A window resize, the sidebar or 专注模式 reflowed the page: no glide.
        let snap = std::mem::take(&mut self.tw_snap);
        if d == px(0.) || held {
            self.glide = None;
        } else {
            // 丰富 glides there (the rest of the way shrinks by e^(−t/60ms),
            // re-aimed each frame as the text moves); 克制 jumps, and so does a
            // jump of more than a page (a big paste, undo far away).
            let step = match tw
                && crate::design::motion::animating()
                && !snap
                && d.abs() <= view.size.height
            {
                true => {
                    // The glide's step runs on the pinnable motion clock: a test that freezes it
                    // gets the same scroll at any load.
                    let age = crate::design::motion::since(self.reveal_clock);
                    let dt = self.glide.map_or(1. / 60., |(was, _, _)| {
                        age.saturating_sub(was).as_secs_f32().min(0.05)
                    });
                    let s = d * (1. - (-dt / 0.06).exp());
                    if s.abs() < px(1.) { d } else { s }
                }
                false => d,
            };
            self.page.scroll_by(step);
            let age = crate::design::motion::since(self.reveal_clock);
            self.glide = (step != d).then_some((age, at, still));
            if self.glide.is_some() {
                self.reveal = Some((req, 0));
            } else if paged_refine && tries < 10 {
                self.reveal = Some((req, tries + 1));
                window.refresh();
            }
            window.request_animation_frame();
        }
        // Unwrapped code scrolls sideways to keep the caret (or find hit) in view.
        if !matches!(req, Reveal::Block(_))
            && let Some((scroll, _)) = self.code_hscroll.borrow().get(&block)
        {
            let (b, off, max) = (scroll.bounds(), scroll.offset(), scroll.max_offset().x);
            let pad = px(16.);
            let dx = if t.left() < b.left() + pad {
                b.left() + pad - t.left()
            } else if t.right() > b.right() - pad {
                b.right() - pad - t.right()
            } else {
                px(0.)
            };
            let x = (off.x + dx).clamp(-max, px(0.));
            if dx != px(0.) && x != off.x {
                scroll.set_offset(point(x, off.y));
                window.request_animation_frame();
            }
        }
    }

    fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_text_drag_after_look_change(window, cx);
        self.sync_crop(window, cx);
        self.page
            .set_body_line(px(crate::editor_theme::body_line()));
        self.tick_image_ui(window, cx);
        self.scrub_frame(window, cx);
        // Overlays are positioned from last frame's layout, so build them
        // before the caches are reset for this frame.
        let overlays = self.render_overlays(window, cx);
        let lightbox = self.lightbox_el(window, cx);
        let probes = std::mem::take(&mut *self.probes.borrow_mut());
        let origin0 = self.content_origin.get();
        let zoom_badge = self.zoom_badge_el(window);
        // 框选's box: the blocks' selected fill, edged.
        let marquee = self.marquee_box().map(|b| {
            let o = self.rel(b.origin);
            div()
                .absolute()
                .left(o.x)
                .top(o.y)
                .w(b.size.width)
                .h(b.size.height)
                .rounded(px(2.))
                .bg(Theme::block_selected().opacity(0.5))
                .border_1()
                .border_color(Theme::block_selected())
        });
        let find_box = self.find_box(window, cx);
        let slash_on = self.slash.is_some();
        if std::mem::replace(&mut self.slash_seen, slash_on) != slash_on
            && slash_on
            && self.phone_slash_dock() > 0.
        {
            self.autoscroll = true;
        }
        if std::mem::take(&mut self.autoscroll) && self.reveal.is_none() && !self.paging() {
            self.reveal = Some((Reveal::Caret, 0));
        }
        // 打字机模式: a page resized (the window, the sidebar, 专注模式) under a
        // centred caret keeps its line in the middle, at once.
        let size = window.viewport_size();
        if self.tw_size.replace(size).is_some_and(|was| was != size)
            && self.tw_centred
            && self.typewriter_on()
            && self.reveal.is_none()
        {
            self.reveal = Some((Reveal::Caret, 0));
            self.tw_snap = true;
        }
        self.code_rows = code_rows(&self.cache.borrow());
        // The animated re-wrap: step the glides of a width change, and ask for the next frame
        // while one moves (nothing runs once they land). Before `update_catalogue` reads the new
        // width, so a further change retargets the current painted place. A text drag owns the
        // paint: while a run is lifted the re-wrap neither steps nor asks for a frame (its
        // stand-down cancels it in `update_catalogue`), so its frame loop cannot sit between the
        // drag and its keys — Esc cancels at every width change (web QA 70 F2).
        let reflow_live = self.text_drag.is_none();
        if reflow_live && self.reflow.borrow_mut().frame() {
            #[cfg(test)]
            self.reflow.borrow().note_request();
            window.request_animation_frame();
        }
        // Sets the margins `sync_items` keys on.
        let _s = crate::devtools::span("editor: outline");
        self.update_catalogue(window);
        // A moving glide needs a frame every time, and the cached view only re-renders when it
        // is dirtied: the next-frame callback dirties it (and asks for the frame), and this
        // render schedules the next one. `frame` clears the state the frame a glide lands, so
        // the chain ends there and nothing is asked for at rest.
        if reflow_live && self.reflow.borrow().active() {
            #[cfg(test)]
            self.reflow.borrow().note_request();
            window.request_animation_frame();
            let this = cx.entity();
            window.on_next_frame(move |_, cx| {
                // The editor's notify dirties its ancestor views, so the page re-renders with it;
                // the margin is its own cached view and follows through `follow_key`.
                this.update(cx, |_, cx| cx.notify());
            });
        }
        #[allow(
            dropping_copy_types,
            reason = "the span guard is a Copy unit without devtools; with it, drop ends the span"
        )]
        drop(_s);
        let catalogue = self.render_catalogue(window, cx);
        // Reads last frame's bar segments.
        self.table_autoscroll(window);
        self.block_autoscroll(window);
        self.tick_drag_fx(window);
        if self.tick_text_reflow() {
            window.request_animation_frame();
        }
        self.text_autoscroll(window, cx);
        self.tick_drop_flash(window);
        if let Some((_, t0)) = self.fold_anim {
            if crate::clock::since(t0).as_secs_f32() >= 0.2 {
                self.fold_anim = None;
            }
            window.request_animation_frame();
        }
        // W2: start or land a caret glide from last frame's layout, before it is cleared.
        let cache = self.cache.clone();
        self.poll_caret_effects(&cache, window);
        self.cache.borrow_mut().clear_text();
        if !self.block_bounds.borrow().is_empty() {
            *self.margin.last_bounds.borrow_mut() = self.block_bounds.borrow().clone();
        }
        self.block_bounds.borrow_mut().clear();
        self.margin.painted.borrow_mut().clear();
        self.rendered_top.set(None);
        self.tables.geo.borrow_mut().clear();
        self.tables.stuck.borrow_mut().clear();
        self.img.boxes.borrow_mut().clear();

        if self.tick_grid_animations() {
            window.request_animation_frame();
        }
        // lent to one of the note's menus, the note is drawn as it was: nothing reflows under it
        let focused = self.has_keys(window, cx);
        // The which-key card goes when the note or the window loses the focus: it does not wait to come back.
        let active = window.is_window_active();
        if (!focused || (self.which_key.2 && !active))
            && (self.which_key.0 || self.which_key.1.is_some())
        {
            self.which_key.0 = false;
            self.which_key.1 = None;
        }
        self.which_key.2 = active;
        self.below_h = self.below_height();
        // A held picture has rows of its own: the note's rows come back with it.
        let held = self.held_generation();
        let swapped = held != self.held_shown;
        if swapped {
            // The note is leaving the page: find its run while its rows are still the page's.
            if self.held_shown == 0 {
                self.run_rows = self.rows_of(&self.items, &self.run_blocks(false));
            }
            self.held_shown = held;
            self.struct_gen += 1;
        }
        self.with_held(|e| e.sync_rows(focused, swapped, window));
        // Filled in as the list renders its visible items.
        self.handle_targets.clear();

        let entity = cx.entity();
        let focus = self.focus.clone();
        let dragging = self.selecting.is_some();
        let col_dragging = self.col_drag.is_some();
        let col_overlay = self.col_drag_overlay();
        let table_dragging = self.tables.drag.is_some();
        let table_overlay = self.table_drag_overlay();
        let block_dragging = self.block_drag.is_some();
        let block_overlay = self.block_drag_overlay(cx);
        let text_dragging = self.text_drag_active();
        let text_overlay = self.text_drag_overlay(window);
        let image_dragging = self.resizing_image() || self.crop_dragging();
        let image_layer = self.image_drag_layer();
        let file_line = self.file_drop_line();
        let pointer_hidden = self.pointer_hidden;
        let read_only = self.read_only;
        let takes_text = self.takes_text();
        let ime_off = focused && self.vim_wants_ime_off();
        let vim_keys = !read_only && !takes_text;
        // 代码编辑器快捷键: the standard keys keep
        // matching through "Editor"; the code bindings in "EditorCode" win the
        // strokes they share, being bound later at the same depth.
        let code_mode = !read_only && crate::settings::code_keys();
        let vim_corner = (focused && !self.history_drawer && self.vim_enabled()).then(|| {
            div()
                .absolute()
                .bottom(px(12.))
                .right(px(34.))
                .flex()
                .flex_col()
                .items_end()
                .gap(px(6.))
                .child(super::text::covers_caret(&self.caret_sink))
                .children(self.render_which_key())
                .children(self.render_vim_badge())
        });
        let flash = self.render_flash_overlay(cx);
        let origin = self.content_origin.clone();
        let pane0 = self.pane_size();
        let link_rects = self.pointer_rects();
        let caret_sink = self.caret_sink.clone();
        let root_canvas = canvas(
            move |b, window, _| {
                origin.set(b.origin);
                link_rects
                    .into_iter()
                    .map(|r| window.insert_hitbox(r, HitboxBehavior::Normal))
                    .collect::<Vec<_>>()
            },
            move |bounds, link_hitboxes, window, cx| {
                // The last thing the editor paints: its text and what floats over it are done.
                caret_sink.borrow_mut().clear_covered();
                if takes_text {
                    window.handle_input(
                        &focus,
                        ElementInputHandler::new(bounds, entity.clone()),
                        cx,
                    );
                }
                window.set_ime_active(!(ime_off && window.is_window_active()));
                // Pinch on text does nothing, in any modality (design-notes 11.6: pinch
                // belongs to the Graph; text size is a setting — Settings › Text size and
                // ⌘+ / ⌘− / ⌘0). No PinchEvent handler stands here: an unconsumed pinch
                // has no default action, on a trackpad or under fingers. The ⌘-wheel zoom
                // went with it, because on the web a trackpad pinch arrives as Ctrl+wheel
                // and the two cannot be told apart there. A modifier wheel is swallowed
                // in Capture instead, so the gesture falls through to nothing: not the
                // bubble scroll below it, and not the page (gpui_web already
                // preventDefaults wheel; the canvas carries touch-action: none).
                window.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && (ev.modifiers.secondary(cx) || ev.modifiers.control)
                        && bounds.contains(&ev.position)
                    {
                        cx.stop_propagation();
                    }
                });
                // Links point (`cursor: pointer`).
                for h in &link_hitboxes {
                    window.set_cursor_style(CursorStyle::PointingHand, h);
                }
                // What a text drag reads the pointer in: the rows just painted.
                if text_dragging {
                    entity.update(cx, |ed, _| ed.record_drag_rows(window));
                }
                {
                    let ed = entity.read(cx);
                    let stale = ed.content_origin.get() != origin0
                        || bounds.size != pane0
                        || probes.iter().any(|(p, v)| ed.probe(*p) != *v)
                        || code_rows(&ed.cache.borrow()) != ed.code_rows;
                    if stale {
                        // Painting: `refresh` would be dropped.
                        let e = entity.clone();
                        window.on_next_frame(move |_, cx| e.update(cx, |_, cx| cx.notify()));
                    }
                }
                if pointer_hidden {
                    crate::devtools::hide_cursor(cx);
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.pointer_hidden = false;
                                cx.notify();
                            });
                        }
                    });
                }
                // Touch screens (iOS): long press to select.
                {
                    // Snapshot whether this press started on an existing
                    // selection, before either long-press handler can make
                    // one: only a selection that predates the press may
                    // lift (see `press_had_selection`).
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &gpui::TouchDragEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Bubble && ev.phase == TouchPhase::Started {
                            e.update(cx, |ed, _cx| {
                                ed.press_had_selection = Some(
                                    ed.pos_at(ev.start_position)
                                        .is_some_and(|(pos, _)| ed.core.selection_holds(pos)),
                                );
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &LongPressEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && (ev.phase != TouchPhase::Started
                                || bounds.contains(&ev.start_position))
                        {
                            e.update(cx, |ed, cx| ed.on_long_press(ev, window, cx));
                        }
                    });
                }
                if dragging || text_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                if ed.text_drag_active() {
                                    ed.text_drag_move(
                                        ev.position,
                                        ev.pressed_button == Some(MouseButton::Left),
                                        window,
                                        cx,
                                    );
                                } else {
                                    match ev.pressed_button {
                                        Some(MouseButton::Left) => ed.drag_to(ev.position, cx),
                                        // The button went up somewhere we didn't see.
                                        _ => ed.end_drag(None, cx),
                                    }
                                }
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                if ed.text_drag_active() {
                                    ed.drop_text_drag(Some(ev.position), window, cx);
                                } else {
                                    ed.end_drag(Some(ev.position), cx);
                                }
                            });
                        }
                    });
                }
                if col_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) => ed.col_drag_to(ev.position.x, cx),
                                _ => ed.end_col_drag(window, cx),
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_col_drag(window, cx));
                        }
                    });
                }
                if table_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.table_drag_move(
                                    ev.position,
                                    ev.pressed_button == Some(MouseButton::Left),
                                    window,
                                    cx,
                                )
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_table_drag(window, cx));
                        }
                    });
                }
                if block_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.block_drag_move(
                                    ev.position,
                                    ev.pressed_button == Some(MouseButton::Left),
                                    window,
                                    cx,
                                )
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.end_block_drag(Some(ev.position), window, cx)
                            });
                        }
                    });
                }
                if image_dragging {
                    // The handle or crop box keeps following the pointer
                    // outside the page.
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) if ed.resizing_image() => {
                                    ed.resize_to(ev.position.x, cx)
                                }
                                Some(MouseButton::Left) => {
                                    ed.crop_drag_to(ev.position, ev.modifiers.shift, cx)
                                }
                                _ => {
                                    ed.end_resize(cx);
                                    ed.end_crop_drag(cx);
                                }
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.end_resize(cx);
                                ed.end_crop_drag(cx);
                            });
                        }
                    });
                }
                entity.update(cx, |ed, cx| {
                    ed.start_downloads(cx);
                    ed.start_thumbs(cx);
                    // A notify during the draw is dropped (even a deferred
                    // one); send it from a task, after the frame.
                    if ed.update_active() {
                        cx.spawn(async |this, cx| this.update(cx, |_, cx| cx.notify()))
                            .detach();
                    }
                    ed.apply_reveal(window);
                    ed.visible = ed.autoscroll_edges(window, cx);
                    if ed.page_move.is_some() {
                        cx.defer_in(window, Editor::land_pages);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // W2 and W5: the gliding caret and the typographer's hint, painted over
        // the list (and clipped by it) after its items.
        let hint = self.typography_hint_el(window);
        let caret_glide = self.caret_glide_el();
        // What a screen reader is told of the block the cursor is in.
        let place_line = window
            .is_a11y_active()
            .then(|| self.place_line(window))
            .flatten();
        let root = div()
            .key_context(if read_only {
                "EditorRO"
            } else if vim_keys {
                "EditorVim"
            } else if code_mode {
                "Editor EditorCode"
            } else {
                "Editor"
            })
            .on_key_down(cx.listener(|ed, ev: &KeyDownEvent, window, cx| {
                ed.settle_armed_text_drag(cx);
                if ed.read_only {
                    if ed.focus.is_focused(window) {
                        ed.read_only_key(ev, window, cx);
                    }
                } else {
                    ed.handle_vim_key(ev, window, cx);
                }
            }))
            .track_focus(&self.focus)
            .size_full()
            .relative()
            // No fill of its own: the note panel behind it is white and rounded.
            .font_family(theme::ui_family())
            .text_color(Theme::text())
            .on_mouse_move(cx.listener(Self::on_hover_move))
            .on_scroll(cx.listener(|ed, _: &ScrollEvent, _, _| ed.wheel_stops_glide()))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|ed, ev: &MouseUpEvent, window, cx| {
                    ed.end_resize(cx);
                    ed.end_crop_drag(cx);
                    ed.end_col_drag(window, cx);
                    ed.end_table_drag(window, cx);
                    ed.end_block_drag(Some(ev.position), window, cx);
                    ed.drop_text_drag(Some(ev.position), window, cx);
                    ed.button_release(ev.position, cx);
                    ed.gap_release(ev.position, window, cx);
                    ed.end_drag(Some(ev.position), cx)
                }),
            )
            // A release outside the page but inside the window still ends
            // the drag. The window-level listener covers the rest.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|ed, ev: &MouseUpEvent, window, cx| {
                    if ed.text_drag.is_some() {
                        ed.drop_text_drag(Some(ev.position), window, cx);
                    }
                }),
            );
        self.register_actions(root, cx)
            .child(
                div()
                    .id("editor-page")
                    .size_full()
                    // The note's own labels (list numbers, captions) keep the
                    // platform face; the menus over it follow 界面字体.
                    .font_family(theme::DOC_UI_FONT)
                    .cursor(self.text_drag_cursor().unwrap_or(CursorStyle::IBeam))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_click))
                    .on_drag_move(cx.listener(Self::file_drag_move))
                    .on_drop(cx.listener(Self::drop_files))
                    .child(
                        super::page::note_page(
                            self.page.clone(),
                            cx.processor(Self::render_item),
                            cx.processor(Self::page_decorations),
                        )
                        .size_full(),
                    )
                    // Only while a screen reader is connected, and after the page, whose rows
                    // it takes its places from.
                    .children(
                        window
                            .is_a11y_active()
                            .then(|| super::a11y::NoteTree::new(cx.entity(), self.read_only)),
                    )
                    .children(place_line)
                    .children(caret_glide)
                    .children(hint),
            )
            .child(self.page_scrollbar())
            // The text column's box, for the layout tests (`page-text`): where the wide page
            // starts and how wide it is. Draws nothing.
            .child(
                div()
                    .debug_selector(|| "page-text".into())
                    .absolute()
                    .top_0()
                    .left(px(self.layout.ml))
                    .w(px(self.layout.content))
                    .h(px(1.)),
            )
            .children(file_line)
            .children(catalogue)
            .children(overlays)
            .children(col_overlay)
            .children(table_overlay)
            .children(block_overlay)
            .children(text_overlay)
            .children(image_layer)
            .children(flash)
            .children(if zoom_badge.is_some() {
                None
            } else {
                vim_corner
            })
            .children(zoom_badge)
            .children(marquee)
            .children(find_box)
            .children(lightbox)
            .child(root_canvas)
    }
}

/// Wrapped rows per hard line of every laid-out code block.
fn code_rows(cache: &HashMap<BlockId, super::text::TextLayout>) -> HashMap<BlockId, Vec<usize>> {
    cache
        .iter()
        .filter(|(_, l)| l.mono)
        .map(|(id, l)| (*id, l.rows_per_line()))
        .collect()
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t0 = web_time::Instant::now();
        if !window.is_a11y_active() {
            self.kept_lines.take();
            self.told_place = Default::default();
        }
        // This render's blocks refill the blink sink as they paint; a cached
        // replay (a blink frame) keeps last frame's rects, which still stand.
        {
            let mut sink = self.caret_sink.borrow_mut();
            sink.rects.clear();
            sink.covers.clear();
        }
        // Which caption (if any) is being typed in this frame. Captions that
        // are not focused render their inline formulas instead of the source.
        let editing = self
            .captions
            .iter()
            // a menu over it has only borrowed the keys: it stays drawn as it was
            .find(|(_, (f, _))| {
                crate::design::focus::holder(window, cx) == Some(f.read(cx).focus_handle(cx))
            })
            .map(|(id, _)| *id);
        self.caption_editing = (!self.read_only).then_some(editing).flatten();
        self.phone = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        self.refresh_clash_pairs();
        if let Some((ordinal, first)) = self.clash_open_request.take() {
            self.toggle_clash_menu(ordinal, first, cx);
        }
        let el = self.render_editor(window, cx).into_any_element();
        // Label bounds are rebuilt during this frame's paint (below); clear
        // last frame's after the overlays read them for anchoring, so a
        // resolved or scrolled-away label leaves no dead click zone (H5).
        self.clash_bounds.borrow_mut().clear();
        crate::devtools::RENDER_NS.fetch_add(
            t0.elapsed().as_nanos() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        el
    }
}

impl Editor {
    /// 版本历史 scrub's per-frame step (slice 2): advance a release settle
    /// (at most 160 ms; landing emits `ScrubSettled`) and keep the anchor
    /// block still by scrolling with the summed height change above it.
    /// At rest nothing runs: no settle, no frame asked for.
    fn scrub_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let landed = {
            let Some(sm) = self.scrub_morph.as_mut() else {
                return;
            };
            let mut landed = None;
            if let Some((from, to, start, target)) = sm.settle.clone() {
                let k = (crate::clock::since(start).as_secs_f32() / 0.16).min(1.);
                let eased = 1. - (1. - k) * (1. - k);
                sm.t = from + (to - from) * eased;
                if k >= 1. {
                    sm.settle = None;
                    landed = Some(target);
                } else {
                    window.request_animation_frame();
                }
            }
            // Anchor: scroll by the change in summed morph heights above
            // the anchor item, once every morph block up there is measured.
            let t = sm.t;
            let anchor_ix = sm.anchor_ix.min(self.items.len());
            let mut sum = px(0.);
            let mut ready = true;
            for item in &self.items[..anchor_ix] {
                let Item::Block { path, .. } = item else {
                    continue;
                };
                let Some(bid) = block_at_path(&self.core.doc, path) else {
                    continue;
                };
                if sm.entries.contains_key(&bid)
                    && let Some((ho, hn)) = self
                        .cache
                        .borrow()
                        .get(&bid)
                        .and_then(|l| l.morph_heights())
                {
                    sum += px(f32::from(ho) + (f32::from(hn) - f32::from(ho)) * t);
                } else if sm.entries.contains_key(&bid) {
                    ready = false;
                    break;
                }
            }
            if ready {
                let d = sum - sm.above_px;
                if sm.measured && d != px(0.) {
                    self.page.scroll_by(d);
                }
                sm.above_px = sum;
                sm.measured = true;
            }
            landed
        };
        if let Some(target) = landed {
            cx.emit(super::view::EditorEvent::ScrubSettled(target));
        }
    }

    /// 版本历史 显示改动: the fill behind a block this snapshot added or
    /// rewrote. None while the toggle is off (the map itself is dropped).
    pub(super) fn mark_fill(&self, id: BlockId) -> Option<Hsla> {
        use delu_doc::changes::Change;
        Some(match self.diff_marks.as_ref()?.get(&id)? {
            Change::Added => crate::theme::ca(crate::theme::craft::old::G500, 0.10),
            Change::Changed => crate::theme::ca(crate::theme::craft::old::O500, 0.12),
        })
    }

    /// 放大 / 缩小's percentage at the note's bottom right (shadcn's `Badge`), a
    /// second, then it fades.
    fn zoom_badge_el(&self, window: &mut Window) -> Option<AnyElement> {
        let (pct, t0) = self.zoom_badge.as_ref()?;
        let e = crate::clock::since(t0).as_secs_f32();
        if e >= ZOOM_BADGE + 0.2 {
            return None;
        }
        window.request_animation_frame();
        let a = if e > ZOOM_BADGE {
            (ZOOM_BADGE + 0.2 - e) / 0.2
        } else {
            1.
        };
        Some(
            div()
                .absolute()
                .bottom(px(12.))
                .right(px(34.))
                .opacity(a)
                .child(super::text::covers_caret(&self.caret_sink))
                .child(crate::design::Badge::new(format!("{pct}%")))
                .into_any_element(),
        )
    }
}

/// A divider (`hr`) in the theme's line style and width, centred in `height`.
fn divider(height: f32, color: Hsla) -> AnyElement {
    div()
        .h(px(height))
        .w_full()
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let y = b.center().y;
                    let st = theme::style();
                    let w = st.num("hr.width");
                    match st.line("hr.style") {
                        crate::themes::LineStyle::Dotted => {
                            let n = (f32::from(b.size.width) / 5.).floor() as usize;
                            let left = b.left() + (b.size.width - px(5. * n as f32 - 3.5)) / 2.;
                            for i in 0..n {
                                let x = left + px(5. * i as f32);
                                window.paint_quad(
                                    fill(
                                        Bounds::new(point(x, y - px(w / 2.)), size(px(w), px(w))),
                                        color,
                                    )
                                    .corner_radii(px(w / 2.)),
                                );
                            }
                        }
                        crate::themes::LineStyle::Solid => window.paint_quad(fill(
                            Bounds::new(point(b.left(), y - px(w / 2.)), size(b.size.width, px(w))),
                            color,
                        )),
                        crate::themes::LineStyle::Dashed => {
                            let mut x = b.left();
                            while x < b.right() {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(x, y - px(w / 2.)),
                                        size(px(6.).min(b.right() - x), px(w)),
                                    ),
                                    color,
                                ));
                                x += px(10.);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// How long 放大 / 缩小's percentage stays before it fades (s).
const ZOOM_BADGE: f32 = 1.;

impl R<'_> {}

/// A Markdown footnote's `[^id]: …` line: as footnotes are set, smaller (.875em) and in the caption colour.
fn footnote_def_style(b: &Block, spec: &mut TextSpec, caption: Hsla) {
    if b.kind != BlockKind::Text || delu_doc::paste::footnote_def(&b.text.text).is_none() {
        return;
    }
    spec.size *= 0.875;
    spec.line_height *= 0.875;
    spec.color = caption;
}

impl R<'_> {
    pub(super) fn block_feishu(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        if !env.cell
            && !env.in_callout
            && !matches!(b.kind, BlockKind::Column { .. })
            && !self.ghost
        {
            self.targets.borrow_mut().push(b.id);
        }
        let content: AnyElement = match &b.kind {
            BlockKind::Text | BlockKind::Heading { .. } => self.text_block(b, env, cx),
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                self.list_item(b, siblings, idx, env, cx)
            }
            BlockKind::Code { lang, wrap, .. } => self.code_block(b, lang, *wrap, env.width, cx),
            BlockKind::Quote => {
                let st = theme::style();
                let (indent, bar) = (st.num("quote.indent"), st.num("quote.bar"));
                div()
                    .relative()
                    .pl(px(indent))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(bar))
                            .rounded(px((bar / 2.).min(1.)))
                            .bg(Theme::quote_bar()),
                    )
                    .child(self.blocks(
                        &b.children,
                        Env {
                            color: st.color("quote.color").or(env.color),
                            quote: true,
                            width: env.width - indent,
                            ..env
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            BlockKind::Callout {
                emoji,
                bg,
                border,
                text_color,
                ..
            } => {
                // No colour of its own (an info callout): the well fill, with a pear glyph tile.
                let plain = bg.is_none() && border.is_none();
                let bgc = if plain {
                    crate::theme::Theme::callout_fill()
                } else {
                    bg.as_ref()
                        .and_then(|c| theme::callout_bg(&c.0))
                        .or_else(|| theme::callout_bg("light-orange"))
                        .unwrap_or(theme::c(0xfff5eb))
                };
                let bc = if plain {
                    bgc
                } else {
                    border
                        .as_ref()
                        .and_then(|c| theme::callout_border(&c.0))
                        .or_else(|| theme::callout_border("orange"))
                        .unwrap_or(theme::c(0xfed4a4))
                };
                let tc = text_color
                    .as_ref()
                    .and_then(|c| theme::text_color(&c.0))
                    .or(env.color);
                let id = b.id;
                // `.docx-callout-block.hovered` (handle menu open): `--B200` ring;
                // `.selected`: `--text-link-hover` border. Both drop the fill
                // so the block tint shows.
                let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
                let selected = !menu_on && self.selected.contains(&id);
                let st = theme::style();
                div()
                    .relative()
                    .flex()
                    .px(px(st.num("callout.pad-x")))
                    .py(px(st.num("callout.pad-y")))
                    .rounded(px(st.num("callout.radius")))
                    .map(|d| match st.num("callout.border").round() as i32 {
                        ..=0 => d,
                        1 => d.border_1(),
                        _ => d.border_2(),
                    })
                    .border_color(if menu_on {
                        Theme::code_hover_ring()
                    } else if selected {
                        Theme::primary_500()
                    } else {
                        bc
                    })
                    .when(!menu_on && !selected, |d| d.bg(bgc))
                    .when(menu_on, |d| d.child(outer_ring(Theme::code_hover_ring())))
                    .when(b.is_toggle(), |d| {
                        let first = b.children.first().map(|c| &c.kind);
                        let top = (super::emoji_picker::callout_emoji_height(first) - 24.) / 2.;
                        d.child(self.ed.toggle_chevron(b, px(top), cx))
                    })
                    .when(!b.is_toggle(), |d| {
                        d.child(
                            div()
                                .id(("callout-emoji", id.0))
                                .flex_none()
                                .size(px(24.))
                                .mt(px((super::emoji_picker::callout_emoji_height(
                                    b.children.first().map(|c| &c.kind),
                                ) - 24.)
                                    / 2.))
                                .rounded(px(4.))
                                .when(plain, |d| d.bg(crate::theme::Theme::callout_glyph()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(20.))
                                .line_height(px(24.))
                                .cursor_default()
                                .hover(|s| s.bg(Theme::fill_hover()))
                                .tip_above(crate::settings::text("点击更换图标"), None)
                                .child(SharedString::from(emoji.clone()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |e, _, _, cx| {
                                        cx.stop_propagation();
                                        e.toggle_emoji_picker(
                                            super::emoji_picker::EmojiTarget::Callout(id),
                                            cx,
                                        );
                                    }),
                                ),
                        )
                    })
                    .child(div().flex_1().min_w_0().ml(px(12.)).child(self.blocks(
                        &shown_in_callout(b),
                        Env {
                            color: tc,
                            in_callout: true,
                            width: env.width
                                - (2. * st.num("callout.pad-x")
                                    + 36.
                                    + 2. * st.num("callout.border").round().clamp(0., 2.)),
                            ..env
                        },
                        cx,
                    )))
                    .into_any_element()
            }
            BlockKind::Divider => divider(
                25.,
                theme::style()
                    .color("hr.color")
                    .unwrap_or_else(Theme::line_divider),
            ),
            BlockKind::Image { .. } => self.image(b, env, cx),
            BlockKind::SubPageList => self.sub_page_list(b, cx),
            BlockKind::Countdown(c) => self.countdown(b, c, cx),
            BlockKind::File(f) => self.file(b, f, env, cx),
            BlockKind::Table(t) if self.ghost => self.ghost_table(b, t, env.width, cx),
            BlockKind::Table(t) => self.table(b, t, env.root, env.width, env.row_shift, cx),
            BlockKind::Grid => self.grid(b, env, cx),
            BlockKind::Column { .. } => self.blocks(&b.children, env, cx).into_any_element(),
            BlockKind::Raw { xml, .. } if clash_token(xml).is_some() => clash_token_plain_div(xml),
            BlockKind::Raw { tag, .. } => div()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(Theme::bg_overlay())
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(Theme::text_caption())
                .child(raw_note(tag))
                .into_any_element(),
        };
        let content = self.whole_scrub_wrap(b, siblings, idx, env, content, cx);
        let atomic_sel = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !self.ed.core.in_block_mode()
            && !self.ed.core.sel.is_collapsed()
            && self.ed.core.atomic_selected(b.id, &self.units);
        let atomic_caret = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !matches!(
                b.kind,
                BlockKind::Table(_) | BlockKind::Image { .. } | BlockKind::File(_)
            )
            && self.ed.core.sel.is_collapsed()
            && self.ed.core.sel.head.block == b.id
            && !self.ed.core.in_block_mode();
        let selected = self.selected.contains(&b.id) || atomic_sel;
        let handle = (!env.root
            && !env.cell
            && !env.in_callout
            && !self.ghost
            && self.ed.handle_block() == Some(b.id))
        .then(|| {
            let first_line = match &b.kind {
                BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. } => self.spec_for(b, env).line_height,
                // Centered on the first code line (3px below the block top).
                BlockKind::Code { .. } => 32.,
                _ => 26.,
            };
            self.ed.handle(b.id, first_line, cx)
        })
        .flatten();
        // `.background-mask`: behind the block, inset like the selection
        // mask; a flattened subtree's rows continue it below.
        let bg =
            b.bg.as_ref()
                .filter(|_| b.kind.takes_bg())
                .and_then(|c| theme::block_bg(&c.0))
                .map(|fill| {
                    let m = div()
                        .absolute()
                        .top_0()
                        .left(px(-2.))
                        .right(px(-2.))
                        .bottom_0()
                        .bg(fill);
                    if self.flat == Some(b.id) {
                        m.rounded_t(px(6.))
                    } else {
                        m.rounded(px(6.))
                    }
                });
        div()
            .relative()
            .w_full()
            .children(bg)
            // A table draws its own selection (tinted bars and cells). The mask sits behind the
            // text, so the fill never hides a letter (QA 49 B2).
            .when(
                selected && !matches!(b.kind, BlockKind::Table(_) | BlockKind::File(_)),
                |d| {
                    // Rows of a flattened subtree continue the highlight below.
                    let (tint, r) = self.ed.block_tint();
                    let hl = div()
                        .absolute()
                        .top_0()
                        .left(px(-2.))
                        .right(px(-2.))
                        .bottom_0()
                        .bg(tint);
                    d.child(if self.flat == Some(b.id) {
                        hl.rounded_t(px(r))
                    } else {
                        hl.rounded(px(r))
                    })
                },
            )
            .child(content)
            .child(record_bounds(b.id, self.bounds.clone()))
            .children(handle)
            // A page-root block's fold button is hosted by the page element (phase 4).
            .children((!env.root).then(|| self.fold_button(b, env, cx)).flatten())
            .when(!self.ghost && self.ed.is_dragged(b.id), |d| d.opacity(0.32))
            .children(self.ed.drop_flash_el(b.id).filter(|_| !self.ghost))
            .when(atomic_caret && self.focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(4.))
                        .border_2()
                        .border_color(Theme::primary_500()),
                )
            })
            .into_any_element()
    }
}

impl R<'_> {
    fn text_block_feishu(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let spec = self.spec_for(b, env);
        if let Some(el) = self.clash_sentence_el(b, env, cx) {
            return div()
                .child(el)
                .child(self.children_of(b, env, cx))
                .into_any_element();
        }
        let placeholder = match b.kind {
            // Table cells never show the hint (only the caret does).
            BlockKind::Text
                if !env.cell
                    && (self.caret_in_empty(b) || self.only_empty_block(b))
                    && self.ed.slash.is_none() =>
            {
                Some(text_placeholder().into())
            }
            // Empty headings always show "H1"…"H9", focused or not.
            BlockKind::Heading { level, .. } if b.text.is_empty() => {
                Some(format!("H{level}").into())
            }
            _ => None,
        };
        let (lh, size, weight) = (spec.line_height, spec.size, spec.weight);
        // A doc whose only block is empty shows the "first-line placeholder"
        // instead: #8f959e (measured) and 2px in from the content edge.
        let only_empty = matches!(b.kind, BlockKind::Text) && self.only_empty_block(b);
        let el = self.text_el(b.id, &b.text, spec, b.align, placeholder, |el| {
            if only_empty {
                el.placeholder_color = Some(Theme::text_placeholder());
                el.placeholder_dx = 2.;
            }
        });
        let BlockKind::Heading { .. } = b.kind else {
            return div()
                .child(el)
                .child(self.children_of(b, env, cx))
                .into_any_element();
        };
        // `.heading-order`: a flex row of number + text, on one baseline.
        let line = match self.ed.heading_orders.get(&b.id) {
            Some(order) => div()
                .flex()
                .child(
                    div()
                        .flex_none()
                        .h(px(lh))
                        .px(px(2.))
                        .mr(px(6.))
                        .rounded(px(2.))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .font_family(crate::theme::NUMERAL_FONT)
                        .font_weight(weight)
                        .text_size(px(size))
                        .text_color(Theme::primary())
                        .child(order.clone()),
                )
                .child(div().flex_1().min_w_0().child(el))
                .into_any_element(),
            None => el,
        };
        div()
            .child(line)
            .child(self.children_of(b, env, cx))
            .into_any_element()
    }
}

impl R<'_> {
    fn list_item_feishu(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        let spec = self.spec_for(b, env);
        let lh = spec.line_height;
        let id = b.id;
        // An item that reads right to left (see `text::row_starts`) keeps its
        // marker on the right, beside the text.
        let rtl = b.align == crate::model::Align::Left
            && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or(""));
        let marker: AnyElement = match b.kind {
            // Drawn rather than typeset so the dot size (5.5) and its centring
            // on the line don't depend on how the font's bullet glyph renders.
            BlockKind::Bullet => {
                let c = theme::style()
                    .color("bullet.color")
                    .unwrap_or_else(Theme::primary);
                let dot = div().size(px(5.5)).flex_none();
                let dot = match env.depth % 3 {
                    0 => dot.rounded_full().bg(c),
                    1 => dot.rounded_full().border_1().border_color(c),
                    _ => dot.size(px(5.)).bg(c),
                };
                div()
                    .w(px(18.))
                    .when(!rtl, |d| d.pl(px(4.)).mr(px(6.)))
                    .when(rtl, |d| d.pr(px(4.)).ml(px(6.)).justify_end())
                    .flex()
                    .child(dot)
                    .into_any_element()
            }
            BlockKind::Ordered { .. } => div()
                .id(("ordered-number", id.0))
                .a11y_bare()
                .rounded(px(3.))
                .cursor_default()
                .hover(|s| s.bg(Theme::fill_hover()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if !e.read_only {
                            e.open_ordered_number(id, env.depth, ev.position, window, cx);
                        }
                    }),
                )
                .min_w(px(18.))
                .px(px(2.))
                .when(!rtl, |d| d.mr(px(6.)))
                .when(rtl, |d| d.ml(px(6.)))
                .whitespace_nowrap()
                .font_family(crate::theme::NUMERAL_FONT)
                .text_size(px(spec.size))
                .text_color(
                    theme::style()
                        .color("number.color")
                        .unwrap_or_else(Theme::primary),
                )
                .child(core::ordered_marker(
                    core::ordered_number(siblings, idx),
                    env.depth,
                ))
                .into_any_element(),
            _ => {
                let done = matches!(b.kind, BlockKind::Todo { done: true });
                let (ink, ink3, paper) = (
                    crate::delu_theme::color(crate::delu_theme::Token::Ink),
                    crate::delu_theme::color(crate::delu_theme::Token::Ink3),
                    crate::delu_theme::color(crate::delu_theme::Token::Paper),
                );
                // design/mockup.html `.todo .box`: 18 px, radius 5, a 1.5 px ink-3 rim; done: filled ink with a paper tick
                div()
                    .id(("todo", id.0))
                    .a11y_bare()
                    .size(px(18.))
                    .mt(px(1.3))
                    .when(!rtl, |d| d.mr(px(14.)))
                    .when(rtl, |d| d.ml(px(14.)))
                    .rounded(px(5.))
                    .bg(if done { ink } else { ink3 })
                    .p(px(1.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_default()
                    .child(
                        div()
                            .size_full()
                            .rounded(px(3.5))
                            .bg(if done { ink } else { paper })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(done, |d| {
                                d.child(crate::ui::icon("dl-check-bold", 13., paper))
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.press_todo(id, window, cx);
                        }),
                    )
                    .into_any_element()
            }
        };
        let el = self.text_el(b.id, &b.text, spec, b.align, None, |_| {});
        // To-do rows get a faint 4px-rounded fill while hovered or holding the caret.
        let todo = matches!(b.kind, BlockKind::Todo { .. });
        let core = &self.ed.core;
        let caret_here = self.focused
            && core.sel.is_collapsed()
            && core.sel.head.block == id
            && !core.in_block_mode();
        div()
            .child(
                div()
                    .id(("row", id.0))
                    .flex()
                    .when(rtl, |d| d.flex_row_reverse())
                    .when(todo, |d| {
                        d.mx(px(-2.))
                            .px(px(2.))
                            .rounded(px(4.))
                            .when(caret_here, |d| d.bg(Theme::block_bg_area()))
                            .hover(|s| s.bg(Theme::block_bg_area()))
                    })
                    .child(
                        div()
                            .flex_none()
                            .h(px(lh))
                            .flex()
                            .items_center()
                            .child(marker),
                    )
                    .child(div().flex_1().min_w_0().child(el)),
            )
            .child(self.children_of(b, env, cx))
            .into_any_element()
    }
}

impl R<'_> {
    fn code_block_feishu(
        &self,
        b: &Block,
        lang: &str,
        wrap: bool,
        width: f32,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        let st = theme::style();
        let id = b.id;
        let g = SharedString::from(format!("code-{}", id.0));
        let narrow = width > 0. && width < CODE_TOOLBAR_WORDS;
        let line = theme::doc_len(st.num("pre.line"));
        let spec = TextSpec {
            size: theme::doc_len(st.num("pre.size")),
            line_height: line,
            weight: FontWeight::NORMAL,
            color: st.color("pre.color").unwrap_or_else(Theme::text_code),
            mono: true,
            strike_all: false,
            wrap,
            letter_spacing: 0.,
            dim_marks: false,
            link_underline: false,
            doc_font: true,
            font: None,
            italic: false,
            font_runs: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            drag_shift: px(0.),
            caption_math: false,
        };
        // Line numbers follow the wrapped rows of the last layout.
        let rows_per_line: Vec<usize> = {
            let hard = b.text.text.split('\n').count();
            let mut v = vec![1; hard];
            if wrap && let Some(rows) = self.ed.code_rows.get(&id) {
                for (n, r) in v.iter_mut().zip(rows) {
                    *n = (*r).max(1);
                }
            }
            v
        };
        let text = b.text.text.clone();
        let highlight_lang = (lang != "Plain Text").then(|| lang.to_string());
        let el = self.text_el(id, &b.text, spec, Align::Left, None, |el| {
            if let Some(lang) = highlight_lang {
                el.highlight = Some(Box::new(move |t| crate::highlight::spans(&lang, t)));
            }
            el.fit_content = !wrap;
        });
        // Header: fold triangle, caption at x 29, then the toolbar (22 tall,
        // right-aligned), revealed on hover / while editing.
        let editing = self.focused && self.ed.core.sel.head.block == id;
        let folded = b.folded;
        let show_code = matches!(
            b.kind,
            BlockKind::Code {
                show_code: true,
                ..
            }
        );
        let mermaid = !folded && lang == crate::mermaid::LANG;
        // A Mermaid block shows its diagram, under the code while the caret is in it.
        let reveal = editing && !self.ed.read_only;
        let diagram = if mermaid && !show_code {
            self.diagram(b, reveal, 40., 20., cx)
        } else {
            None
        };
        let (diagram, code_too) = diagram.map_or((None, false), |(d, c)| (Some(d), c));
        // Handle hovered / its menu open (`.hovered`): light blue ring
        // over a clear body so the block tint shows; block-selected: blue
        // border on the gray body.
        let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
        let selected = !menu_on && self.selected.contains(&id);
        let header_btn = |id_s: &'static str| {
            div()
                .id((id_s, id.0))
                .debug_selector(move || id_s.into())
                .relative()
                .h(px(22.))
                .pl(px(2.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(4.))
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(Theme::text_caption())
                .cursor_default()
                .hover(|s| s.bg(Theme::fill_hover_strong()))
                .active(|s| s.bg(crate::theme::adapt(rgba(0x1f232933).into())))
        };
        // 1px divider in the gap after a toolbar item, never past the gap's middle.
        let gap = toolbar_gap(narrow);
        let sep = |right: f32| {
            div()
                .absolute()
                .top(px(3.))
                .right(px(right.max(-(gap + 1.) / 2.)))
                .w(px(1.))
                .h(px(16.))
                .bg(Theme::line_divider())
        };
        let lang_btn = if folded {
            // Folded: the language is a plain label.
            div()
                .relative()
                .h(px(22.))
                .px(px(4.))
                .flex()
                .items_center()
                .text_size(px(14.))
                .text_color(Theme::text_caption())
                .child(SharedString::from(lang.to_string()))
                .child(sep(-8.))
                .into_any_element()
        } else {
            header_btn("code-lang")
                .px(px(0.))
                .gap(px(0.))
                .text_color(Theme::text())
                .child(div().px(px(4.)).child(SharedString::from(lang.to_string())))
                .child(icon("caret-down", 14., Theme::icon()))
                .child(sep(-8.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, _, cx| {
                        cx.stop_propagation();
                        e.open_lang_menu(id, cx);
                    }),
                )
                .into_any_element()
        };
        let caption = self.ed.caption_field(id).map(|f| {
            div()
                .id(("code-caption", id.0))
                .debug_selector(|| "code-caption".into())
                .flex_1()
                .min_w(px(50.))
                .ml(px(28.))
                .mr(px(if narrow { 0. } else { 16. }))
                .h(px(30.))
                .flex()
                .child(f)
                // The field takes the click; keep the page from moving the caret.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.core.clear_block_sel();
                        e.menu = None;
                        cx.notify();
                    }),
                )
        });
        let fold_btn = div()
            .id(("code-fold", id.0))
            .absolute()
            .left(px(3.))
            .top(px(7.))
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_default()
            .when(!folded, |d| {
                d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.))
            })
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon(
                        if folded {
                            "code-fold-right"
                        } else {
                            "code-fold-down"
                        },
                        12.,
                        Theme::icon(),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    // Saved with the document.
                    e.press_any_fold(window, cx, |core| {
                        core.set_code_folded(id, !folded);
                    });
                }),
            );
        let border = if menu_on {
            Theme::code_hover_ring()
        } else if selected {
            Theme::primary_500()
        } else {
            st.color("pre.border").unwrap_or_else(Theme::line_border)
        };
        div()
            .relative()
            .group(g.clone())
            .rounded(px(st.num("pre.radius")))
            .border_1()
            .border_color(border)
            .when(!menu_on, |d| {
                d.bg(st.color("pre.bg").unwrap_or_else(Theme::bg_overlay))
            })
            .when(menu_on, |d| d.child(outer_ring(Theme::code_hover_ring())))
            // Pointer over the block: the 1px primary outline of the resizable box.
            // (A group can't group-hover itself; its own hover is the same thing.)
            .when(!folded && !menu_on && !selected, |d| {
                d.hover(|s| s.border_color(Theme::primary_500()))
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(32.))
                    .pt(px(8.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .font_family(theme::DOC_UI_FONT)
                    .children(caption)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(gap))
                            .when(!editing, |d| {
                                d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.))
                            })
                            .child(lang_btn)
                            .when(!folded, |d| {
                                d.child(
                                    toolbar_action(
                                        header_btn("code-wrap"),
                                        "wrap-text",
                                        16.,
                                        if wrap {
                                            crate::settings::text("取消换行")
                                        } else {
                                            crate::settings::text("自动换行")
                                        },
                                        narrow,
                                    )
                                    .child(sep(-9.))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |e, _, window, cx| {
                                            cx.stop_propagation();
                                            e.core.checkpoint(core::EditKind::Other);
                                            if let Some(b) = e.core.block_mut(id)
                                                && let BlockKind::Code { wrap, .. } = &mut b.kind
                                            {
                                                *wrap = !*wrap;
                                            }
                                            e.changed_preserving_viewport(window, cx);
                                        }),
                                    ),
                                )
                            })
                            .when(mermaid, |d| {
                                d.child(
                                    toolbar_action(
                                        header_btn("code-view"),
                                        if show_code { "view-preview" } else { "code" },
                                        16.,
                                        if show_code {
                                            crate::settings::tr("显示图表", "Show diagram")
                                        } else {
                                            crate::settings::tr("隐藏图表", "Hide diagram")
                                        },
                                        narrow,
                                    )
                                    .child(sep(-9.))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |e, _, window, cx| {
                                            cx.stop_propagation();
                                            e.toggle_diagram(id, window, cx);
                                        }),
                                    ),
                                )
                            })
                            .child(
                                toolbar_action(
                                    header_btn("code-copy"),
                                    "copy",
                                    16.,
                                    crate::settings::tr("复制", "Copy"),
                                    narrow,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                    }),
                                ),
                            ),
                    ),
            )
            .child(fold_btn)
            .when(folded, |d| d.child(div().h(px(38.))))
            .when(!folded && (diagram.is_none() || reveal || code_too), |d| {
                d.child(
                    div()
                        .pt(px(40.))
                        .pb(px(25.))
                        .pr(px(20.))
                        .flex()
                        // Without line numbers the text keeps the right edge's 20px inset.
                        .when(!st.flag("pre.numbers"), |d| d.pl(px(20.)))
                        .when(st.flag("pre.numbers"), |d| {
                            d.child(
                                // Number box spans x 0..36 of the outer block, text starts at 60.
                                div()
                                    .flex_none()
                                    .w(px(35.))
                                    .mr(px(24.))
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .font_family(theme::mono_font())
                                    .text_size(px(14.))
                                    .line_height(px(line))
                                    .text_color(
                                        st.color("pre.number-color")
                                            .unwrap_or_else(Theme::text_caption),
                                    )
                                    .children(rows_per_line.iter().enumerate().map(|(i, n)| {
                                        div().h(px(line * *n as f32)).child(format!("{}", i + 1))
                                    })),
                            )
                        })
                        .child(self.code_column(id, wrap, el, 14.)),
                )
            })
            .children(diagram)
            .into_any_element()
    }
}

impl R<'_> {
    fn children_of_feishu(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> Div {
        if b.children.is_empty() || b.folded || self.flat == Some(b.id) {
            if b.children.is_empty()
                && !self.ghost
                && self.ed.drag_slot_at(Flow::In(b.id)) == Some(0)
            {
                return div()
                    .pl(px(theme::style().num("list.indent")))
                    .child(self.ed.slot_el());
            }
            return div();
        }
        let indent = theme::style().num("list.indent");
        div()
            .pl(px(indent))
            .mt(px(theme::block_gap()))
            .child(self.blocks(
                &b.children,
                Env {
                    depth: env.depth + 1,
                    width: env.width - indent,
                    ..env
                },
                cx,
            ))
    }
}
